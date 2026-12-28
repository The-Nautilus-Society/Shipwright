use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fs, path::{Path, PathBuf}, process::Command};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String { e.to_string() }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Stream {
    pub codec_type: String,
    pub codec_name: String,
    pub width: Option<u32>, pub height: Option<u32>, pub pix_fmt: Option<String>,
    pub time_base: Option<String>, pub r_frame_rate: Option<String>,
    pub sample_rate: Option<String>, pub channels: Option<u32>,
    #[serde(default)] pub attached_pic:bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Subtitle { pub path: String, pub language: String, #[serde(flatten)] pub identity:crate::identity::MediaIdentity }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Clip {
    pub path: String, pub label: String, pub duration_ms: u64, pub repeats: u32,
    #[serde(default)] pub trim_start_ms: u64,
    #[serde(default)] pub trim_end_ms: Option<u64>,
    #[serde(default, skip_serializing_if="Option::is_none")] pub group_repeat_copy: Option<bool>,
    pub chapter: bool, pub streams: Vec<Stream>, pub subtitles: Vec<Subtitle>,
    #[serde(flatten)] pub identity:crate::identity::MediaIdentity,
    #[serde(default)] pub warnings: Vec<String>,
}
impl Clip {
    pub fn trim_end(&self) -> u64 { self.trim_end_ms.unwrap_or(self.duration_ms) }
    pub fn is_trimmed(&self) -> bool { self.trim_start_ms != 0 || self.trim_end() != self.duration_ms }
    pub fn effective_duration(&self) -> u64 { self.trim_end().saturating_sub(self.trim_start_ms) }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Crop { pub width: u32, pub height: u32, pub x: u32, pub y: u32 }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default,rename_all="camelCase")]
pub struct SubtitleBurnIn {
    pub language: String, pub font_family: String, pub font_size: u8, pub color: String,
}
impl Default for SubtitleBurnIn {
    fn default()->Self { Self { language: String::new(), font_family:"Arial".into(), font_size:20, color:"#ffffff".into() } }
}
impl SubtitleBurnIn {
    fn validate(&self)->Result<()> {
        if !optional_language(&self.language) {return Err("Select an existing three-letter source subtitle language for burn-in.".into())}
        // Only allow simple font family names; filter delimiters and escaping are never supplied by users.
        if self.font_family.trim()!=self.font_family || self.font_family.is_empty() || self.font_family.len()>80 ||
            !self.font_family.bytes().all(|b|b.is_ascii_alphanumeric()||b" -_.".contains(&b)) ||
            !(10..=64).contains(&self.font_size) || self.color.len()!=7 || !self.color.starts_with('#') ||
            !self.color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit) {
            return Err("Burn-in requires a simple font family name (letters, numbers, spaces, hyphen, underscore or period), size 10–64, and #RRGGBB color.".into())
        }
        Ok(())
    }
    fn filter(&self)->Result<String> {
        self.validate()?;
        let color=&self.color;
        Ok(format!("subtitles=subtitles-{}.srt:force_style='FontName={},FontSize={},PrimaryColour=&H00{}{}{},OutlineColour=&H00000000,BorderStyle=1,Outline=2,Shadow=0,Alignment=2,MarginV=14'",
            self.language,self.font_family,self.font_size,&color[5..7],&color[3..5],&color[1..3]))
    }
}
fn require_subtitle_filter(ffmpeg:&str)->Result<()> {
    let output=crate::media::command(ffmpeg).args(["-hide_banner","-h","filter=subtitles"]).output()
        .map_err(|e|format!("Could not check FFmpeg subtitle burn-in support: {e}"))?;
    let help=format!("{}{}",String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));
    if !output.status.success()||!help.contains("Filter subtitles")||!help.contains("force_style") {
        return Err("The configured FFmpeg has no libass subtitles filter. Select an FFmpeg build with libass support in Settings, or disable subtitle burn-in.".into())
    }
    Ok(())
}
/// The source stays external in the project; each prepared job stages exact bytes.
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct CoverArt {pub path:String,#[serde(flatten)] pub identity:crate::identity::MediaIdentity}
#[derive(Clone,Debug,PartialEq,Eq,Deserialize)]
pub struct CoverInfo {pub codec_name:String,pub width:u32,pub height:u32}
impl CoverArt {
    fn validate_path(&self)->Result<()>{
        let path=Path::new(&self.path);
        if !path.is_absolute()||!path.extension().is_some_and(|e|["jpg","jpeg","png"].iter().any(|ext|e.eq_ignore_ascii_case(ext))){
            return Err("Cover art must be an absolute path to a JPEG or PNG image.".into())
        }
        Ok(())
    }
}
/// Stage and validate the exact image bytes, with bounded size, dimensions and decoding.
pub fn stage_cover(cover:&CoverArt,dir:&Path,ffmpeg:&str,ffprobe:&str)->Result<(String,CoverInfo)>{
    use std::io::Read;
    use sha2::{Digest,Sha256};
    cover.validate_path()?;
    let max_bytes=32*1024*1024;
    let source=fs::File::open(&cover.path).map_err(|e|format!("Cannot open cover art: {e}"))?;
    if !source.metadata().map_err(err)?.is_file(){return Err("Cover art must be a regular image file.".into())}
    let mut bytes=Vec::new();source.take(max_bytes+1).read_to_end(&mut bytes).map_err(err)?;
    if bytes.len() as u64>max_bytes{return Err("Cover art exceeds 32 MB. Choose a smaller JPEG or PNG.".into())}
    let (name,codec)=if bytes.starts_with(b"\x89PNG\r\n\x1a\n"){("cover.png","png")}else if bytes.starts_with(&[0xff,0xd8,0xff]){("cover.jpg","mjpeg")}else{return Err("Cover art is not a valid JPEG or PNG.".into())};
    if let Some(known)=&cover.identity.sha256{
        if !known.eq_ignore_ascii_case(&format!("{:x}",Sha256::digest(&bytes))){return Err("Cover art has changed since its saved SHA-256. Select the image again.".into())}
    }
    let staged=dir.join(name);fs::write(&staged,bytes).map_err(err)?;
    let mut probe=crate::media::command(ffprobe);
    probe.args(["-v","error","-f","image2","-pattern_type","none","-i"]).arg(&staged)
        .args(["-show_entries","stream=codec_name,width,height","-of","json"]);
    #[derive(Deserialize)]struct ImageProbe{streams:Vec<CoverInfo>}
    let report:ImageProbe=serde_json::from_str(&crate::encoders::bounded(probe,std::time::Duration::from_secs(10)).map_err(|e|format!("Cannot inspect cover art: {e}"))?).map_err(err)?;
    let info=report.streams.into_iter().next().filter(|s|s.codec_name==codec&&s.width>0&&s.height>0&&s.width<=8192&&s.height<=8192)
        .ok_or("Cover art must decode as JPEG or PNG at up to 8192 × 8192 pixels.")?;
    let mut decode=crate::media::command(ffmpeg);
    decode.args(["-v","error","-xerror","-nostdin","-f","image2","-pattern_type","none","-i"]).arg(&staged)
        .args(["-map","0:v:0","-frames:v","1","-f","null","-"]);
    crate::encoders::bounded(decode,std::time::Duration::from_secs(10)).map_err(|e|format!("Cover art could not be decoded: {e}"))?;
    Ok((name.into(),info))
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default,rename_all="camelCase")]
pub struct TrackMetadata {
    pub video_language:String, pub audio_language:String,
    pub video_title:String, pub hard_subtitle_language:String,
    pub subtitle_languages:BTreeMap<String,String>,
    pub burn_in:SubtitleBurnIn,
    pub cover_art:Option<CoverArt>,
}
/// A normalized, validated source/output CFR target. Keep exact rational values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from="String",into="String")]
pub struct FrameRate(u64,u64);
impl Default for FrameRate {fn default()->Self {Self(60,1)}}
impl TryFrom<String> for FrameRate {
    type Error=String;
    fn try_from(value:String)->Result<Self>{Self::parse(&value)}
}
impl From<FrameRate> for String {fn from(rate:FrameRate)->Self{rate.as_str()}}
impl FrameRate {
    pub const F24:Self=Self(24,1);
    pub const F25:Self=Self(25,1);
    pub const F30:Self=Self(30,1);
    pub const F50:Self=Self(50,1);
    pub const F60:Self=Self(60,1);
    pub const F120:Self=Self(120,1);
    pub const F23976:Self=Self(24000,1001);
    pub const F2997:Self=Self(30000,1001);
    pub const F5994:Self=Self(60000,1001);
    pub fn parse(s:&str)->Result<Self> {
        let invalid=||"Source nominal frame rate is unknown or outside the supported exact 1–240 fps range. Choose an explicit output rate.".to_owned();
        let (num,den)=s.split_once('/').ok_or_else(invalid)?;
        if num.is_empty()||den.is_empty()||!num.bytes().all(|b|b.is_ascii_digit())||!den.bytes().all(|b|b.is_ascii_digit()){return Err(invalid())}
        let(mut n,mut d)=(num.parse::<u64>().map_err(|_|invalid())?,den.parse::<u64>().map_err(|_|invalid())?);
        if n==0||d==0||n>u32::MAX as u64||d>u32::MAX as u64{return Err(invalid())}
        let(mut a,mut b)=(n,d);while b!=0{let r=a%b;a=b;b=r}
        n/=a;d/=a;
        if n<d||n>240*d||n>1_000_000||d>1_000_000{return Err(invalid())}
        Ok(Self(n,d))
    }
    pub fn as_str(self)->String {format!("{}/{}",self.0,self.1)}
    pub fn ratio(self)->(u64,u64) {(self.0,self.1)}
    pub fn timeline_units(self,ms:u64)->Result<u64> {
        let(n,d)=self.ratio();
        ms.checked_mul(n).and_then(|x|x.checked_add(500*d)).map(|x|x/(1000*d)).ok_or("Timeline duration overflow".into())
    }
    fn cut_units(self,ms:u64)->Result<u64> {
        let(n,d)=self.ratio();
        ms.checked_mul(n).map(|x|x.div_ceil(1000*d)).ok_or("Trim offset overflow".into())
    }
    pub fn label(self)->String {
        match self {Self::F23976=>"23.976 (24000/1001)".into(),Self::F2997=>"29.97 (30000/1001)".into(),Self::F5994=>"59.94 (60000/1001)".into(),Self(n,1)=>n.to_string(),_=>self.as_str()}
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="lowercase")]
pub enum OriginalRate {Original}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(untagged)]
pub enum OutputFps {Original(OriginalRate),Fixed(FrameRate)}
impl Default for OutputFps {fn default()->Self{Self::Fixed(FrameRate::default())}}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="lowercase")]
pub enum Denoise {
    #[default] Off,
    Light,
    Medium,
}
impl Denoise {
    // Conservative hqdn3d strengths (luma/chroma spatial, luma/chroma temporal).
    // All presets are weaker than FFmpeg's default 4:3:6:4.5.
    fn prefix(self)->&'static str {
        match self {
            Self::Off=>"",
            Self::Light=>"hqdn3d=1.0:0.75:1.5:1.125,",
            Self::Medium=>"hqdn3d=2.0:1.5:3.0:2.25,",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Project {
    pub version: u32, pub name: String, pub clips: Vec<Clip>,
    pub crf: u8, pub preset: String, #[serde(default)] pub output_fps: OutputFps, pub crop: Option<Crop>,
    #[serde(default)] pub denoise: Denoise,
    #[serde(default = "default_muted")] pub preview_muted: bool,
    #[serde(default)] pub tracks: TrackMetadata,
    #[serde(default)] pub encoder: crate::encoders::EncoderSettings,
}
fn default_muted() -> bool { true }
fn language_code(s:&str)->bool{s.len()==3&&s.bytes().all(|b|b.is_ascii_lowercase())}
fn optional_language(s:&str)->bool{s.is_empty()||language_code(s)}
#[derive(Clone, Serialize)]
#[serde(rename_all="camelCase")]
pub struct ExportJob { pub directory: String, pub args: Vec<String>, pub duration_ms: u64, pub languages: Vec<String>, pub output_fps: FrameRate, #[serde(skip)] pub expected_frames: Option<u64>, #[serde(skip)] pub expected_cover:Option<CoverInfo>, #[serde(skip)] pub expected_dimensions:(u32,u32) }

impl Project {
    pub fn resolved_output_fps(&self)->Result<FrameRate> {
        if let OutputFps::Fixed(rate)=self.output_fps{return Ok(rate)}
        let mut rates=self.clips.iter().map(|c| {
            let source=c.streams.iter().find(|s|s.codec_type=="video").and_then(|s|s.r_frame_rate.as_deref()).unwrap_or("");
            FrameRate::parse(source).map_err(|e|format!("{}: {e}",c.label))
        });
        let first=rates.next().ok_or("Import clips to use the original nominal frame rate.")??;
        for rate in rates{if rate?!=first{return Err("Clips have different nominal frame rates. Choose an explicit output frame rate.".into())}}
        Ok(first)
    }
    pub fn validate(&self) -> Result<()> {
        if self.version != 1 || self.crf > 51 || !["medium","slow","slower","fast"].contains(&self.preset.as_str()) { return Err("Unsupported project version or encoding configuration".into()); }
        self.encoder.validate()?;
        let t=&self.tracks;
        t.burn_in.validate()?;
        if let Some(cover)=&t.cover_art{cover.validate_path()?;}
        if ![&t.video_language,&t.audio_language,&t.hard_subtitle_language].into_iter().all(|s|optional_language(s))
            || t.subtitle_languages.iter().any(|(source,output)|!language_code(source)||!optional_language(output))
            || t.video_title.len()>1024 || t.video_title.chars().any(char::is_control) {return Err("Use three-letter lowercase language codes and a plain video track title.".into())}
        for c in &self.clips {
            if !Path::new(&c.path).is_absolute() || !video_file(Path::new(&c.path)) || c.duration_ms == 0 || !(1..=100).contains(&c.repeats) { return Err(format!("Invalid duration or repeat count: {}", c.label)); }
            if c.trim_end()>c.duration_ms || c.trim_start_ms>=c.trim_end() || (c.is_trimmed() && c.effective_duration()<17) {
                return Err(format!("Invalid trim for {}: select at least 17 ms within the original clip.",c.label));
            }
            if c.subtitles.iter().any(|s| !Path::new(&s.path).is_absolute() || !Path::new(&s.path).extension().is_some_and(|e| e.eq_ignore_ascii_case("srt")) || !s.language.bytes().all(|b| b.is_ascii_lowercase()) || s.language.len()!=3) { return Err("Subtitle language must be a three-letter code".into()); }
        }
        Ok(())
    }
}

pub(crate) fn video_file(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["mp4","mkv","mov","avi","wmv","mpg","mpeg","m4v","webm"].contains(&e.to_ascii_lowercase().as_str()))
}
fn file_name(p: &Path) -> String { p.file_stem().unwrap_or_default().to_string_lossy().into_owned() }
fn clean_stem(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    for suffix in ["_4k_60fps_sdr","_4k_60_sdr"] {
        if let Some(base) = lower.strip_suffix(suffix) { return base.into(); }
    }
    lower
}
fn subtitle_key(p: &Path) -> (String, String) {
    let stem = file_name(p).to_ascii_lowercase();
    let (base, lang) = match stem.rsplit_once('.') {
        Some((base, "eng"|"en")) => (base, "eng"),
        Some((base, "chn"|"chi"|"zho"|"zh")) => (base, "zho"),
        Some((base, "jpn"|"ja")) => (base, "jpn"),
        Some((base, "nor"|"no"|"nob")) => (base, "nor"),
        Some((base, "spa"|"es")) => (base, "spa"),
        Some((base, "deu"|"ger"|"de")) => (base, "deu"),
        Some((base, "fra"|"fre"|"fr")) => (base, "fra"),
        _ => (stem.as_str(), "und"),
    };
    (clean_stem(base.strip_suffix(".mp4").unwrap_or(base)), lang.into())
}
fn unique_subtitles(path: &Path, subs: &[PathBuf]) -> (Vec<Subtitle>, Vec<String>) {
    let stem = clean_stem(&file_name(path));
    let mut by_language: BTreeMap<String, Vec<&PathBuf>> = BTreeMap::new();
    for p in subs {
        let (base, language) = subtitle_key(p);
        if base == stem { by_language.entry(language).or_default().push(p); }
    }
    let mut result = Vec::new();
    let mut warnings = Vec::new();
    for (language, choices) in by_language {
        // Prefer the subtitle stored alongside the selected export; if there
        // are several viable candidates, only collapse byte-identical copies.
        let local:Vec<_>=choices.iter().copied().filter(|p|p.parent()==path.parent()).collect();
        let choices=if local.is_empty(){choices}else{local};
        let first=choices[0];
        let duplicate=choices.len()>1 && fs::read(first).ok().is_some_and(|bytes|choices.iter().skip(1).all(|p|fs::read(p).ok().as_ref()==Some(&bytes)));
        if choices.len()==1 || duplicate { result.push(Subtitle { path: first.to_string_lossy().into_owned(), language,identity:Default::default() }); }
        else { warnings.push(format!("Multiple {} subtitle files; assign the desired one explicitly.", language)); }
    }
    (result, warnings)
}
#[derive(Deserialize)]
struct Probe { streams: Vec<RawStream>, format: Format }
#[derive(Deserialize)]
struct Format { duration: Option<String> }
#[derive(Deserialize)]
struct RawStream {
    codec_type: Option<String>, codec_name: Option<String>, width: Option<u32>, height: Option<u32>,
    pix_fmt: Option<String>, time_base: Option<String>, r_frame_rate: Option<String>, sample_rate: Option<String>, channels: Option<u32>,
    #[serde(default)] tags:BTreeMap<String,String>,
    #[serde(default)] disposition:BTreeMap<String,u32>,
}
pub(crate) fn probe(path: &Path, ffprobe: &str) -> Result<(u64,Vec<Stream>)> {
    probe_with_audio_language(path,ffprobe).map(|(duration,streams,_)|(duration,streams))
}
fn probe_with_audio_language(path: &Path, ffprobe: &str) -> Result<(u64,Vec<Stream>,Option<String>)> {
    let mut cmd = Command::new(if ffprobe.trim().is_empty() { "ffprobe" } else { ffprobe });
    #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
    let output = cmd.args(["-v","error","-show_entries","format=duration:stream=codec_type,codec_name,width,height,pix_fmt,time_base,r_frame_rate,sample_rate,channels:stream_tags=language:stream_disposition=attached_pic","-of","json"]).arg(path).output().map_err(|e| format!("Cannot start ffprobe: {e}"))?;
    if !output.status.success() { return Err(format!("ffprobe could not inspect {}: {}", path.display(), String::from_utf8_lossy(&output.stderr).chars().take(300).collect::<String>())); }
    let p: Probe = serde_json::from_slice(&output.stdout).map_err(err)?;
    let secs = p.format.duration.and_then(|s| s.parse::<f64>().ok()).filter(|s| s.is_finite() && *s>0.0 && *s<1e9).ok_or("Unknown clip duration")?;
    let language=p.streams.iter().find(|s|s.codec_type.as_deref()==Some("audio")).and_then(|s|s.tags.get("language")).cloned();
    let streams:Vec<_> = p.streams.into_iter().map(|s| Stream { codec_type:s.codec_type.unwrap_or_default(),codec_name:s.codec_name.unwrap_or_default(),width:s.width,height:s.height,pix_fmt:s.pix_fmt,time_base:s.time_base,r_frame_rate:s.r_frame_rate,sample_rate:s.sample_rate,channels:s.channels,attached_pic:s.disposition.get("attached_pic")==Some(&1) }).collect();
    if !streams.iter().any(|s| s.codec_type=="video") { return Err("File has no video stream".into()); }
    Ok(((secs*1000.0).round() as u64,streams,language))
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct ImportReport { pub clips:Vec<Clip>, pub source_directory:String, pub unmatched_subtitles:Vec<String>, pub errors:Vec<String> }
fn direct_files(dir:&Path)->Result<Vec<PathBuf>>{
    Ok(fs::read_dir(dir).map_err(err)?.collect::<std::io::Result<Vec<_>>>().map_err(err)?.into_iter().map(|e|e.path()).filter(|p|p.is_file()).collect())
}
fn is_upscaled(dir:&Path)->bool{
    dir.file_name().is_some_and(|n|n.to_string_lossy().to_ascii_lowercase().starts_with("upscaled"))
}
fn find_upscaled(dir:&Path,depth:u8,found:&mut Vec<PathBuf>)->Result<()>{
    if depth==0{return Ok(())}
    for item in fs::read_dir(dir).map_err(err)?{
        let item=item.map_err(err)?;
        if !item.file_type().map_err(err)?.is_dir(){continue}
        let path=item.path();
        if is_upscaled(&path) && direct_files(&path)?.iter().any(|p|video_file(p)){found.push(path)}else{find_upscaled(&path,depth-1,found)?;}
    }
    Ok(())
}
pub fn import_dir(dir:&Path,ffprobe:&str)->Result<ImportReport>{
    if !dir.is_dir() || !dir.is_absolute() { return Err("Select an absolute media folder".into()); }
    let mut candidates=Vec::new();
    if !is_upscaled(dir){find_upscaled(dir,4,&mut candidates)?}
    if candidates.len()>1{return Err("Several upscaled folders found. Choose a specific folder to avoid combining different projects.".into())}
    let media_dir=candidates.first().map(PathBuf::as_path).unwrap_or(dir);
    let mut files=direct_files(media_dir)?;
    files.sort_by_key(|p|file_name(p).to_ascii_lowercase());
    let subs=folder_subtitles(media_dir)?;
    let mut clip_files:BTreeMap<String,Vec<PathBuf>>=BTreeMap::new();
    for path in files.into_iter().filter(|p|video_file(p)){
        clip_files.entry(clean_stem(&file_name(&path))).or_default().push(path);
    }
    let mut selected=Vec::new();
    for (stem,choices) in clip_files{
        // A recognized Topaz export suffix wins over the original.
        let exports:Vec<_>=choices.iter().filter(|p|file_name(p).to_ascii_lowercase()!=stem).collect();
        let p=match (choices.len(),exports.len()){
            (1,_)=>&choices[0],(_,1)=>exports[0],
            _=>return Err(format!("Several clips have the same base name ({stem}); select an unambiguous upscaled folder.")),
        };
        selected.push(p.clone());
    }
    assemble_import(selected,subs,media_dir.to_string_lossy().into_owned(),ffprobe)
}
fn folder_subtitles(media_dir:&Path)->Result<Vec<PathBuf>>{
    let mut subs:Vec<_>=direct_files(media_dir)?.into_iter().filter(|p|p.extension().is_some_and(|e|e.eq_ignore_ascii_case("srt"))).collect();
    if is_upscaled(media_dir){
        if let Some(parent)=media_dir.parent(){
            for entry in fs::read_dir(parent).map_err(err)?{
                let entry=entry.map_err(err)?;
                if entry.file_type().map_err(err)?.is_dir() && entry.file_name().to_string_lossy().eq_ignore_ascii_case("original"){
                    subs.extend(direct_files(&entry.path())?.into_iter().filter(|p|p.extension().is_some_and(|e|e.eq_ignore_ascii_case("srt"))));
                }
            }
        }
    }
    Ok(subs)
}
pub fn import_files(paths:Vec<PathBuf>,ffprobe:&str)->Result<ImportReport>{
    let mut directories=BTreeSet::new();
    for p in &paths{
        if !p.is_absolute() || !p.is_file() || !video_file(p){return Err(format!("Not a supported video file: {}",p.display()))}
        if let Some(dir)=p.parent(){directories.insert(dir.to_path_buf());}
    }
    let mut subs=Vec::new();
    for dir in &directories{subs.extend(folder_subtitles(dir)?);}
    subs.sort();subs.dedup();
    let source=if directories.len()==1{directories.first().unwrap().to_string_lossy().into_owned()}else{"selected files".into()};
    assemble_import(paths,subs,source,ffprobe)
}
fn assemble_import(mut paths:Vec<PathBuf>,subs:Vec<PathBuf>,source_directory:String,ffprobe:&str)->Result<ImportReport>{
    paths.sort();paths.dedup();
    let mut clips=Vec::new();
    let mut matched=BTreeSet::new();
    let mut errors=Vec::new();
    for p in paths {
        let (duration_ms,streams)=match probe(&p,ffprobe){Ok(v)=>v,Err(e)=>{errors.push(format!("{}: {e}",p.display()));continue}};
        // Only match subtitles from the selected file's own folder or its Original sibling.
        let candidates:Vec<_>=subs.iter().filter(|s|s.parent()==p.parent()||p.parent().is_some_and(|d|is_upscaled(d)&&s.parent().is_some_and(|sd|sd.parent()==d.parent()&&sd.file_name().is_some_and(|n|n.eq_ignore_ascii_case("original"))))).cloned().collect();
        let (subtitles,warnings)=unique_subtitles(&p,&candidates);
        for sub in &subtitles {let key=subtitle_key(Path::new(&sub.path));matched.extend(candidates.iter().filter(|p|subtitle_key(p)==key).cloned());}
        clips.push(Clip{path:p.to_string_lossy().into_owned(),label:file_name(&p),duration_ms,repeats:1,trim_start_ms:0,trim_end_ms:None,group_repeat_copy:None,chapter:true,streams,subtitles,warnings,identity:Default::default()});
    }
    if clips.is_empty(){return Err(if errors.is_empty(){"No video clips in the selected folder or files.".into()}else{errors.join("\n")})}
    let unmatched_subtitles=subs.iter().filter(|p|!matched.contains(*p)).map(|p|p.to_string_lossy().into_owned()).collect();
    Ok(ImportReport{clips,source_directory,unmatched_subtitles,errors})
}
fn escape_concat(path: &str) -> Result<String> {
    if path.contains(['\n','\r','\0']) || !Path::new(path).is_absolute() { return Err("Unsupported input path".into()); }
    let p = if cfg!(windows) { path.replace('\\',"/") } else { path.to_owned() };
    Ok(format!("file '{}'\n", p.replace('\'', "'\\''")))
}
fn metadata_value(s: &str) -> String { s.replace('\\',"\\\\").replace('=',"\\=").replace(';',"\\;").replace('#',"\\#").replace(['\r','\n']," ") }
fn parse_timestamp(s: &str) -> Result<u64> {
    let s=s.trim().replace('.',",");
    let (time,ms)=s.split_once(',').ok_or("Invalid subtitle timestamp")?;
    let fields: Vec<u64> = time.split(':').map(str::parse).collect::<std::result::Result<_,_>>().map_err(err)?;
    if fields.len()!=3 || fields[1]>=60 || fields[2]>=60 || ms.len()!=3 {return Err("Invalid subtitle timestamp".into())}
    let millis=ms.parse::<u64>().map_err(err)?;
    fields[0].checked_mul(3_600_000).and_then(|v|v.checked_add(fields[1]*60_000+fields[2]*1000+millis)).ok_or("Subtitle timestamp overflow".into())
}
fn stamp(ms: u64) -> String { format!("{:02}:{:02}:{:02},{:03}",ms/3_600_000,ms/60_000%60,ms/1000%60,ms%1000) }
fn parse_srt(text: &str, duration: u64) -> Result<Vec<(u64,u64,String)>> {
    let normalized=text.trim_start_matches('\u{feff}').replace("\r\n","\n").replace('\r',"\n");
    let mut cues=Vec::new();
    for (i,block) in normalized.split("\n\n").filter(|s| !s.trim().is_empty()).enumerate() {
        let mut lines=block.lines();
        let cue=i+1;let context=|message:&str|format!("Cue {cue}: {message}");
        let first=lines.next().ok_or_else(||context("Empty subtitle block"))?;
        let timing=if first.contains("-->"){first}else{lines.next().ok_or_else(||context("Missing subtitle timing"))?};
        let (a,b)=timing.split_once("-->").ok_or_else(||context("Missing subtitle timing"))?;
        let a=parse_timestamp(a).map_err(|e|context(&e))?;let b=parse_timestamp(b.split_whitespace().next().ok_or_else(||context("Missing subtitle end"))?).map_err(|e|context(&e))?;
        if a>=b || a>=duration {return Err(context(&format!("{} --> {} is not a valid range within the source duration {}. Review the SRT timing before export.",stamp(a),stamp(b),stamp(duration))))}
        cues.push((a,b,lines.collect::<Vec<_>>().join("\n")));
    }
    Ok(cues)
}
fn read_srt(path: &str) -> Result<String> {
    use std::io::Read;
    const LIMIT:u64=16*1024*1024;
    let mut bytes=Vec::new();fs::File::open(path).map_err(err)?.take(LIMIT+1).read_to_end(&mut bytes).map_err(err)?;
    if bytes.len() as u64>LIMIT{return Err("Subtitle file exceeds 16 MiB.".into())}
    decode_srt(bytes)
}
fn decode_srt(bytes:Vec<u8>)->Result<String>{
    if bytes.starts_with(&[0xff,0xfe]) || bytes.starts_with(&[0xfe,0xff]) {
        if (bytes.len()-2)%2!=0 { return Err("Invalid UTF-16 subtitle".into()); }
        let le=bytes[0]==0xff;
        let units:Vec<_>=bytes[2..].chunks_exact(2).map(|x|if le{u16::from_le_bytes([x[0],x[1]])}else{u16::from_be_bytes([x[0],x[1]])}).collect();
        String::from_utf16(&units).map_err(err)
    } else { String::from_utf8(bytes).map_err(|_|"Subtitle is not UTF-8 or BOM-marked UTF-16".into()) }
}
fn intersect_cue(a:u64,b:u64,start:u64,end:u64)->Option<(u64,u64)>{
    let (a,b)=(a.max(start),b.min(end));(a<b).then_some((a,b))
}
pub(crate) type Cue=(u64,u64,String);
pub(crate) type SubtitleTimeline=BTreeMap<String,Vec<Cue>>;
fn timeline_duration(p:&Project)->Result<u64>{
    p.clips.iter().try_fold(0u64,|sum,c|sum.checked_add(c.effective_duration().checked_mul(u64::from(c.repeats)).ok_or("Timeline duration overflow")?).ok_or("Timeline duration overflow".into()))
}
// MP4 mov_text cannot preserve overlapping packets. Split overlaps into
// non-overlapping intervals with both active texts, also used in preview/burn-in.
fn merge_overlaps(mut cues:Vec<Cue>)->Vec<Cue>{
    cues.sort_by_key(|c|c.0);
    if cues.windows(2).all(|w|w[0].1<=w[1].0){return cues}
    let mut events:BTreeMap<u64,Vec<(bool,usize)>>=BTreeMap::new();
    for (i,(a,b,_)) in cues.iter().enumerate(){events.entry(*a).or_default().push((true,i));events.entry(*b).or_default().push((false,i));}
    let mut active=BTreeSet::<usize>::new();let mut previous=0;let mut result:Vec<Cue>=Vec::new();
    for (time,changes) in events{
        if time>previous&&!active.is_empty(){
            let content=active.iter().map(|i|cues[*i].2.as_str()).collect::<Vec<_>>().join("\n");
            if let Some(last)=result.last_mut().filter(|c|c.1==previous&&c.2==content){last.1=time}else{result.push((previous,time,content))}
        }
        for (start,i) in changes{if start{active.insert(i);}else{active.remove(&i);}}
        previous=time;
    }
    result
}
pub(crate) fn timeline_subtitles(p:&Project,only:Option<&str>)->Result<SubtitleTimeline>{
    p.validate()?;
    let total=timeline_duration(p)?;let mut cursor=0u64;let mut all=SubtitleTimeline::new();
    for clip in &p.clips{
        let mut languages=BTreeSet::new();let mut subtitles=Vec::new();
        for sub in &clip.subtitles{
            if only.is_some_and(|lang|lang!=sub.language){continue}
            if !languages.insert(&sub.language){return Err(format!("Multiple {} subtitles for {} (duplicate: {})",sub.language,clip.label,sub.path))}
            let context=|e:String|format!("Subtitle {} for clip \"{}\": {e}",sub.path,clip.label);
            let cues=parse_srt(&read_srt(&sub.path).map_err(&context)?,clip.duration_ms).map_err(context)?;
            subtitles.push((&sub.language,cues));
        }
        // A natural source boundary is continuous in the output. Only a
        // deliberately shortened end or the entire timeline end caps a cue.
        let limit=if clip.trim_end()<clip.duration_ms{clip.trim_end()}else{u64::MAX};
        for _ in 0..clip.repeats{
            for (lang,cues) in &subtitles{
                for (a,b,text) in cues{
                    if let Some((a,b))=intersect_cue(*a,*b,clip.trim_start_ms,limit){
                        let a=cursor.saturating_add(a-clip.trim_start_ms);
                        let b=cursor.saturating_add(b-clip.trim_start_ms).min(total);
                        if a<b{all.entry((*lang).clone()).or_default().push((a,b,text.clone()));}
                    }
                }
            }
            cursor+=clip.effective_duration();
        }
    }
    Ok(all.into_iter().map(|(lang,cues)|(lang,merge_overlaps(cues))).collect())
}
pub(crate) fn slice_subtitles(all:SubtitleTimeline,start:u64,end:u64)->SubtitleTimeline{
    all.into_iter().filter_map(|(lang,cues)|{
        let clipped:Vec<_>=cues.into_iter().filter_map(|(a,b,text)|intersect_cue(a,b,start,end).map(|(a,b)|(a-start,b-start,text))).collect();
        (!clipped.is_empty()).then_some((lang,clipped))
    }).collect()
}
fn subtitle_language<'a>(tracks:&'a TrackMetadata,source:&'a str)->&'a str{
    tracks.subtitle_languages.get(source).filter(|s|!s.is_empty()).map(String::as_str).unwrap_or(source)
}
fn validate_streams(p: &Project) -> Result<()> {
    let first=p.clips.first().ok_or("Timeline is empty")?;
    let s=&first.streams;
    if s.iter().filter(|x|x.codec_type=="video").count()!=1 || s.iter().any(|x|x.attached_pic) || s.iter().filter(|x|x.codec_type=="audio").count()>1 || s.iter().any(|x|!["video","audio"].contains(&x.codec_type.as_str())) {return Err("First export supports one video and optional audio stream; extra native streams must be handled explicitly.".into())}
    if p.clips.iter().any(|c| c.streams!=*s) {return Err("Clips have different stream layouts or timing. Normalize incompatible inputs before concat; no data was changed.".into())}
    if let Some(crop)=&p.crop {
        let v=s.iter().find(|x|x.codec_type=="video").ok_or("No video stream")?;
        if crop.width==0 || crop.height==0 || [crop.width,crop.height,crop.x,crop.y].iter().any(|n|n%2!=0) || crop.x.checked_add(crop.width).is_none_or(|n|n>v.width.unwrap_or(0)) || crop.y.checked_add(crop.height).is_none_or(|n|n>v.height.unwrap_or(0)) {return Err("Crop must use even values inside the source frame.".into())}
    }
    Ok(())
}
fn cut_units(ms:u64,rate:u64)->Result<u64>{
    ms.checked_mul(rate).map(|n|n.div_ceil(1000)).ok_or("Trim offset overflow".into())
}
fn timeline_units(ms:u64,rate:u64)->Result<u64>{
    ms.checked_mul(rate).and_then(|n|n.checked_add(500)).map(|n|n/1000).ok_or("Timeline duration overflow".into())
}
pub fn export(p:&Project, directory:&Path, ffmpeg:&str, ffprobe:&str)->Result<ExportJob>{
    export_with_subtitles(p,directory,ffmpeg,ffprobe,None)
}
pub(crate) fn export_with_subtitles(p:&Project,directory:&Path,ffmpeg:&str,ffprobe:&str,subtitles:Option<SubtitleTimeline>)->Result<ExportJob>{
    p.validate()?; validate_streams(p)?;
    if !directory.is_absolute() || !directory.is_dir() { return Err("Select an existing output directory".into()); }
    let trimmed=p.clips.iter().any(Clip::is_trimmed);
    let rate=p.resolved_output_fps()?;
    let fps=rate.as_str();
    let (fps_num,fps_den)=rate.ratio();
    let mut concat="ffconcat version 1.0\n".to_owned();
    let mut graph=String::new();
    let mut inputs=Vec::new();
    let audio=p.clips[0].streams.iter().find(|s|s.codec_type=="audio");
    let sample_rate=if trimmed {
        audio.map(|s|s.sample_rate.as_deref().and_then(|s|s.parse::<u64>().ok()).filter(|n|*n>0&&*n<=384000).ok_or("Unknown audio sample rate")).transpose()?
    }else{None};
    let mut metadata=";FFMETADATA1\n".to_owned();
    let all_cues=match subtitles{Some(cues)=>cues,None=>timeline_subtitles(p,None)?};
    let mut cursor=0u64;
    let mut first_audio_language=None;
    for clip in &p.clips {
        if !Path::new(&clip.path).is_file() {return Err(format!("Missing clip: {}",clip.label))}
        let (actual_ms, actual_streams, language) = probe_with_audio_language(Path::new(&clip.path), ffprobe)?;
        if cursor==0{first_audio_language=language;}
        if actual_ms != clip.duration_ms || actual_streams != clip.streams { return Err(format!("Clip metadata changed: {}; import it again before exporting.", clip.label)); }
        let start=cursor;
        for _ in 0..clip.repeats {
            let next=cursor.checked_add(clip.effective_duration()).ok_or("Timeline duration overflow")?;
            if trimmed {
                // ponytail: independent decoded inputs keep seeking/repeats exact and avoid temporary re-encodes.
                // Limit concurrent input decoders and Windows command size; large jobs should be split.
                if inputs.len()>=64 { return Err("Trimmed exports support at most 64 clip occurrences (including repeats); split a larger project into smaller exports.".into()); }
                escape_concat(&clip.path)?;
                let i=inputs.len();
                inputs.push(clip.path.clone());
                let frames=rate.timeline_units(next)?-rate.timeline_units(cursor)?;
                if frames==0{return Err("A clip occurrence is shorter than one output frame; adjust the trim.".into())}
                let start_frame=rate.cut_units(clip.trim_start_ms)?;
                let end_frame=rate.cut_units(clip.trim_end())?;
                if end_frame<=start_frame {return Err(format!("Trim for {} contains no frame at {} fps. Extend the trim or select a higher output frame rate.",clip.label,rate.label()))}
                // Resample before trimming, so even lower-frame-rate inputs have the requested CFR sampling grid.
                // At most two cloned boundary frames cover rounding without extending source content past the cut.
                let denoise=p.denoise.prefix();
                graph.push_str(&format!("[{i}:v:0]{denoise}fps={fps}:start_time=0,trim=start_frame={start_frame}:end_frame={end_frame},setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop=2,trim=end_frame={frames},setpts=N/(({fps})*TB)[v{i}];\n"));
                if let Some(rate)=sample_rate {
                    let samples=timeline_units(next,rate)?-timeline_units(cursor,rate)?;
                    let start_sample=cut_units(clip.trim_start_ms,rate)?;
                    let end_sample=cut_units(clip.trim_end(),rate)?;
                    graph.push_str(&format!("[{i}:a:0]aresample=first_pts=0,atrim=start_sample={start_sample}:end_sample={end_sample},asetpts=N/SR/TB,apad=whole_len={samples},atrim=end_sample={samples}[a{i}];\n"));
                }
            } else { concat.push_str(&escape_concat(&clip.path)?); }
            cursor=next;
        }
        if clip.chapter { metadata.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={start}\nEND={cursor}\ntitle={}\n",metadata_value(&clip.label))); }
    }
    let burn=&p.tracks.burn_in;
    let burning=!burn.language.is_empty();
    if burning {
        if !all_cues.contains_key(&burn.language) {return Err(format!("No retained subtitle cues for burn-in language {}. Select another language or disable burn-in.",burn.language))}
        require_subtitle_filter(ffmpeg)?;
    }
    // Create a fresh job folder. Existing output files and source footage are never overwritten.
    let folder=tempfile::Builder::new().prefix("shipwright-job-").tempdir_in(directory).map_err(err)?;
    let dir=folder.path();
    let cover=p.tracks.cover_art.as_ref().map(|image|stage_cover(image,dir,ffmpeg,ffprobe)).transpose()?;
    if !trimmed{fs::write(dir.join("inputs.ffconcat"),concat).map_err(err)?;}

    fs::write(dir.join("chapters.ffmetadata"),metadata).map_err(err)?;
    let mut args=p.encoder.global_args();
    args.push("-n".into());
    let metadata_index=if trimmed {
        args.extend(["-filter_complex_threads".into(),"1".into()]);
        for path in &inputs{args.extend(["-threads".into(),"1".into(),"-i".into(),path.clone()]);}
        inputs.len()
    }else{
        args.extend(["-f".into(),"concat".into(),"-safe".into(),"0".into(),"-i".into(),"inputs.ffconcat".into()]);
        1
    };
    args.extend(["-f".into(),"ffmetadata".into(),"-i".into(),"chapters.ffmetadata".into()]);
    let t=&p.tracks;
    let mut source_languages:Vec<_>=all_cues.keys().cloned().collect();
    source_languages.sort_by_key(|source|subtitle_language(t,source)!="eng");
    for lang in &source_languages {
        let cues=&all_cues[lang];
        let mut srt=String::new();
        for (i,(a,b,txt)) in cues.iter().enumerate(){srt.push_str(&format!("{}\n{} --> {}\n{}\n\n",i+1,stamp(*a),stamp(*b),txt))}
        let filename=format!("subtitles-{lang}.srt");
        fs::write(dir.join(&filename),srt).map_err(err)?;
        if lang!=&burn.language {args.extend(["-i".into(),filename]);}
    }
    // Do not mux the burned language twice; remaining languages remain selectable.
    source_languages.retain(|source|source!=&burn.language);
    let cover_index=metadata_index+1+source_languages.len();
    if let Some((name,_))=&cover{args.extend(["-f".into(),"image2".into(),"-pattern_type".into(),"none".into(),"-i".into(),name.clone()]);}
    if trimmed {
        args.extend([crate::encoders::filter_graph_file_option(ffmpeg)?.into(),"trim.ffgraph".into(),"-map".into(),"[outv]".into()]);
        if audio.is_some(){args.extend(["-map".into(),"[outa]".into()]);}
    }else{args.extend(["-map".into(),"0:v:0".into(),"-map".into(),"0:a:0?".into()]);}
    args.extend(["-map_metadata".into(),metadata_index.to_string(),"-map_chapters".into(),metadata_index.to_string()]);
    // Filtergraph outputs do not inherit source stream tags automatically. Match
    // the untrimmed concat path's first-source metadata before explicit overrides.
    if trimmed {
        args.extend(["-map_metadata:s:v:0".into(),"0:s:v:0".into()]);
        if audio.is_some(){args.extend(["-map_metadata:s:a:0".into(),"0:s:a:0".into()]);}
    }
    if !t.video_language.is_empty(){args.extend(["-metadata:s:v:0".into(),format!("language={}",t.video_language)])}
    if p.clips[0].streams.iter().any(|s|s.codec_type=="audio")&&!t.audio_language.is_empty(){args.extend(["-metadata:s:a:0".into(),format!("language={}",t.audio_language)])}
    let mut video_title=t.video_title.clone();
    if !t.hard_subtitle_language.is_empty(){
        if !video_title.is_empty(){video_title.push_str(" · ");}
        video_title.push_str(&format!("Hardcoded subtitles ({})",t.hard_subtitle_language));
    }
    if burning {
        if !video_title.is_empty(){video_title.push_str(" · ");}
        video_title.push_str(&format!("Burned subtitles ({})",subtitle_language(t,&burn.language)));
    }
    if !video_title.is_empty(){args.extend(["-metadata:s:v:0".into(),format!("title={video_title}"),"-metadata:s:v:0".into(),format!("handler_name={video_title}")])}
    let mut languages=Vec::new();
    let audio_language=if t.audio_language.is_empty(){first_audio_language.as_deref().unwrap_or("")}else{&t.audio_language};
    let japanese_audio=audio.is_some()&&(audio_language.eq_ignore_ascii_case("jpn")||audio_language.eq_ignore_ascii_case("ja"));
    for (i,source) in source_languages.iter().enumerate() {
        let lang=subtitle_language(t,source);
        let disposition=if !burning&&i==0&&lang=="eng"&&japanese_audio{"default"}else{"0"};
        args.extend(["-map".into(),format!("{}:s:0",i+metadata_index+1),format!("-metadata:s:s:{i}"),format!("language={lang}"),format!("-disposition:s:{i}"),disposition.into()]);
        languages.push(lang.to_owned());
    }
    if cover.is_some(){
        args.extend(["-map".into(),format!("{cover_index}:v:0"),"-c:v:1".into(),"copy".into(),"-disposition:v:1".into(),"attached_pic".into()]);
    }
    let mut filter=if let Some(c)=&p.crop {format!("crop={}:{}:{}:{},fps={fps}",c.width,c.height,c.x,c.y)} else {format!("fps={fps}")};
    // Decoded trimmed inputs have already been filtered above. Never apply denoise twice.
    if !trimmed {filter.insert_str(0,p.denoise.prefix());}
    if burning {filter.push(',');filter.push_str(&burn.filter()?);}
    let mut video_args=p.encoder.video_args(filter,p.crf,&p.preset);
    if trimmed {
        for i in 0..inputs.len(){graph.push_str(&format!("[v{i}]"));}
        graph.push_str(&format!("concat=n={}:v=1:a=0,settb={fps_den}/{fps_num},setpts=N,{}[outv]",inputs.len(),video_args[1]));
        if audio.is_some(){
            graph.push_str(";\n");
            for i in 0..inputs.len(){graph.push_str(&format!("[a{i}]"));}
            graph.push_str(&format!("concat=n={}:v=0:a=1[outa]",inputs.len()));
        }
        fs::write(dir.join("trim.ffgraph"),graph).map_err(err)?;
        video_args.drain(..2); // Already placed the encoder-specific filter (including QSV upload) in the graph.
    }
    if cover.is_some(){
        // Only the actual timeline is filtered/re-encoded; the second video slot is
        // a single stream-copied image. Encoder private options are also scoped.
        for key in video_args.iter_mut().step_by(2){
            *key=if key=="-vf"{"-filter:v:0".into()}else if key.ends_with(":v"){format!("{key}:0")}else{format!("{key}:v:0")};
        }
    }
    args.extend(video_args);
    args.extend(["-tag:v:0".into(),"hvc1".into(),"-c:a".into(),"aac".into(),"-b:a".into(),"192k".into(),"-c:s".into(),"mov_text".into(),"-movflags".into(),"+faststart".into(),"output.mp4".into()]);
    if trimmed && args.iter().map(|s|s.encode_utf16().count()*2+3).sum::<usize>()>24000 {
        return Err("Trimmed export command is too long for portable Windows execution; split the project or shorten input paths.".into());
    }
    fs::write(dir.join("ffmpeg-args.json"),serde_json::to_vec_pretty(&args).map_err(err)?).map_err(err)?;
    fs::write(dir.join("run.ps1"),"param([string]$FFmpeg='ffmpeg')\nPush-Location -LiteralPath $PSScriptRoot\ntry { $encodeArgs = Get-Content -Raw -LiteralPath 'ffmpeg-args.json' | ConvertFrom-Json; & $FFmpeg @encodeArgs; if ($LASTEXITCODE -ne 0) { throw ('FFmpeg failed: '+$LASTEXITCODE) } } finally { Pop-Location }\n").map_err(err)?;
    let video=p.clips[0].streams.iter().find(|v|v.codec_type=="video"&&!v.attached_pic).ok_or("Missing timeline video")?;
    let expected_dimensions=if let Some(c)=&p.crop{(c.width,c.height)}else{(video.width.ok_or("Unknown source width")?,video.height.ok_or("Unknown source height")?)};
    let dir=folder.keep();
    Ok(ExportJob{directory:dir.to_string_lossy().into_owned(),args,duration_ms:cursor,languages,output_fps:rate,expected_frames:if trimmed{Some(rate.timeline_units(cursor)?)}else{None},expected_cover:cover.map(|(_,info)|info),expected_dimensions})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn optional_cover_art_is_attached_not_a_timeline_stream(){
        if Command::new("ffmpeg").arg("-version").output().is_err()||Command::new("ffprobe").arg("-version").output().is_err(){return}
        let root=tempfile::tempdir().unwrap();let src=root.path().join("synthetic.mp4");
        let made=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","color=blue:s=96x64:r=60:d=1","-f","lavfi","-i","sine=frequency=440:duration=1","-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-shortest"]).arg(&src).output().unwrap();
        assert!(made.status.success(),"{}",String::from_utf8_lossy(&made.stderr));
        fs::write(root.path().join("synthetic.eng.srt"),"1\n00:00:00,250 --> 00:00:00,500\nTest\n").unwrap();
        let clips=import_dir(root.path(),"ffprobe").unwrap().clips;
        let mut p:Project=serde_json::from_value(serde_json::json!({"version":1,"name":"Cover","clips":clips,"crf":20,"preset":"fast","crop":null})).unwrap();
        assert!(p.tracks.cover_art.is_none());
        let original=fs::read(&src).unwrap();
        let corrupt=root.path().join("fake.png");fs::write(&corrupt,b"not an image").unwrap();
        p.tracks.cover_art=Some(CoverArt{path:corrupt.to_string_lossy().into_owned(),identity:Default::default()});
        assert!(export(&p,root.path(),"ffmpeg","ffprobe").err().unwrap().contains("not a valid JPEG or PNG"));
        for ext in ["", "png", "jpg"]{
            let mut image_bytes=None;
            let image=root.path().join(format!("art with spaces.{ext}"));
            p.tracks.cover_art=if ext.is_empty(){None}else{
                let made=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","color=red:s=128x96","-frames:v","1","-threads","1"]).arg(&image).output().unwrap();
                assert!(made.status.success(),"{}",String::from_utf8_lossy(&made.stderr));
                image_bytes=Some(fs::read(&image).unwrap());
                Some(CoverArt{path:image.to_string_lossy().into_owned(),identity:Default::default()})
            };
            if !ext.is_empty(){
                let cancel=std::sync::atomic::AtomicBool::new(false);
                crate::identity::fill(&mut p,&cancel,|_|{}).unwrap();
                assert_eq!(p.tracks.cover_art.as_ref().unwrap().identity.sha256.as_ref().unwrap().len(),64);
                let value=serde_json::to_value(&p).unwrap();assert!(value["tracks"]["coverArt"]["sha256"].is_string());
            }
            for trimmed in [false,true]{
                p.clips[0].trim_start_ms=if trimmed{125}else{0};p.clips[0].trim_end_ms=if trimmed{Some(875)}else{None};
                p.clips[0].repeats=if trimmed{2}else{1};
                p.crop=if trimmed{Some(Crop{width:80,height:48,x:8,y:8})}else{None};
                let job=export(&p,root.path(),"ffmpeg","ffprobe").unwrap();
                assert_eq!(job.expected_cover.is_some(),!ext.is_empty());
                assert_eq!(job.expected_dimensions,if trimmed{(80,48)}else{(96,64)});
                let dir=Path::new(&job.directory);
                if let Some(bytes)=&image_bytes{assert_eq!(fs::read(dir.join(if ext=="png"{"cover.png"}else{"cover.jpg"})).unwrap(),*bytes)}
                let runner=crate::encoding::Runner::default();
                runner.remember(job.clone(),"ffmpeg","ffprobe").unwrap();runner.start("ffmpeg","ffprobe").unwrap();
                let deadline=std::time::Instant::now()+std::time::Duration::from_secs(60);
                loop{let state=runner.status().unwrap();if state.state=="complete"{break}
                    assert!(["running","verifying"].contains(&state.state.as_str())&&std::time::Instant::now()<deadline,"{} {:?}",state.message,fs::read_to_string(dir.join("ffmpeg.log")));
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let output=dir.join("output.mp4");
                let (duration,streams)=probe(&output,"ffprobe").unwrap();
                assert!(duration.abs_diff(job.duration_ms)<50);
                let primary:Vec<_>=streams.iter().filter(|v|v.codec_type=="video"&&!v.attached_pic).collect();
                assert_eq!(primary.len(),1);
                assert_eq!((primary[0].width,primary[0].height),(Some(job.expected_dimensions.0),Some(job.expected_dimensions.1)));
                assert_eq!(streams.iter().filter(|s|s.attached_pic).count(),usize::from(!ext.is_empty()));
                assert_eq!(streams.iter().filter(|s|s.codec_type=="audio").count(),1);
                assert_eq!(streams.iter().filter(|s|s.codec_type=="subtitle").count(),1);
                if !ext.is_empty(){
                    let cover=streams.iter().find(|v|v.attached_pic).unwrap();
                    assert_eq!(cover.codec_name,if ext=="png"{"png"}else{"mjpeg"});
                    assert_eq!((cover.width,cover.height),(Some(128),Some(96)));
                }
                let probe=Command::new("ffprobe").args(["-v","error","-show_chapters","-of","json"]).arg(&output).output().unwrap();
                let meta:serde_json::Value=serde_json::from_slice(&probe.stdout).unwrap();
                assert_eq!(meta["chapters"].as_array().unwrap().len(),1);
                assert_eq!(fs::read(&src).unwrap(),original);
                if let Some(bytes)=&image_bytes{assert_eq!(fs::read(&image).unwrap(),*bytes)}
            }
        }
        for encoder in [crate::encoders::Encoder::Nvenc,crate::encoders::Encoder::Amf,crate::encoders::Encoder::Qsv] {
            p.encoder.selected=encoder;
            let job=export(&p,root.path(),"ffmpeg","ffprobe").unwrap();
            assert!(job.args.windows(2).any(|a|a[0]=="-c:v:1"&&a[1]=="copy"));
            assert!(job.args.iter().any(|a|a=="-pix_fmt:v:0"));
        }
    }
    #[test] fn selectable_output_frame_rates(){
        assert!(serde_json::from_str::<FrameRate>("\"1/0\"").is_err());
        assert_eq!(FrameRate::F2997.timeline_units(1551).unwrap(),46);
        assert_eq!(FrameRate::F5994.timeline_units(1001000).unwrap(),60000);
        if Command::new("ffmpeg").arg("-version").output().is_err() || Command::new("ffprobe").arg("-version").output().is_err(){return}
        let tmp=tempfile::tempdir().unwrap();
        let source=tmp.path().join("synthetic.mp4");
        let made=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","color=black:s=64x64:r=120:d=1","-f","lavfi","-i","sine=frequency=440:duration=1","-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-shortest"]).arg(&source).output().unwrap();
        assert!(made.status.success(),"{}",String::from_utf8_lossy(&made.stderr));
        fs::write(tmp.path().join("synthetic.eng.srt"),"1\n00:00:00,250 --> 00:00:00,500\nTest\n").unwrap();
        let mut p=Project{version:1,name:"FPS".into(),clips:import_dir(tmp.path(),"ffprobe").unwrap().clips,crf:20,preset:"fast".into(),output_fps:Default::default(),denoise:Default::default(),crop:None,preview_muted:true,tracks:Default::default(),encoder:Default::default()};
        let mut old=serde_json::to_value(&p).unwrap();old.as_object_mut().unwrap().remove("outputFps");
        assert_eq!(serde_json::from_value::<Project>(old).unwrap().output_fps,OutputFps::Fixed(FrameRate::F60));
        assert_eq!(serde_json::from_str::<OutputFps>("\"original\"").unwrap(),OutputFps::Original(OriginalRate::Original));
        assert_eq!(serde_json::to_string(&OutputFps::Original(OriginalRate::Original)).unwrap(),"\"original\"");
        p.output_fps=OutputFps::Original(OriginalRate::Original);
        assert_eq!(p.resolved_output_fps().unwrap(),FrameRate::F120);
        let original=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
        assert_eq!(original.output_fps,FrameRate::F120);
        for (source_rate,expected) in [("120000/2000",Some(FrameRate::F60)),("60000/1001",Some(FrameRate::F5994)),("48/1",Some(FrameRate(48,1))),("0/0",None),("241/1",None)] {
            let mut sample=p.clone();
            sample.clips[0].streams.iter_mut().find(|s|s.codec_type=="video").unwrap().r_frame_rate=Some(source_rate.into());
            assert_eq!(sample.resolved_output_fps().ok(),expected);
        }
        let mut mixed=p.clone();
        let mut different=mixed.clips[0].clone();different.streams.iter_mut().find(|s|s.codec_type=="video").unwrap().r_frame_rate=Some("60/1".into());
        mixed.clips.push(different);assert!(mixed.resolved_output_fps().is_err());
        let mut empty=p.clone();empty.clips.clear();assert!(empty.resolved_output_fps().is_err());
        for rate in [FrameRate::F24,FrameRate::F25,FrameRate::F30,FrameRate::F50,FrameRate::F60,FrameRate::F120,FrameRate::F23976,FrameRate::F2997,FrameRate::F5994] {
            p.output_fps=OutputFps::Fixed(rate);
            for trimmed in [false,true] {
                let c=&mut p.clips[0];c.repeats=if trimmed {3}else{1};c.trim_start_ms=if trimmed {125}else{0};c.trim_end_ms=if trimmed {Some(642)}else{None};
                let job=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
                let output=Path::new(&job.directory).join("output.mp4");
                let mut args=job.args.clone();let end=args.len()-1;
                args.splice(end..end,["-x265-params".to_owned(),"pools=1:frame-threads=1:log-level=error".to_owned()]);
                let run=Command::new("ffmpeg").current_dir(&job.directory).args(["-v","error","-nostdin"]).args(&args).output().unwrap();
                assert!(run.status.success(),"{} {}",rate.as_str(),String::from_utf8_lossy(&run.stderr));
                assert_eq!(job.output_fps,rate);
                // The untrimmed concat uses the actual video frames; container
                // duration can include a slightly longer AAC tail (FFmpeg 6/7 differ).
                // Trimmed jobs have an explicitly calculated, exact frame count.
                let frames=rate.timeline_units(job.duration_ms).unwrap();
                crate::encoders::verify_main10_rate(&output,"ffprobe",rate,if trimmed{Some(frames)}else{None})
                    .unwrap_or_else(|e|panic!("{} trimmed={trimmed}: {e}",rate.as_str()));
                if !trimmed{
                    let count=Command::new("ffprobe").args(["-v","error","-select_streams","V:0","-show_entries","stream=nb_frames","-of","csv=p=0"]).arg(&output).output().unwrap();
                    let actual=String::from_utf8_lossy(&count.stdout).trim().parse::<u64>().unwrap();
                    // Use the same 50 ms bound as the muxed duration assertion. At 120 fps,
                    // FFmpeg 6 AAC priming can legitimately add three video frames.
                    let (numerator,denominator)=rate.ratio();
                    let tolerance=(50*numerator).div_ceil(1000*denominator).max(1);
                    assert!(actual.abs_diff(frames)<=tolerance,"{} fps: {actual} frames vs nominal {frames} from container duration",rate.as_str());
                }
                let (duration,streams)=probe(&output,"ffprobe").unwrap();
                assert!(duration.abs_diff(job.duration_ms)<=50);
                assert!(streams.iter().any(|v|v.codec_type=="audio"));
                assert!(streams.iter().any(|v|v.codec_type=="subtitle"));
                if trimmed {
                    let metadata=fs::read_to_string(Path::new(&job.directory).join("chapters.ffmetadata")).unwrap();
                    let cues=fs::read_to_string(Path::new(&job.directory).join("subtitles-eng.srt")).unwrap();
                    assert!(metadata.contains("START=0\nEND=1551"));
                    assert!(cues.contains("00:00:00,642 --> 00:00:00,892"));
                }
            }
        }
    }
    #[test] fn original_rate_real_export(){
        if Command::new("ffmpeg").arg("-version").output().is_err() || Command::new("ffprobe").arg("-version").output().is_err(){return}
        for rate in [FrameRate::F120,FrameRate::F5994,FrameRate(48,1)] {
            let tmp=tempfile::tempdir().unwrap();
            let input=tmp.path().join("synthetic.mp4");
            let generated=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i",&format!("color=blue:s=64x64:r={}:d=1",rate.as_str()),"-c:v","libx264","-pix_fmt","yuv420p"]).arg(&input).output().unwrap();
            assert!(generated.status.success());
            let p=Project{version:1,name:"Original".into(),clips:import_dir(tmp.path(),"ffprobe").unwrap().clips,crf:20,preset:"fast".into(),output_fps:OutputFps::Original(OriginalRate::Original),denoise:Default::default(),crop:None,preview_muted:true,tracks:Default::default(),encoder:Default::default()};
            assert_eq!(p.resolved_output_fps().unwrap(),rate);
            let job=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
            let mut args=job.args.clone();let end=args.len()-1;
            args.splice(end..end,["-x265-params".to_owned(),"pools=1:frame-threads=1:log-level=error".to_owned()]);
            let run=Command::new("ffmpeg").current_dir(&job.directory).args(["-v","error","-nostdin"]).args(&args).output().unwrap();
            assert!(run.status.success(),"{}",String::from_utf8_lossy(&run.stderr));
            crate::encoders::verify_main10_rate(&Path::new(&job.directory).join("output.mp4"),"ffprobe",rate,Some(rate.timeline_units(job.duration_ms).unwrap())).unwrap();
        }
    }
    #[test] fn denoise_once_before_resampling(){
        if Command::new("ffmpeg").arg("-version").output().is_err()||Command::new("ffprobe").arg("-version").output().is_err(){return}
        let root=tempfile::tempdir().unwrap();
        let src=root.path().join("noise.mp4");
        let generated=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","testsrc2=s=96x64:r=30:d=2","-vf","noise=alls=12:allf=t","-c:v","libx264","-pix_fmt","yuv420p"]).arg(&src).output().unwrap();
        assert!(generated.status.success(),"{}",String::from_utf8_lossy(&generated.stderr));
        let source=fs::read(&src).unwrap();
        let clips=import_files(vec![src.clone()],"ffprobe").unwrap().clips;
        let mut p:Project=serde_json::from_value(serde_json::json!({"version":1,"name":"Denoise","clips":clips,"crf":20,"preset":"fast","crop":null,"outputFps":"30/1"})).unwrap();
        assert_eq!(p.denoise,Denoise::Off);
        p.crop=Some(Crop{width:92,height:60,x:2,y:2});
        for (mode,trimmed) in [(Denoise::Off,false),(Denoise::Light,false),(Denoise::Medium,true)] {
            p.denoise=mode;
            if trimmed{p.clips[0].trim_start_ms=250;p.clips[0].trim_end_ms=Some(1250);p.clips[0].repeats=2;}
            let job=export(&p,root.path(),"ffmpeg","ffprobe").unwrap();
            if trimmed{
                let graph=fs::read_to_string(Path::new(&job.directory).join("trim.ffgraph")).unwrap();
                assert_eq!(graph.matches("hqdn3d=").count(),2);
                assert!(graph.contains(&format!("[0:v:0]{}fps=",mode.prefix())));
                assert!(!job.args.iter().any(|a|a.contains("hqdn3d")));
            }else{
                let filter=job.args.windows(2).find(|x|x[0]=="-vf").unwrap()[1].as_str();
                assert!(filter.starts_with(&format!("{}crop=",mode.prefix())));
                assert_eq!(filter.matches("hqdn3d=").count(),if mode!=Denoise::Off{1}else{0});
            }
            let mut args=job.args.clone();let end=args.len()-1;
            args.splice(end..end,["-x265-params".to_owned(),"pools=1:frame-threads=1:log-level=error".to_owned()]);
            let run=Command::new("ffmpeg").current_dir(&job.directory).args(["-v","error","-nostdin"]).args(&args).output().unwrap();
            assert!(run.status.success(),"{}",String::from_utf8_lossy(&run.stderr));
            crate::encoders::verify_main10_rate(&Path::new(&job.directory).join("output.mp4"),"ffprobe",job.output_fps,Some(60)).unwrap();
        }
        assert_eq!(fs::read(src).unwrap(),source);
        assert_eq!(serde_json::from_value::<Project>(serde_json::to_value(&p).unwrap()).unwrap().denoise,Denoise::Medium);
    }
    #[test] fn burn_in_real_export(){
        if Command::new("ffmpeg").arg("-version").output().is_err() || Command::new("ffprobe").arg("-version").output().is_err(){return}
        let tmp=tempfile::tempdir().unwrap();
        let input=tmp.path().join("burn.mp4");
        let made=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","color=black:s=320x180:r=60:d=1","-c:v","libx264","-pix_fmt","yuv420p"]).arg(&input).output().unwrap();
        assert!(made.status.success(),"{}",String::from_utf8_lossy(&made.stderr));
        fs::write(tmp.path().join("burn.eng.srt"),"1\n00:00:00,250 --> 00:00:00,750\nTEST\n").unwrap();
        fs::write(tmp.path().join("burn.zho.srt"),"1\n00:00:00,250 --> 00:00:00,750\nOther language\n").unwrap();
        let clips=import_dir(tmp.path(),"ffprobe").unwrap().clips;
        let mut p=Project{version:1,name:"Burn".into(),clips,crf:20,preset:"fast".into(),output_fps:Default::default(),denoise:Denoise::Light,crop:Some(Crop{width:300,height:160,x:10,y:10}),preview_muted:true,tracks:Default::default(),encoder:Default::default()};
        p.clips[0].repeats=2;
        p.tracks.burn_in=SubtitleBurnIn{language:"eng".into(),font_family:"Arial".into(),font_size:32,color:"#ffffff".into()};
        assert!(export(&p,tmp.path(),"shipwright-missing-burn-in-ffmpeg","ffprobe").err().unwrap().contains("subtitle burn-in support"));
        for trimmed in [false,true]{
            if trimmed{p.clips[0].trim_start_ms=200;p.clips[0].trim_end_ms=Some(800);}
            let job=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
            assert_eq!(job.languages,vec!["zho".to_owned()]);
            let dir=Path::new(&job.directory);
            let render=Command::new("ffmpeg").current_dir(dir).args(["-v","error","-nostdin"]).args(&job.args).output().unwrap();
            assert!(render.status.success(),"{}",String::from_utf8_lossy(&render.stderr));
            let path=dir.join("output.mp4");
            let (_,streams)=probe(&path,"ffprobe").unwrap();
            assert_eq!(streams.iter().filter(|s|s.codec_type=="subtitle").count(),1);
            let frame=|at:&str| {
                let out=Command::new("ffmpeg").args(["-v","error","-ss",at,"-i"]).arg(&path).args(["-map","0:v:0","-frames:v","1","-f","rawvideo","-pix_fmt","gray","pipe:1"]).output().unwrap();
                assert!(out.status.success()&&!out.stdout.is_empty());
                out.stdout.into_iter().filter(|v|*v>160).count()
            };
            assert!(frame(if trimmed{"0.2"}else{"0.4"})>30);
            assert!(frame(if trimmed{"0.8"}else{"1.4"})>30);
            assert_eq!(frame("0.0"),0);
            assert_eq!(fs::read_to_string(tmp.path().join("burn.eng.srt")).unwrap(),"1\n00:00:00,250 --> 00:00:00,750\nTEST\n");
        }
    }
    #[test] fn preview_mute_round_trip() {
        let mut legacy=serde_json::json!({"version":1,"name":"legacy","clips":[],"crf":20,"preset":"slow","crop":null});
        let project:Project=serde_json::from_value(legacy.clone()).unwrap();
        assert!(project.preview_muted);assert!(project.tracks.video_language.is_empty());assert!(project.tracks.subtitle_languages.is_empty());
        legacy["previewMuted"]=serde_json::json!(false);
        let project:Project=serde_json::from_value(legacy).unwrap();
        assert!(!project.preview_muted);
        let roundtrip:Project=serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
        assert!(!roundtrip.preview_muted);
    }
    #[test] fn burn_in_defaults_and_filter_validation(){
        let t:TrackMetadata=serde_json::from_str("{}").unwrap();assert!(t.burn_in.language.is_empty());
        let mut burn=SubtitleBurnIn{language:"eng".into(),font_family:"DejaVu Sans".into(),font_size:24,color:"#12a4f0".into()};
        let filter=burn.filter().unwrap();assert!(filter.contains("subtitles-eng.srt")&&filter.contains("FontName=DejaVu Sans,FontSize=24")&&filter.contains("PrimaryColour=&H00f0a412"));
        burn.font_family="Arial',null".into();assert!(burn.filter().is_err());
        burn.font_family="Arial".into();burn.color="#ffffff:".into();assert!(burn.filter().is_err());
        burn.color="#ffffff".into();burn.font_size=65;assert!(burn.filter().is_err());
    }
    #[test] fn subtitle_names(){ assert_eq!(subtitle_key(Path::new("A03sub1.mp4.eng.srt")),("a03sub1".into(),"eng".into())); assert_eq!(subtitle_key(Path::new("A03sub1_4K_60FPS_SDR.chn.srt")),("a03sub1".into(),"zho".into())); }
    #[test] fn subtitle_timeline_preserves_carry_and_trims(){
        let tmp=tempfile::tempdir().unwrap();let first=tmp.path().join("clip.eng.srt");let second=tmp.path().join("next.eng.srt");
        let text="1\r\n00:00:00,700 --> 00:00:02,966\r\n<i>First line</i>\r\n日本語\r\n";
        let mut bytes=vec![0xff,0xfe];for unit in text.encode_utf16(){bytes.extend(unit.to_le_bytes());}fs::write(&first,bytes).unwrap();
        fs::write(&second,"1\n00:00:00,200 --> 00:00:00,800\nNext\n").unwrap();
        let mut p:Project=serde_json::from_value(serde_json::json!({"version":1,"name":"fixture","crf":20,"preset":"fast","crop":null,"clips":[
            {"path":tmp.path().join("clip.mp4"),"label":"clip","durationMs":2500,"repeats":1,"chapter":true,"streams":[],"subtitles":[{"path":first,"language":"eng"}]},
            {"path":tmp.path().join("next.mp4"),"label":"next","durationMs":1000,"repeats":1,"chapter":true,"streams":[],"subtitles":[{"path":second,"language":"eng"}]}
        ]})).unwrap();
        let a="<i>First line</i>\n日本語";
        let expected=vec![(700,2700,a.into()),(2700,2966,format!("{a}\nNext")),(2966,3300,"Next".into())];
        assert_eq!(timeline_subtitles(&p,Some("eng")).unwrap()["eng"],expected);
        let sliced=slice_subtitles(timeline_subtitles(&p,None).unwrap(),2500,3500);
        assert_eq!(sliced["eng"],vec![(0,200,a.into()),(200,466,format!("{a}\nNext")),(466,800,"Next".into())]);
        p.clips[0].trim_end_ms=Some(1500);
        assert_eq!(timeline_subtitles(&p,None).unwrap()["eng"],vec![(700,1500,a.into()),(1700,2300,"Next".into())]);
        p.clips.truncate(1);p.clips[0].trim_end_ms=None;p.clips[0].repeats=2;
        assert_eq!(timeline_subtitles(&p,None).unwrap()["eng"],vec![(700,2966,a.into()),(3200,5000,a.into())]);
        fs::write(&first,"1\n00:00:02,500 --> 00:00:03,100\nInvalid\n").unwrap();
        let message=timeline_subtitles(&p,None).unwrap_err();assert!(message.contains("Cue 1")&&message.contains("source duration 00:00:02,500"));
    }
    #[test]
    fn older_projects_use_cpu_and_preserve_encoder_profiles() {
        let original=r#"{"version":1,"name":"Old project","clips":[],"crf":18,"preset":"slow","crop":null}"#;
        let mut p:Project=serde_json::from_str(original).unwrap();
        assert_eq!(p.encoder.selected,crate::encoders::Encoder::Cpu);
        assert_eq!(p.crf,18);assert!(p.preview_muted);assert!(p.tracks.audio_language.is_empty());p.preview_muted=false;p.tracks.audio_language="jpn".into();
        p.encoder.selected=crate::encoders::Encoder::Nvenc;
        p.encoder.nvenc.quality=24;
        p.encoder.qsv.preset="medium".into();
        let round:Project=serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(round.encoder,p.encoder);
        assert_eq!(round.crf,18);assert!(!round.preview_muted);assert_eq!(round.tracks.audio_language,"jpn");
        round.validate().unwrap();
    }
    #[test] fn timing(){let cues=parse_srt("1\r\n00:00:00,500 --> 00:00:01,250\r\nTest\r\n",2000).unwrap(); assert_eq!(cues,vec![(500,1250,"Test".into())]); assert_eq!(stamp(2500),"00:00:02,500"); assert!(parse_srt("1\n00:00:00,500 --> 00:00:02,250\nTest",2000).is_ok());assert!(parse_srt("1\n00:00:02,000 --> 00:00:02,250\nTest",2000).is_err());}
    #[test]
    fn decoded_trim_export_preserves_timing_and_sources() {
        if Command::new("ffmpeg").arg("-version").output().is_err() || Command::new("ffprobe").arg("-version").output().is_err() { return; }
        for with_audio in [true,false] {
            let tmp=tempfile::tempdir().unwrap();
            let mut originals=Vec::new();
            for (name,color,frequency) in [("first","red","440"),("second","blue","880")] {
                let path=tmp.path().join(format!("{name}.mp4"));
                let mut cmd=Command::new("ffmpeg");
                cmd.args(["-v","error","-f","lavfi","-i",&format!("color=c={color}:s=64x64:r=24:d=1")]);
                if with_audio {cmd.args(["-f","lavfi","-i",&format!("sine=frequency={frequency}:sample_rate=48000:duration=1"),"-af","volume=0:enable='lt(t,0.100)+gte(t,0.750)'","-c:a","aac","-metadata:s:a:0","language=deu","-metadata:s:a:0","handler_name=Original audio","-shortest"]);}
                // Keyframe at time zero is GREEN; outside the trim range is green as well.
                // The chosen cuts are inter-frame, so accidentally using ffconcat inpoint would leak green.
                let limits=if name=="first"{"lt(t,0.125)+gte(t,0.642)"}else{"lt(t,0.200)+gte(t,0.750)"};
                let out=cmd.args(["-vf",&format!("drawbox=x=0:y=0:w=iw:h=ih:color=green:t=fill:enable='{limits}'"),"-c:v","libx264","-pix_fmt","yuv420p","-g","24","-metadata:s:v:0","language=fra","-metadata:s:v:0","handler_name=Original video"]).arg(&path).output().unwrap();
                assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
                originals.push((path.clone(),fs::read(path).unwrap()));
            }
            fs::write(tmp.path().join("first.eng.srt"),"1\n00:00:00,010 --> 00:00:00,100\nExcluded\n\n2\n00:00:00,100 --> 00:00:00,200\nStart overlap\n\n3\n00:00:00,600 --> 00:00:00,900\nEnd overlap\n").unwrap();
            fs::write(tmp.path().join("second.eng.srt"),"1\n00:00:00,250 --> 00:00:00,500\nSecond\n").unwrap();
            let clips=import_dir(tmp.path(),"ffprobe").unwrap().clips;
            let mut p=Project{version:1,name:"Trimmed".into(),clips,crf:20,preset:"fast".into(),output_fps:Default::default(),denoise:Default::default(),crop:None,preview_muted:true,tracks:Default::default(),encoder:Default::default()};
            assert_eq!(p.clips.len(),2);
            assert!(!p.clips[0].is_trimmed());
            let mut old=serde_json::to_value(&p).unwrap();
            for c in old["clips"].as_array_mut().unwrap(){let c=c.as_object_mut().unwrap();c.remove("trimStartMs");c.remove("trimEndMs");}
            let old:Project=serde_json::from_value(old).unwrap();assert!(!old.clips[0].is_trimmed());
            let mut full=old.clone();
            full.clips[0].trim_end_ms=Some(full.clips[0].duration_ms);full.clips[0].repeats=65;
            assert!(!full.clips[0].is_trimmed());
            let full_job=export(&full,tmp.path(),"missing-ffmpeg-must-not-be-probed","ffprobe").unwrap();
            assert!(full_job.expected_frames.is_none());
            assert!(Path::new(&full_job.directory).join("inputs.ffconcat").is_file());
            p.clips[0].trim_start_ms=125;p.clips[0].trim_end_ms=Some(642);p.clips[0].repeats=2;
            p.clips[1].trim_start_ms=233;p.clips[1].trim_end_ms=Some(750);
            // Blank language and title settings preserve the first source tags.
            let preserved=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
            let tags_dir=Path::new(&preserved.directory);
            let run=Command::new("ffmpeg").current_dir(tags_dir).args(["-v","error","-nostdin"]).args(&preserved.args).output().unwrap();
            assert!(run.status.success(),"{}",String::from_utf8_lossy(&run.stderr));
            let probe=Command::new("ffprobe").args(["-v","error","-show_streams","-of","json"]).arg(tags_dir.join("output.mp4")).output().unwrap();
            let tags:serde_json::Value=serde_json::from_slice(&probe.stdout).unwrap();
            let streams=tags["streams"].as_array().unwrap();
            assert!(streams.iter().any(|s|s["codec_type"]=="video"&&s["tags"]["language"]=="fra"&&s["tags"]["handler_name"]=="Original video"));
            if with_audio { assert!(streams.iter().any(|s|s["codec_type"]=="audio"&&s["tags"]["language"]=="deu"&&s["tags"]["handler_name"]=="Original audio")); }
            p.tracks.video_language="eng".into();p.tracks.video_title="Overridden title".into();
            p.tracks.audio_language="jpn".into();p.tracks.subtitle_languages.insert("eng".into(),"fra".into());
            p.validate().unwrap();
            let mut invalid=p.clone();invalid.clips[0].trim_end_ms=Some(130);assert!(invalid.validate().is_err());
            invalid.clips[0].trim_end_ms=Some(1001);assert!(invalid.validate().is_err());
            invalid.clips[0].trim_end_ms=Some(100);assert!(invalid.validate().is_err());
            let job=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
            #[cfg(unix)]
            if with_audio {
                use std::os::unix::fs::PermissionsExt;
                let help=Command::new("ffmpeg").args(["-hide_banner","-h","full"]).output().unwrap();
                if String::from_utf8_lossy(&help.stdout).contains("-filter_complex_script") {
                    let wrapper=tmp.path().join("legacy-ffmpeg");
                    fs::write(&wrapper,"#!/bin/sh\nfor arg in \"$@\"; do [ \"$arg\" = '-/filter_complex' ] && exit 1; done\nexec ffmpeg \"$@\"\n").unwrap();
                    fs::set_permissions(&wrapper,fs::Permissions::from_mode(0o700)).unwrap();
                    let legacy=export(&p,tmp.path(),wrapper.to_str().unwrap(),"ffprobe").unwrap();
                    assert!(legacy.args.iter().any(|a|a=="-filter_complex_script"));
                    let out=Command::new(&wrapper).current_dir(&legacy.directory).args(["-v","error","-nostdin"]).args(&legacy.args).output().unwrap();
                    assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
                    crate::encoders::verify_main10_frames(&Path::new(&legacy.directory).join("output.mp4"),"ffprobe",Some(93)).unwrap();
                }
                assert!(export(&p,tmp.path(),"missing-ffmpeg-must-return-error","ffprobe").err().unwrap().contains("cannot load a trim filter graph"));
            }
            assert_eq!(job.expected_frames,Some(93));assert_eq!(job.duration_ms,1551);
            let dir=Path::new(&job.directory);
            assert!(!dir.join("inputs.ffconcat").exists());
            let cues=fs::read_to_string(dir.join("subtitles-eng.srt")).unwrap();
            assert!(!cues.contains("Excluded"));
            assert!(cues.contains("00:00:00,000 --> 00:00:00,075"));
            assert!(cues.contains("00:00:00,475 --> 00:00:00,517"));
            assert!(cues.contains("00:00:00,517 --> 00:00:00,592"));
            assert!(cues.contains("00:00:01,051 --> 00:00:01,301"));
            let chapters=fs::read_to_string(dir.join("chapters.ffmetadata")).unwrap();
            assert!(chapters.contains("START=0\nEND=1034"));assert!(chapters.contains("START=1034\nEND=1551"));
            let runner=crate::encoding::Runner::default();
            runner.remember(job.clone(),"ffmpeg","ffprobe").unwrap();runner.start("ffmpeg","ffprobe").unwrap();
            for _ in 0..120{if !["running","verifying","cancelling"].contains(&runner.status().unwrap().state.as_str()){break;}std::thread::sleep(std::time::Duration::from_millis(100));}
            assert_eq!(runner.status().unwrap().state,"complete","{}",fs::read_to_string(dir.join("ffmpeg.log")).unwrap());
            let output=dir.join("output.mp4");
            let result=Command::new("ffprobe").args(["-v","error","-show_streams","-show_chapters","-show_format","-of","json"]).arg(&output).output().unwrap();
            let meta:serde_json::Value=serde_json::from_slice(&result.stdout).unwrap();
            let streams=meta["streams"].as_array().unwrap();
            let v=streams.iter().find(|s|s["codec_type"]=="video").unwrap();
            assert_eq!(v["codec_name"],"hevc");assert_eq!(v["profile"],"Main 10");assert_eq!(v["r_frame_rate"],"60/1");assert_eq!(v["nb_frames"],"93");
            assert_eq!(v["tags"]["language"],"eng");assert_eq!(v["tags"]["handler_name"],"Overridden title");
            assert_eq!(streams.iter().filter(|s|s["codec_type"]=="audio").count(),usize::from(with_audio));
            if with_audio {let a=streams.iter().find(|s|s["codec_type"]=="audio").unwrap();assert_eq!(a["tags"]["language"],"jpn");assert!((a["duration"].as_str().unwrap().parse::<f64>().unwrap()-1.551).abs()<0.03);
                // The untrimmed beginning is silent. Check decoded audio actually starts inside the retained sound.
                let pcm=Command::new("ffmpeg").args(["-v","error","-i"]).arg(&output).args(["-map","0:a:0","-t","0.06","-f","s16le","pipe:1"]).output().unwrap();
                assert!(pcm.status.success()&&pcm.stdout.len()>100);
                let audible=pcm.stdout.chunks_exact(2).filter(|b|i16::from_le_bytes([b[0],b[1]]).unsigned_abs()>200).count();
                assert!(audible>pcm.stdout.len()/8,"audio trim retained silence");
            }
            assert!(streams.iter().any(|s|s["codec_type"]=="subtitle"&&s["tags"]["language"]=="fra"));
            let d=meta["format"]["duration"].as_str().unwrap().parse::<f64>().unwrap();assert!((d-1.551).abs()<0.04,"{meta}");
            assert_eq!(meta["chapters"][0]["end_time"],"1.034000");
            assert_eq!(meta["chapters"][1]["start_time"],"1.034000");
            for (at,red) in [("0.000",true),("0.100",true),("0.517",true),("0.700",true),("1.100",false),("1.200",false)] {
                let frame=Command::new("ffmpeg").args(["-v","error","-ss",at,"-i"]).arg(&output).args(["-frames:v","1","-vf","scale=1:1","-pix_fmt","rgb24","-f","rawvideo","pipe:1"]).output().unwrap();
                assert!(frame.status.success()&&frame.stdout.len()==3);
                assert_eq!(frame.stdout[0]>frame.stdout[2],red);
                assert!(frame.stdout[if red{0}else{2}]>frame.stdout[1],"trim leaked discarded green frame at {at}: {:?}",frame.stdout);
            }
            let mut oversized=p.clone();oversized.clips[0].repeats=63;
            let maximum=export(&oversized,tmp.path(),"ffmpeg","ffprobe").unwrap();
            assert_eq!(maximum.duration_ms,64*517);
            oversized.clips[0].repeats=64;
            assert!(export(&oversized,tmp.path(),"ffmpeg","ffprobe").err().unwrap().contains("64 clip occurrences"));
            for (path,bytes) in originals {assert_eq!(fs::read(path).unwrap(),bytes);}
            for encoder in [crate::encoders::Encoder::Nvenc,crate::encoders::Encoder::Amf,crate::encoders::Encoder::Qsv] {
                p.encoder.selected=encoder;
                let plan=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
                let graph=fs::read_to_string(Path::new(&plan.directory).join("trim.ffgraph")).unwrap();
                assert!(graph.contains("format=p010le"));
                assert_eq!(graph.contains("hwupload=extra_hw_frames=32"),encoder==crate::encoders::Encoder::Qsv);
                assert!(!plan.args.iter().any(|a|a=="-vf"));
            }
        }
    }
    #[test]
    fn synthetic_export_round_trip() {
        if Command::new("ffmpeg").arg("-version").output().is_err() || Command::new("ffprobe").arg("-version").output().is_err() { return; }
        let tmp=tempfile::tempdir().unwrap();
        let src=tmp.path().join("clip.mp4");
        let generated=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","color=c=blue:s=64x64:r=60:d=1","-f","lavfi","-i","sine=frequency=440:duration=1","-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-metadata:s:a:0","language=jpn","-shortest"]).arg(&src).output().unwrap();
        assert!(generated.status.success(),"{}",String::from_utf8_lossy(&generated.stderr));
        fs::write(tmp.path().join("clip.eng.srt"),"1\n00:00:00,200 --> 00:00:00,700\nSynthetic caption\n").unwrap();
        fs::write(tmp.path().join("clip.zho.srt"),"1\n00:00:00,300 --> 00:00:00,800\nSecond caption\n").unwrap();
        let mut clips=import_dir(tmp.path(),"ffprobe").unwrap().clips;
        let second=tmp.path().join("second.mp4");fs::copy(&src,&second).unwrap();
        let bad=tmp.path().join("bad.mp4");fs::write(&bad,"not media").unwrap();
        let report=import_files(vec![src.clone(),second.clone(),bad], "ffprobe").unwrap();
        assert_eq!(report.clips.len(),2);assert_eq!(report.errors.len(),1);
        assert_eq!(import_files(vec![second], "ffprobe").unwrap().clips.len(),1);
        assert_eq!(clips.len(),1); clips[0].repeats=2;
        let mut p=Project{version:1,name:"Synthetic".into(),clips,crf:20,preset:"fast".into(),output_fps:Default::default(),denoise:Default::default(),crop:None,preview_muted:true,tracks:Default::default(),encoder:Default::default()};
        let subtitle_path=tmp.path().join("clip.eng.srt");let good=fs::read(&subtitle_path).unwrap();
        fs::write(&subtitle_path,"1\n00:00:08,200 --> 00:00:09,000\nOut of range\n").unwrap();
        let error=export(&p,tmp.path(),"ffmpeg","ffprobe").err().unwrap();assert!(error.contains("clip.eng.srt")&&error.contains("Cue 1")&&error.contains("00:00:09,000"));
        fs::write(&subtitle_path,good).unwrap();
        // An expanded angle group is two ordinary timeline passes through the same sources.
        let mut grouped=p.clone();
        let mut a=grouped.clips[0].clone();a.repeats=1;
        let b=report.clips.iter().find(|c|c.path!=a.path).unwrap().clone();
        let mut a_copy=a.clone();a_copy.group_repeat_copy=Some(true);
        let mut b_copy=b.clone();b_copy.group_repeat_copy=Some(true);
        grouped.clips=vec![a.clone(),b.clone(),a_copy,b_copy];
        let grouped:Project=serde_json::from_slice(&serde_json::to_vec(&grouped).unwrap()).unwrap();grouped.validate().unwrap();
        assert_eq!(grouped.clips[0].group_repeat_copy,None);assert_eq!(grouped.clips[2].group_repeat_copy,Some(true));
        assert_eq!(grouped.clips[0].path,grouped.clips[2].path);
        let group_job=export(&grouped,tmp.path(),"ffmpeg","ffprobe").unwrap();
        assert_eq!(group_job.duration_ms,2*(a.duration_ms+b.duration_ms));
        let group_plan=fs::read_to_string(Path::new(&group_job.directory).join("inputs.ffconcat")).unwrap();
        assert_eq!(group_plan,format!("ffconcat version 1.0\n{}{}{}{}",escape_concat(&a.path).unwrap(),escape_concat(&b.path).unwrap(),escape_concat(&a.path).unwrap(),escape_concat(&b.path).unwrap()));
        let has_pair=|args:&[String],flag:&str,value:&str|args.windows(2).any(|w|w[0]==flag&&w[1]==value);
        let inherited=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
        assert_eq!(inherited.languages,vec!["eng".to_owned(),"zho".to_owned()]);
        assert!(has_pair(&inherited.args,"-disposition:s:0","default")&&has_pair(&inherited.args,"-disposition:s:1","0"));
        p.tracks.audio_language="eng".into();
        let english_audio=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
        assert!(has_pair(&english_audio.args,"-disposition:s:0","0")&&has_pair(&english_audio.args,"-disposition:s:1","0"));
        p.tracks.video_language="und".into();p.tracks.audio_language="jpn".into();p.tracks.hard_subtitle_language="eng".into();p.tracks.video_title="Synthetic video".into();
        p.tracks.subtitle_languages.insert("eng".into(),"fra".into());
        p.tracks.subtitle_languages.insert("zho".into(),"eng".into());
        let job=export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
        let subtitles=fs::read_to_string(Path::new(&job.directory).join("subtitles-eng.srt")).unwrap();
        assert!(subtitles.contains("00:00:01,200 --> 00:00:01,700"));
        assert_eq!(job.duration_ms,2000);
        assert_eq!(job.languages,vec!["eng".to_owned(),"fra".to_owned()]);
        assert!(has_pair(&job.args,"-c:v","libx265")&&has_pair(&job.args,"-crf","20"));
        assert!(has_pair(&job.args,"-metadata:s:a:0","language=jpn")&&has_pair(&job.args,"-metadata:s:s:0","language=eng")&&has_pair(&job.args,"-metadata:s:s:1","language=fra"));
        assert!(has_pair(&job.args,"-disposition:s:0","default")&&has_pair(&job.args,"-disposition:s:1","0"));
        assert!(has_pair(&job.args,"-metadata:s:v:0","handler_name=Synthetic video · Hardcoded subtitles (eng)"));
        let roundtrip:Project=serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert_eq!(roundtrip.tracks.audio_language,"jpn");
        assert_eq!(roundtrip.tracks.subtitle_languages.get("eng").map(String::as_str),Some("fra"));
        let runner=crate::encoding::Runner::default();
        runner.remember(job.clone(),"ffmpeg","ffprobe").unwrap();
        assert!(runner.start("changed-ffmpeg","ffprobe").is_err());
        runner.start("ffmpeg","ffprobe").unwrap();
        for _ in 0..120 {
            if !["running","cancelling","verifying"].contains(&runner.status().unwrap().state.as_str()) {break;}
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        assert_eq!(runner.status().unwrap().state,"complete","{}",runner.status().unwrap().message);
        let result=Path::new(&job.directory).join("output.mp4");
        assert!(result.is_file());
        let (duration,streams)=probe(&result,"ffprobe").unwrap();
        assert!((1900..=2100).contains(&duration));
        assert!(streams.iter().any(|s|s.codec_name=="hevc"));
        assert_eq!(streams.iter().filter(|s|s.codec_name=="mov_text").count(),2);
        let meta=Command::new("ffprobe").args(["-v","error","-show_entries","stream=codec_type:stream_tags=language,handler_name:stream_disposition=default,forced","-of","json"]).arg(&result).output().unwrap();
        assert!(meta.status.success());
        let meta:serde_json::Value=serde_json::from_slice(&meta.stdout).unwrap();
        let tracks=meta["streams"].as_array().unwrap();
        assert!(tracks.iter().any(|s|s["codec_type"]=="video"&&s["tags"]["handler_name"]=="Synthetic video · Hardcoded subtitles (eng)"));
        assert!(tracks.iter().any(|s|s["codec_type"]=="audio"&&s["tags"]["language"]=="jpn"));
        let subs:Vec<_>=tracks.iter().filter(|s|s["codec_type"]=="subtitle").collect();
        assert_eq!(subs.len(),2);assert_eq!(subs[0]["tags"]["language"],"eng");assert_eq!(subs[1]["tags"]["language"],"fra");
        assert_eq!(subs[0]["disposition"]["default"],1);assert_eq!(subs[1]["disposition"]["default"],0);
        assert!(subs.iter().all(|s|s["disposition"]["forced"]==0));
    }

}
