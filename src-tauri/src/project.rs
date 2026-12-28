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
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Subtitle { pub path: String, pub language: String }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Clip {
    pub path: String, pub label: String, pub duration_ms: u64, pub repeats: u32,
    pub chapter: bool, pub streams: Vec<Stream>, pub subtitles: Vec<Subtitle>,
    #[serde(default)] pub warnings: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Crop { pub width: u32, pub height: u32, pub x: u32, pub y: u32 }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Project {
    pub version: u32, pub name: String, pub clips: Vec<Clip>,
    pub crf: u8, pub preset: String, pub crop: Option<Crop>,
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct ExportJob { pub directory: String, pub args: Vec<String>, pub duration_ms: u64, pub languages: Vec<String> }

impl Project {
    pub fn validate(&self) -> Result<()> {
        if self.version != 1 || self.crf > 51 || !["medium","slow","slower","fast"].contains(&self.preset.as_str()) { return Err("Unsupported project version or encoding configuration".into()); }
        for c in &self.clips {
            if !Path::new(&c.path).is_absolute() || !video_file(Path::new(&c.path)) || c.duration_ms == 0 || !(1..=100).contains(&c.repeats) { return Err(format!("Invalid duration or repeat count: {}", c.label)); }
            if c.subtitles.iter().any(|s| !Path::new(&s.path).is_absolute() || !Path::new(&s.path).extension().is_some_and(|e| e.eq_ignore_ascii_case("srt")) || !s.language.bytes().all(|b| b.is_ascii_lowercase()) || s.language.len()!=3) { return Err("Subtitle language must be a three-letter code".into()); }
        }
        Ok(())
    }
}

fn video_file(p: &Path) -> bool {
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
        if choices.len() == 1 { result.push(Subtitle { path: choices[0].to_string_lossy().into_owned(), language }); }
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
}
fn probe(path: &Path, ffprobe: &str) -> Result<(u64,Vec<Stream>)> {
    let mut cmd = Command::new(if ffprobe.trim().is_empty() { "ffprobe" } else { ffprobe });
    #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
    let output = cmd.args(["-v","error","-show_entries","format=duration:stream=codec_type,codec_name,width,height,pix_fmt,time_base,r_frame_rate,sample_rate,channels","-of","json"]).arg(path).output().map_err(|e| format!("Cannot start ffprobe: {e}"))?;
    if !output.status.success() { return Err(format!("ffprobe could not inspect {}", path.display())); }
    let p: Probe = serde_json::from_slice(&output.stdout).map_err(err)?;
    let secs = p.format.duration.and_then(|s| s.parse::<f64>().ok()).filter(|s| s.is_finite() && *s>0.0 && *s<1e9).ok_or("Unknown clip duration")?;
    let streams:Vec<_> = p.streams.into_iter().map(|s| Stream { codec_type:s.codec_type.unwrap_or_default(),codec_name:s.codec_name.unwrap_or_default(),width:s.width,height:s.height,pix_fmt:s.pix_fmt,time_base:s.time_base,r_frame_rate:s.r_frame_rate,sample_rate:s.sample_rate,channels:s.channels }).collect();
    if !streams.iter().any(|s| s.codec_type=="video") { return Err("File has no video stream".into()); }
    Ok(((secs*1000.0).round() as u64,streams))
}
pub fn import_dir(dir: &Path, ffprobe: &str) -> Result<Vec<Clip>> {
    if !dir.is_dir() || !dir.is_absolute() { return Err("Select an absolute media folder".into()); }
    let mut files: Vec<_> = fs::read_dir(dir).map_err(err)?.collect::<std::io::Result<Vec<_>>>().map_err(err)?.into_iter().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort_by_key(|p| file_name(p).to_ascii_lowercase());
    let subs: Vec<_> = files.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("srt"))).cloned().collect();
    let mut clips = Vec::new();
    for p in files.into_iter().filter(|p| video_file(p)) {
        let (duration_ms, streams) = probe(&p, ffprobe)?;
        let (subtitles,warnings) = unique_subtitles(&p,&subs);
        let label = file_name(&p);
        clips.push(Clip {path:p.to_string_lossy().into_owned(),label,duration_ms,repeats:1,chapter:true,streams,subtitles,warnings});
    }
    if clips.is_empty() { return Err("No video clips in the selected folder. Choose the upscaled media folder itself.".into()); }
    Ok(clips)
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
    for block in normalized.split("\n\n").filter(|s| !s.trim().is_empty()) {
        let mut lines=block.lines();
        let first=lines.next().ok_or("Empty subtitle block")?;
        let timing=if first.contains("-->"){first}else{lines.next().ok_or("Missing subtitle timing")?};
        let (a,b)=timing.split_once("-->").ok_or("Missing subtitle timing")?;
        let a=parse_timestamp(a)?; let b=parse_timestamp(b.split_whitespace().next().ok_or("Missing subtitle end")?)?;
        if a>=b || a>=duration || b>duration { return Err("Subtitle timing lies outside the clip; review before export.".into()) }
        cues.push((a,b,lines.collect::<Vec<_>>().join("\n")));
    }
    Ok(cues)
}
fn read_srt(path: &str) -> Result<String> {
    let bytes=fs::read(path).map_err(err)?;
    if bytes.starts_with(&[0xff,0xfe]) || bytes.starts_with(&[0xfe,0xff]) {
        if (bytes.len()-2)%2!=0 { return Err("Invalid UTF-16 subtitle".into()); }
        let le=bytes[0]==0xff;
        let units:Vec<_>=bytes[2..].chunks_exact(2).map(|x|if le{u16::from_le_bytes([x[0],x[1]])}else{u16::from_be_bytes([x[0],x[1]])}).collect();
        String::from_utf16(&units).map_err(err)
    } else { String::from_utf8(bytes).map_err(|_|"Subtitle is not UTF-8 or BOM-marked UTF-16".into()) }
}
fn validate_streams(p: &Project) -> Result<()> {
    let first=p.clips.first().ok_or("Timeline is empty")?;
    let s=&first.streams;
    if s.iter().filter(|x|x.codec_type=="video").count()!=1 || s.iter().filter(|x|x.codec_type=="audio").count()>1 || s.iter().any(|x|!["video","audio"].contains(&x.codec_type.as_str())) {return Err("First export supports one video and optional audio stream; extra native streams must be handled explicitly.".into())}
    if p.clips.iter().any(|c| c.streams!=*s) {return Err("Clips have different stream layouts or timing. Normalize incompatible inputs before concat; no data was changed.".into())}
    if let Some(crop)=&p.crop {
        let v=s.iter().find(|x|x.codec_type=="video").ok_or("No video stream")?;
        if crop.width==0 || crop.height==0 || [crop.width,crop.height,crop.x,crop.y].iter().any(|n|n%2!=0) || crop.x.checked_add(crop.width).is_none_or(|n|n>v.width.unwrap_or(0)) || crop.y.checked_add(crop.height).is_none_or(|n|n>v.height.unwrap_or(0)) {return Err("Crop must use even values inside the source frame.".into())}
    }
    Ok(())
}
pub fn export(p:&Project, directory:&Path, ffprobe:&str)->Result<ExportJob>{
    p.validate()?; validate_streams(p)?;
    if !directory.is_absolute() || !directory.is_dir() { return Err("Select an existing output directory".into()); }
    let mut concat="ffconcat version 1.0\n".to_owned();
    let mut metadata=";FFMETADATA1\n".to_owned();
    let mut all_cues: BTreeMap<String,Vec<(u64,u64,String)>>=BTreeMap::new();
    let mut cursor=0u64;
    for clip in &p.clips {
        if !Path::new(&clip.path).is_file() {return Err(format!("Missing clip: {}",clip.label))}
        let (actual_ms, actual_streams) = probe(Path::new(&clip.path), ffprobe)?;
        if actual_ms != clip.duration_ms || actual_streams != clip.streams { return Err(format!("Clip metadata changed: {}; import it again before exporting.", clip.label)); }
        let mut languages=BTreeSet::new();
        let mut subtitles=Vec::new();
        for s in &clip.subtitles {
            if !languages.insert(&s.language) {return Err(format!("Multiple {} subtitles for {}",s.language,clip.label))}
            subtitles.push((s.language.clone(),parse_srt(&read_srt(&s.path)?,clip.duration_ms)?));
        }
        let start=cursor;
        for _ in 0..clip.repeats {
            concat.push_str(&escape_concat(&clip.path)?);
            for (lang,cues) in &subtitles {
                for (a,b,text) in cues {all_cues.entry(lang.clone()).or_default().push((cursor+a,cursor+b,text.clone()));}
            }
            cursor=cursor.checked_add(clip.duration_ms).ok_or("Timeline duration overflow")?;
        }
        if clip.chapter { metadata.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={start}\nEND={cursor}\ntitle={}\n",metadata_value(&clip.label))); }
    }
    // Create a fresh job folder. Existing output files and source footage are never overwritten.
    let folder=tempfile::Builder::new().prefix("shipwright-job-").tempdir_in(directory).map_err(err)?;
    let dir=folder.path();
    fs::write(dir.join("inputs.ffconcat"),concat).map_err(err)?;
    fs::write(dir.join("chapters.ffmetadata"),metadata).map_err(err)?;
    let mut args=vec!["-n".into(),"-f".into(),"concat".into(),"-safe".into(),"0".into(),"-i".into(),"inputs.ffconcat".into(),"-f".into(),"ffmetadata".into(),"-i".into(),"chapters.ffmetadata".into()];
    let languages:Vec<_>=all_cues.keys().cloned().collect();
    for (lang,cues) in all_cues {
        let mut srt=String::new();
        for (i,(a,b,txt)) in cues.into_iter().enumerate(){srt.push_str(&format!("{}\n{} --> {}\n{}\n\n",i+1,stamp(a),stamp(b),txt))}
        let filename=format!("subtitles-{lang}.srt");
        fs::write(dir.join(&filename),srt).map_err(err)?;
        args.extend(["-i".into(),filename]);
    }
    args.extend(["-map".into(),"0:v:0".into(),"-map".into(),"0:a:0?".into(),"-map_metadata".into(),"1".into(),"-map_chapters".into(),"1".into()]);
    for (i,lang) in languages.iter().enumerate() {args.extend(["-map".into(),format!("{}:s:0",i+2),format!("-metadata:s:s:{i}"),format!("language={lang}")]);}
    let filter=if let Some(c)=&p.crop {format!("crop={}:{}:{}:{},fps=60",c.width,c.height,c.x,c.y)} else {"fps=60".into()};
    args.extend(["-vf".into(),filter,"-c:v".into(),"libx265".into(),"-pix_fmt".into(),"yuv420p10le".into(),"-preset".into(),p.preset.clone(),"-crf".into(),p.crf.to_string(),"-tag:v".into(),"hvc1".into(),"-c:a".into(),"aac".into(),"-b:a".into(),"192k".into(),"-c:s".into(),"mov_text".into(),"-movflags".into(),"+faststart".into(),"output.mp4".into()]);
    fs::write(dir.join("ffmpeg-args.json"),serde_json::to_vec_pretty(&args).map_err(err)?).map_err(err)?;
    fs::write(dir.join("run.ps1"),"param([string]$FFmpeg='ffmpeg')\nPush-Location -LiteralPath $PSScriptRoot\ntry { $encodeArgs = Get-Content -Raw -LiteralPath 'ffmpeg-args.json' | ConvertFrom-Json; & $FFmpeg @encodeArgs; if ($LASTEXITCODE -ne 0) { throw ('FFmpeg failed: '+$LASTEXITCODE) } } finally { Pop-Location }\n").map_err(err)?;
    let dir=folder.keep();
    Ok(ExportJob{directory:dir.to_string_lossy().into_owned(),args,duration_ms:cursor,languages})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn subtitle_names(){ assert_eq!(subtitle_key(Path::new("A03sub1.mp4.eng.srt")),("a03sub1".into(),"eng".into())); assert_eq!(subtitle_key(Path::new("A03sub1_4K_60FPS_SDR.chn.srt")),("a03sub1".into(),"zho".into())); }
    #[test] fn timing(){let cues=parse_srt("1\r\n00:00:00,500 --> 00:00:01,250\r\nTest\r\n",2000).unwrap(); assert_eq!(cues,vec![(500,1250,"Test".into())]); assert_eq!(stamp(2500),"00:00:02,500"); assert!(parse_srt("1\n00:00:00,500 --> 00:00:02,250\nTest",2000).is_err());}
    #[test]
    fn synthetic_export_round_trip() {
        if Command::new("ffmpeg").arg("-version").output().is_err() || Command::new("ffprobe").arg("-version").output().is_err() { return; }
        let tmp=tempfile::tempdir().unwrap();
        let src=tmp.path().join("clip.mp4");
        let generated=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","color=c=blue:s=64x64:r=60:d=1","-c:v","libx264","-pix_fmt","yuv420p"]).arg(&src).output().unwrap();
        assert!(generated.status.success(),"{}",String::from_utf8_lossy(&generated.stderr));
        fs::write(tmp.path().join("clip.eng.srt"),"1\n00:00:00,200 --> 00:00:00,700\nSynthetic caption\n").unwrap();
        let mut clips=import_dir(tmp.path(),"ffprobe").unwrap();
        assert_eq!(clips.len(),1); clips[0].repeats=2;
        let p=Project{version:1,name:"Synthetic".into(),clips,crf:20,preset:"fast".into(),crop:None};
        let job=export(&p,tmp.path(),"ffprobe").unwrap();
        let subtitles=fs::read_to_string(Path::new(&job.directory).join("subtitles-eng.srt")).unwrap();
        assert!(subtitles.contains("00:00:01,200 --> 00:00:01,700"));
        assert_eq!(job.duration_ms,2000);
        let out=Command::new("ffmpeg").current_dir(&job.directory).args(&job.args).output().unwrap();
        assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
        let result=Path::new(&job.directory).join("output.mp4");
        assert!(result.is_file());
        let (duration,streams)=probe(&result,"ffprobe").unwrap();
        assert!((1900..=2100).contains(&duration));
        assert!(streams.iter().any(|s|s.codec_name=="hevc"));
        assert!(streams.iter().any(|s|s.codec_name=="mov_text"));
    }

}
