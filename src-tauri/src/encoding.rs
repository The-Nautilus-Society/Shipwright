use crate::{media, project::ExportJob};
use serde::Serialize;
use std::{fs::OpenOptions,io::{BufRead,BufReader},path::Path,process::{Child,Stdio},sync::{Arc,Mutex}};

#[derive(Clone,Serialize,Default)]
#[serde(rename_all="camelCase")]
pub struct JobStatus {
    pub state:String, pub encoded_ms:u64, pub total_ms:u64,
    pub directory:String, pub message:String,
}
#[derive(Default)]
pub struct Runner {
    last:Mutex<Option<(ExportJob,String,String)>>,
    status:Arc<Mutex<JobStatus>>,
    child:Arc<Mutex<Option<Child>>>,
}
impl Runner {
    pub fn remember(&self,job:ExportJob,ffmpeg:&str,ffprobe:&str)->Result<(),String>{
        *self.last.lock().map_err(|e|e.to_string())?=Some((job,ffmpeg.to_owned(),ffprobe.to_owned()));Ok(())
    }
    pub fn status(&self)->Result<JobStatus,String>{
        Ok(self.status.lock().map_err(|e|e.to_string())?.clone())
    }
    pub fn start(&self,ffmpeg:&str,ffprobe:&str)->Result<(),String>{
        let mut status=self.status.lock().map_err(|e|e.to_string())?;
        if ["running","cancelling","verifying"].contains(&status.state.as_str()){return Err("An encode is already running".into())}
        let (job,prepared_ffmpeg,prepared_ffprobe)=self.last.lock().map_err(|e|e.to_string())?.clone().ok_or("Export a job first")?;
        if ffmpeg!=prepared_ffmpeg || ffprobe!=prepared_ffprobe {return Err("Media tool paths changed. Recheck encoders and prepare a new job.".into())}
        let dir=Path::new(&job.directory);
        if dir.join("output.mp4").exists(){return Err("Output already exists. Export a new job rather than replacing it.".into())}
        let log=OpenOptions::new().create_new(true).write(true).open(dir.join("ffmpeg.log")).map_err(|e|format!("Cannot create fresh job log: {e}. Export a new job."))?;
        let mut child=media::command(ffmpeg).current_dir(dir).args(["-nostdin","-progress","pipe:1","-nostats"]).args(&job.args).stdout(Stdio::piped()).stderr(Stdio::from(log)).spawn().map_err(|e|format!("Cannot start FFmpeg: {e}"))?;
        let stdout=child.stdout.take().ok_or("No FFmpeg progress stream")?;
        *self.child.lock().map_err(|e|e.to_string())?=Some(child);
        *status=JobStatus{state:"running".into(),encoded_ms:0,total_ms:job.duration_ms,directory:job.directory,message:"Encoding; original files are untouched.".into()};
        let shared=self.status.clone();let process=self.child.clone();
        let ffprobe=ffprobe.to_owned(); let expected_subtitles=job.languages.len(); let expected_frames=job.expected_frames; let output=Path::new(&status.directory).join("output.mp4");
        std::thread::spawn(move||{
            for line in BufReader::new(stdout).lines().map_while(Result::ok){
                if let Some(us)=line.strip_prefix("out_time_us=").and_then(|s|s.parse::<u64>().ok()){
                    if let Ok(mut s)=shared.lock(){s.encoded_ms=(us/1000).min(s.total_ms);}
                }
            }
            let result=process.lock().ok().and_then(|mut p|p.take()).and_then(|mut c|c.wait().ok());
            let ok=result.is_some_and(|r|r.success());
            let verify=if let Ok(mut s)=shared.lock(){
                if s.state=="cancelling"{s.state="cancelled".into();s.message="Cancelled. Partial output was kept for review; export a new job before retrying.".into();false}
                else if ok{s.state="verifying".into();s.message="Checking output stream metadata…".into();true}
                else{s.state="failed".into();s.message="FFmpeg failed. Read ffmpeg.log in the job folder; originals were not changed.".into();false}
            }else{false};
            if verify {
                let measured=crate::project::probe(&output,&ffprobe);
                let main10=crate::encoders::verify_main10_frames(&output,&ffprobe,expected_frames).is_ok();
                if let Ok(mut s)=shared.lock(){
                    let valid=main10 && measured.ok().is_some_and(|(duration,streams)|duration.abs_diff(s.total_ms)<=if expected_frames.is_some() {100}else{1000.max(s.total_ms/200)}
                        && streams.iter().any(|v|v.codec_type=="video"&&v.codec_name=="hevc"&&v.pix_fmt.as_deref()==Some("yuv420p10le")&&v.r_frame_rate.as_deref()==Some("60/1"))
                        && streams.iter().filter(|v|v.codec_type=="subtitle").count()==expected_subtitles);
                    if valid {s.encoded_ms=s.total_ms;s.state="complete".into();s.message="Output duration, HEVC Main10, 60 fps and subtitle track count verified. Check playback before archiving.".into();}
                    else{s.state="failed".into();s.message="FFmpeg finished but output metadata did not match the requested timeline. Output kept for review; originals untouched.".into();}
                }
            }
        });
        Ok(())
    }
    pub fn cancel(&self)->Result<(),String>{
        let mut status=self.status.lock().map_err(|e|e.to_string())?;
        if status.state!="running"{return Ok(())}
        let mut child=self.child.lock().map_err(|e|e.to_string())?;
        if let Some(p)=child.as_mut(){p.kill().map_err(|e|e.to_string())?;status.state="cancelling".into();}
        Ok(())
    }
}
