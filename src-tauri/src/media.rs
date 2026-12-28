use crate::project::{Clip, Crop, Project, video_file};
use std::{collections::hash_map::DefaultHasher, fs, hash::{Hash, Hasher}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Arc, Mutex}};

pub struct MediaState {
    pub data: PathBuf,
    pub portable: bool,
    pub thumbnails: Arc<Mutex<()>>,
    pub samples: Arc<Mutex<()>>,
    pub previews: tempfile::TempDir,
}
pub fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok())?;
    let dir = exe.parent()?;
    dir.join("portable").is_file().then(|| dir.join("Shipwright-data"))
}
pub fn init(data: PathBuf, portable: bool) -> std::io::Result<MediaState> {
    fs::create_dir_all(data.join("projects"))?;
    fs::create_dir_all(data.join("cache/thumbs"))?;
    let previews = tempfile::Builder::new().prefix("preview-").tempdir_in(data.join("cache"))?;
    Ok(MediaState { data, portable, thumbnails: Arc::new(Mutex::new(())), samples: Arc::new(Mutex::new(())), previews })
}
pub fn command(tool: &str) -> Command {
    let mut cmd = Command::new(if tool.trim().is_empty() { "ffmpeg" } else { tool });
    #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
    cmd
}
fn validate_source(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || !video_file(path) || !path.is_file() { return Err("Invalid or missing media file".into()); }
    Ok(())
}
fn cache_key(path: &Path) -> Result<String,String> {
    let meta=fs::metadata(path).map_err(|e|e.to_string())?;
    let mut hash=DefaultHasher::new();
    path.hash(&mut hash); meta.len().hash(&mut hash); meta.modified().map_err(|e|e.to_string())?.hash(&mut hash);
    // ponytail: stable within a build; a compiler's hash change only regenerates thumbnails.
    Ok(format!("{:016x}",hash.finish()))
}
pub fn thumbnail(source: &Path, duration_ms: u64, dir: &Path, ffmpeg: &str) -> Result<PathBuf,String> {
    validate_source(source)?;
    let path=dir.join(format!("{}-240.jpg",cache_key(source)?));
    if path.is_file() {return Ok(path);}
    let temp=tempfile::Builder::new().suffix(".jpg").tempfile_in(dir).map_err(|e|e.to_string())?;
    let seek=format!("{:.3}",duration_ms as f64/2000.0);
    let out=command(ffmpeg).args(["-v","error","-nostdin","-ss",&seek,"-i"]).arg(source)
        .args(["-an","-sn","-frames:v","1","-vf","scale=240:-2","-q:v","5","-y"]).arg(temp.path()).output().map_err(|e|e.to_string())?;
    if !out.status.success() || fs::metadata(temp.path()).map_err(|e|e.to_string())?.len()==0 {return Err("FFmpeg could not generate thumbnail".into());}
    match temp.persist_noclobber(&path) {
        Ok(_) => Ok(path),
        Err(_) if path.is_file() => Ok(path),
        Err(e) => Err(e.to_string()),
    }
}
pub fn proxy(source: &Path, duration_ms: u64, dir: &Path, ffmpeg: &str) -> Result<PathBuf,String> {
    validate_source(source)?;
    if duration_ms>20*60*1000 { return Err("Preview fallback is limited to clips of 20 minutes. Use original playback for longer files.".into()); }
    let target=dir.join(format!("{}.mp4",cache_key(source)?));
    if target.is_file() {return Ok(target);}
    let temp=tempfile::Builder::new().suffix(".mp4").tempfile_in(dir).map_err(|e|e.to_string())?;
    let out=command(ffmpeg).args(["-v","error","-nostdin","-i"]).arg(source)
        .args(["-map","0:v:0","-map","0:a:0?","-vf","scale=-2:720:force_original_aspect_ratio=decrease,fps=30","-c:v","libx264","-preset","ultrafast","-crf","25","-pix_fmt","yuv420p","-c:a","aac","-b:a","96k","-movflags","+faststart","-y"]).arg(temp.path()).output().map_err(|e|e.to_string())?;
    if !out.status.success() {return Err("FFmpeg could not create a local preview proxy".into());}
    match temp.persist_noclobber(&target) {
        Ok(_) => Ok(target),
        Err(_) if target.is_file() => Ok(target),
        Err(e) => Err(e.to_string()),
    }
}
fn parse_crop(log: &str) -> Option<Crop> {
    let value=log.lines().rev().find_map(|l|l.rsplit_once("crop=").map(|(_,s)|s.split_whitespace().next().unwrap_or("")))?;
    let fields:Vec<u32>=value.split(':').map(str::parse).collect::<Result<_,_>>().ok()?;
    if fields.len()==4 && fields[0]>0 && fields[1]>0 {Some(Crop{width:fields[0],height:fields[1],x:fields[2],y:fields[3]})}else{None}
}
fn detect_sample(clip:&Clip, ms:u64, ffmpeg:&str)->Result<Option<Crop>,String>{
    validate_source(Path::new(&clip.path))?;
    let seek=format!("{:.3}",ms as f64/1000.0);
    let out=command(ffmpeg).args(["-hide_banner","-nostdin","-ss",&seek,"-i",&clip.path,"-an","-sn","-vf","cropdetect=limit=24:round=2:reset_count=0","-frames:v","12","-f","null","-"])
        .stdout(Stdio::null()).output().map_err(|e|e.to_string())?;
    if !out.status.success(){return Err("FFmpeg could not check black borders".into())}
    Ok(parse_crop(&String::from_utf8_lossy(&out.stderr)))
}
#[derive(serde::Serialize)]
#[serde(rename_all="camelCase")]
pub struct CropResult { pub crop:Option<Crop>, pub samples:usize, pub message:String }
pub fn detect(project:&Project, ffmpeg:&str)->Result<CropResult,String>{
    project.validate()?;
    if project.clips.is_empty(){return Err("Import clips first".into())}
    let mut consensus:Option<Crop>=None;
    let mut count=0usize;
    for clip in &project.clips {
        let video=clip.streams.iter().find(|s|s.codec_type=="video").ok_or("Missing video stream")?;
        for ms in [clip.duration_ms/4,clip.duration_ms/2] {
            let Some(crop)=detect_sample(clip,ms,ffmpeg)? else {return Ok(CropResult{crop:None,samples:count,message:"A sample had no reliable border result. Review manually.".into()})};
            count+=1;
            if crop.x.checked_add(crop.width).is_none_or(|n|n>video.width.unwrap_or(0)) || crop.y.checked_add(crop.height).is_none_or(|n|n>video.height.unwrap_or(0)) || consensus.as_ref().is_some_and(|c|c!=&crop) {
                return Ok(CropResult{crop:None,samples:count,message:"Samples disagree about the crop. Keep the full picture or choose a crop manually.".into()});
            }
            consensus=Some(crop);
        }
    }
    let crop=consensus.filter(|c|c.x>0||c.y>0||project.clips.iter().any(|clip|clip.streams.iter().any(|s|s.codec_type=="video"&&(s.width!=Some(c.width)||s.height!=Some(c.height)))));
    let message=if crop.is_some(){"Consistent black padding detected. Review the proposed crop before applying."}else{"No consistent black padding to remove."};
    Ok(CropResult{crop,samples:count,message:message.into()})
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn parse_border(){assert_eq!(parse_crop("noise\n[Parsed_cropdetect] crop=64:48:0:8\n"),Some(Crop{width:64,height:48,x:0,y:8}));assert!(parse_crop("none").is_none());}
    #[test]
    fn thumbnail_cache_and_crop_synthetic() {
        if Command::new("ffmpeg").arg("-version").output().is_err()||Command::new("ffprobe").arg("-version").output().is_err(){return;}
        let tmp=tempfile::tempdir().unwrap();
        let source=tmp.path().join("test.mp4");
        let generated=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","color=c=red:s=64x48:r=60:d=2","-vf","pad=64:64:0:8:black","-c:v","libx264","-pix_fmt","yuv420p"]).arg(&source).output().unwrap();
        assert!(generated.status.success());
        let cache=tmp.path().join("cache");fs::create_dir(&cache).unwrap();
        let thumb=thumbnail(&source,2000,&cache,"ffmpeg").unwrap();
        assert!(fs::metadata(&thumb).unwrap().len()>0);
        assert_eq!(thumbnail(&source,2000,&cache,"not-an-ffmpeg-binary").unwrap(),thumb);
        let clips=crate::project::import_dir(tmp.path(),"ffprobe").unwrap().clips;
        let mut p=Project{version:1,name:"Synthetic".into(),clips,crf:20,preset:"fast".into(),output_fps:Default::default(),denoise:Default::default(),crop:None,preview_muted:true,tracks:Default::default(),encoder:Default::default()};
        let crop=detect(&p,"ffmpeg").unwrap().crop.unwrap();
        assert_eq!(crop,Crop{width:64,height:48,x:0,y:8});
        p.tracks.audio_language="jpn".into();p.tracks.hard_subtitle_language="eng".into();
        p.tracks.subtitle_languages.insert("eng".into(),"fra".into());
        let job=crate::project::export(&p,tmp.path(),"ffmpeg","ffprobe").unwrap();
        assert!(job.languages.is_empty());
        assert!(!job.args.iter().any(|a|a=="-metadata:s:a:0"||a.starts_with("-metadata:s:s:")));
        assert!(job.args.iter().any(|a|a=="handler_name=Hardcoded subtitles (eng)"));
    }

}
