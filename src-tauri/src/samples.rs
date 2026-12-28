use crate::{encoding::Runner, encoders::EncoderCache, media, project::{self, Project}};
use std::{collections::BTreeSet, fs, path::Path};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct SampleJob {
    pub directory: String,
    pub start_ms:u64,
    pub duration_ms:u64,
    pub full_duration_ms:u64,
    pub source_bytes:u64,
    pub cover_bytes:u64,
}
fn timeline_duration(project:&Project)->Result<u64,String>{
    project.clips.iter().try_fold(0u64, |sum,c|sum.checked_add(c.effective_duration().checked_mul(u64::from(c.repeats)).ok_or("Timeline duration overflow")?).ok_or("Timeline duration overflow".into()))
}
fn source_size(project:&Project)->Result<u64,String>{
    let mut seen=BTreeSet::new();
    let mut bytes=0u64;
    for path in project.clips.iter().map(|c|&c.path){
        let source=fs::canonicalize(path).map_err(|e|format!("Source file unavailable: {path}: {e}"))?;
        if seen.insert(source.clone()){
            let meta=fs::metadata(&source).map_err(|e|e.to_string())?;
            if !meta.is_file(){return Err("Sample source must be a file".into())}
            bytes=bytes.checked_add(meta.len()).ok_or("Source sizes overflow")?;
        }
    }
    Ok(bytes)
}
// Slice a copy by the virtual timeline, not the raw source duration. Keep all
// original metadata, and use the same export graph and encoder as final output.
fn slice(project:&Project,start_ms:u64,length_ms:u64,selected_clip:Option<usize>)->Result<(Project,u64),String>{
    project.validate()?;
    if ![5000,10000,30000,60000].contains(&length_ms){return Err("Choose a 5, 10, 30 or 60-second sample.".into())}
    let full=timeline_duration(project)?;
    let (start,end_limit)=if let Some(i)=selected_clip{
        let c=project.clips.get(i).ok_or("Select a clip first")?;
        let start=project.clips[..i].iter().map(|c|c.effective_duration()*u64::from(c.repeats)).sum::<u64>();
        (start,start+c.effective_duration())
    }else{(start_ms,full)};
    let end=start.saturating_add(length_ms).min(end_limit);
    if end<=start{return Err("Move the timeline playhead before its end.".into())}
    let mut sample=project.clone();sample.clips.clear();
    let mut cursor=0u64;
    for clip in &project.clips{
        for _ in 0..clip.repeats{
            let next=cursor+clip.effective_duration();
            let (a,b)=(cursor.max(start),next.min(end));
            if a<b {
                let mut c=clip.clone();
                c.repeats=1;c.trim_start_ms=clip.trim_start_ms+(a-cursor);c.trim_end_ms=Some(clip.trim_start_ms+(b-cursor));c.group_repeat_copy=None;
                sample.clips.push(c);
            }
            cursor=next;
            if cursor>=end{break}
        }
        if cursor>=end{break}
    }
    sample.validate().map_err(|e|format!("The sample crosses a cut too close to a frame boundary. Try moving its start slightly. {e}"))?;
    Ok((sample,start))
}
pub fn start(runner:&Runner,cache:&EncoderCache,project:&Project,dir:&Path,ffmpeg:&str,ffprobe:&str,start_ms:u64,length_ms:u64,selected_clip:Option<usize>)->Result<SampleJob,String>{
    let (sample,start_ms)=slice(project,start_ms,length_ms,selected_clip)?;
    let full_duration_ms=timeline_duration(project)?;
    let source_bytes=source_size(project)?;
    cache.require(sample.encoder.selected,ffmpeg,ffprobe,sample.resolved_output_fps()?)?;
    // Keep temporary encodes bounded to one comparison session's eight samples.
    let count=fs::read_dir(dir).map_err(|e|e.to_string())?.filter_map(Result::ok).filter(|entry|entry.file_name().to_string_lossy().starts_with("sample-")).count();
    if count>=8{return Err("Eight samples are already cached. Clear the comparison before adding more.".into())}
    let folder=tempfile::Builder::new().prefix("sample-").tempdir_in(dir).map_err(|e|e.to_string())?;
    let end=start_ms.checked_add(timeline_duration(&sample)?).ok_or("Sample timeline overflow")?;
    let cues=project::slice_subtitles(project::timeline_subtitles(project,None)?,start_ms,end);
    let job=project::export_with_subtitles(&sample,folder.path(),ffmpeg,ffprobe,Some(cues))?;
    let cover_bytes=if let Some(cover)=&job.expected_cover{fs::metadata(Path::new(&job.directory).join(if cover.codec_name=="png"{"cover.png"}else{"cover.jpg"})).map_err(|e|e.to_string())?.len()}else{0};
    let result=SampleJob{directory:job.directory.clone(),start_ms,duration_ms:job.duration_ms,full_duration_ms,source_bytes,cover_bytes};
    runner.start_job(job,ffmpeg,ffprobe)?;
    folder.keep();
    Ok(result)
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct SampleMedia{pub video:String,pub frame:Option<String>,pub duration_ms:u64}
pub fn result(runner:&Runner,dir:&Path,ffmpeg:&str,ffprobe:&str,directory:&Path)->Result<SampleMedia,String>{
    let status=runner.status()?;
    if status.state!="complete"||Path::new(&status.directory)!=directory||!directory.parent().is_some_and(|parent|parent.parent()==Some(dir)&&parent.file_name().is_some_and(|n|n.to_string_lossy().starts_with("sample-"))){
        return Err("Sample must finish successfully before comparison.".into())
    }
    let video=directory.join("output.mp4");
    let (duration_ms,_)=project::probe(&video,ffprobe)?;
    let frame=directory.join("comparison.png");
    let seek=format!("{:.3}",status.total_ms as f64/2000.0);
    let generated=media::command(ffmpeg).args(["-v","error","-nostdin","-ss",&seek,"-i"]).arg(&video)
        .args(["-map","0:v:0","-an","-sn","-frames:v","1","-y"]).arg(&frame).output();
    Ok(SampleMedia{video:video.to_string_lossy().into_owned(),frame:generated.ok().filter(|o|o.status.success()).filter(|_|frame.is_file()).map(|_|frame.to_string_lossy().into_owned()),duration_ms})
}
pub fn clear(runner:&Runner,dir:&Path)->Result<(),String>{
    if ["running","cancelling","verifying"].contains(&runner.status()?.state.as_str()){return Err("Wait for the sample to finish first.".into())}
    for entry in fs::read_dir(dir).map_err(|e|e.to_string())?{
        let entry=entry.map_err(|e|e.to_string())?;
        if entry.file_type().map_err(|e|e.to_string())?.is_dir()&&entry.file_name().to_string_lossy().starts_with("sample-"){
            fs::remove_dir_all(entry.path()).map_err(|e|e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn exact_repeat_slice_and_sample_encoding(){
        if media::command("ffmpeg").arg("-version").output().is_err()||media::command("ffprobe").arg("-version").output().is_err(){return}
        let root=tempfile::tempdir().unwrap();let src=root.path().join("fixture.mp4");
        let made=media::command("ffmpeg").args(["-v","error","-f","lavfi","-i","testsrc2=size=96x64:rate=60:duration=4","-c:v","libx264","-pix_fmt","yuv420p"]).arg(&src).output().unwrap();
        assert!(made.status.success(),"{}",String::from_utf8_lossy(&made.stderr));
        let clips=project::import_files(vec![src.clone()],"ffprobe").unwrap().clips;
        let mut p:Project=serde_json::from_value(serde_json::json!({"version":1,"name":"fixture","clips":clips,"crf":25,"preset":"fast","crop":null})).unwrap();
        p.denoise=project::Denoise::Light;
        p.clips[0].trim_start_ms=1000;p.clips[0].trim_end_ms=Some(3000);p.clips[0].repeats=4;
        let (s,sample_start)=slice(&p,500,5000,None).unwrap();assert_eq!(sample_start,500);assert_eq!(timeline_duration(&s).unwrap(),5000);assert_eq!(s.denoise,project::Denoise::Light);
        assert_eq!(s.clips.iter().map(|c|(c.trim_start_ms,c.trim_end())).collect::<Vec<_>>(),vec![(1500,3000),(1000,3000),(1000,2500)]);
        let (s,_)=slice(&p,500,5000,Some(0)).unwrap();assert_eq!(timeline_duration(&s).unwrap(),2000);assert_eq!(s.clips[0].repeats,1);
        assert_eq!(source_size(&p).unwrap(),fs::metadata(&src).unwrap().len());
        assert!(slice(&p,8000,5000,None).is_err());
        let previews=root.path().join("previews");fs::create_dir(&previews).unwrap();
        let runner=Runner::default();let cache=EncoderCache::default();
        let job=start(&runner,&cache,&p,&previews,"ffmpeg","ffprobe",500,5000,None).unwrap();
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(60);
        loop {
            let status=runner.status().unwrap();
            if status.state=="complete"{assert_eq!(status.output_bytes,Some(fs::metadata(Path::new(&job.directory).join("output.mp4")).unwrap().len()));break}
            assert!(["running","verifying"].contains(&status.state.as_str()),"{}",status.message);
            assert!(std::time::Instant::now()<deadline,"Sample timed out");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let out=result(&runner,&previews,"ffmpeg","ffprobe",Path::new(&job.directory)).unwrap();
        assert!(out.duration_ms.abs_diff(5000)<=100);
        assert!(Path::new(&out.frame.unwrap()).is_file());
        clear(&runner,&previews).unwrap();assert!(!Path::new(&out.video).exists());
        assert!(src.is_file());assert_eq!(p.clips[0].repeats,4);
    }
}
