use crate::{media, project::ExportJob};
use serde::Serialize;
use std::{fs::{self,OpenOptions},io::{BufRead,BufReader},path::Path,process::{Child,Stdio},sync::{Arc,Mutex},time::Instant};

#[derive(Clone,Serialize,Default)]
#[serde(rename_all="camelCase")]
pub struct JobStatus {
    pub state:String, pub encoded_ms:u64, pub total_ms:u64,
    pub directory:String, pub message:String,
    pub elapsed_ms:u64, pub eta_ms:Option<u64>,
    pub output_bytes:Option<u64>, pub projected_bytes:Option<u64>,
    #[serde(skip)] started:Option<Instant>,
    #[serde(skip)] last_advance_ms:u64,
}
#[derive(Default)]
struct Progress { encoded_ms:Option<u64>, bytes:Option<u64> }
impl Progress {
    // FFmpeg writes each progress record as a block of key=value lines.
    fn line(&mut self,line:&str)->Option<Self>{
        if let Some(us)=line.strip_prefix("out_time_us="){self.encoded_ms=us.parse::<u64>().ok().map(|us|us/1000);}
        else if let Some(bytes)=line.strip_prefix("total_size="){self.bytes=bytes.parse::<u64>().ok();}
        else if line.starts_with("progress="){return Some(std::mem::take(self));}
        None
    }
}
fn scale(a:u64,b:u64,denominator:u64)->Option<u64>{
    if denominator==0{return None;}
    u64::try_from(u128::from(a)*u128::from(b)/u128::from(denominator)).ok()
}
fn output_size(path:&Path)->Option<u64>{fs::metadata(path).ok().filter(|m|m.is_file()).map(|m|m.len())}
impl JobStatus {
    fn tick(&mut self){if let Some(started)=self.started{self.elapsed_ms=started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;}}
    fn progress(&mut self,record:Progress){
        self.tick();
        let before=self.encoded_ms;
        if let Some(ms)=record.encoded_ms{self.encoded_ms=self.encoded_ms.max(ms.min(self.total_ms));}
        if let Some(bytes)=record.bytes{self.output_bytes=Some(bytes);}
        if self.state!="running"{self.eta_ms=None;self.projected_bytes=None;return;}
        if self.encoded_ms>before{
            self.last_advance_ms=self.elapsed_ms;
            // ponytail: cumulative averages smooth rate spikes without historical buffers.
            // A changing scene/encoder can still change the final size and speed.
            if self.elapsed_ms>=3_000 && self.encoded_ms>=1_000{
                self.eta_ms=scale(self.total_ms-self.encoded_ms,self.elapsed_ms,self.encoded_ms);
                self.projected_bytes=self.output_bytes.filter(|&bytes|bytes>=4_096).and_then(|bytes|scale(bytes,self.total_ms,self.encoded_ms));
            }
        }
        if let (Some(visible),Some(projected))=(self.output_bytes,self.projected_bytes){self.projected_bytes=Some(projected.max(visible));}
    }
    fn finish(&mut self,path:&Path){
        self.tick();self.started=None;self.eta_ms=None;self.projected_bytes=None;self.output_bytes=output_size(path);
    }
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
        let mut status=self.status.lock().map_err(|e|e.to_string())?.clone();
        status.tick();
        if status.elapsed_ms.saturating_sub(status.last_advance_ms)>10_000{status.eta_ms=None;}
        Ok(status)
    }
    pub fn start(&self,ffmpeg:&str,ffprobe:&str)->Result<(),String>{
        let (job,prepared_ffmpeg,prepared_ffprobe)=self.last.lock().map_err(|e|e.to_string())?.clone().ok_or("Export a job first")?;
        if ffmpeg!=prepared_ffmpeg || ffprobe!=prepared_ffprobe {return Err("Media tool paths changed. Recheck encoders and prepare a new job.".into())}
        self.start_job(job,ffmpeg,ffprobe)
    }
    pub fn start_job(&self,job:ExportJob,ffmpeg:&str,ffprobe:&str)->Result<(),String>{
        let mut status=self.status.lock().map_err(|e|e.to_string())?;
        if ["running","cancelling","verifying"].contains(&status.state.as_str()){return Err("An encode is already running".into())}
        let dir=Path::new(&job.directory);
        if dir.join("output.mp4").exists(){return Err("Output already exists. Export a new job rather than replacing it.".into())}
        let log=OpenOptions::new().create_new(true).write(true).open(dir.join("ffmpeg.log")).map_err(|e|format!("Cannot create fresh job log: {e}. Export a new job."))?;
        let started=Instant::now();
        let mut child=media::command(ffmpeg).current_dir(dir).args(["-nostdin","-progress","pipe:1","-nostats"]).args(&job.args).stdout(Stdio::piped()).stderr(Stdio::from(log)).spawn().map_err(|e|format!("Cannot start FFmpeg: {e}"))?;
        let stdout=child.stdout.take().ok_or("No FFmpeg progress stream")?;
        *self.child.lock().map_err(|e|e.to_string())?=Some(child);
        *status=JobStatus{state:"running".into(),total_ms:job.duration_ms,directory:job.directory,message:"Encoding; original files are untouched.".into(),started:Some(started),..JobStatus::default()};
        let shared=self.status.clone();let process=self.child.clone();
        let ffprobe=ffprobe.to_owned(); let expected_subtitles=job.languages.len(); let expected_frames=job.expected_frames; let expected_dimensions=job.expected_dimensions; let expected_cover=job.expected_cover; let rate=job.output_fps; let output=Path::new(&status.directory).join("output.mp4");
        std::thread::spawn(move||{
            let mut progress=Progress::default();
            for line in BufReader::new(stdout).lines().map_while(Result::ok){
                if let Some(mut record)=progress.line(&line){
                    if record.bytes.is_none(){record.bytes=output_size(&output);}
                    if let Ok(mut s)=shared.lock(){s.progress(record);}
                }
            }
            let result=process.lock().ok().and_then(|mut p|p.take()).and_then(|mut c|c.wait().ok());
            let ok=result.is_some_and(|r|r.success());
            let verify=if let Ok(mut s)=shared.lock(){
                if s.state=="cancelling"{s.finish(&output);s.state="cancelled".into();s.message="Cancelled. Partial output was kept for review; export a new job before retrying.".into();false}
                else if ok{s.tick();s.eta_ms=None;s.projected_bytes=None;s.output_bytes=output_size(&output);s.state="verifying".into();s.message="Checking output stream metadata…".into();true}
                else{s.finish(&output);s.state="failed".into();s.message="FFmpeg failed. Read ffmpeg.log in the job folder; originals were not changed.".into();false}
            }else{false};
            if verify {
                let measured=crate::project::probe(&output,&ffprobe);
                let main10=crate::encoders::verify_main10_rate(&output,&ffprobe,rate,expected_frames).is_ok();
                if let Ok(mut s)=shared.lock(){
                    let (fps_num,fps_den)=rate.ratio();let frame_ms=(1000*fps_den).div_ceil(fps_num);
                    let valid=main10 && measured.ok().is_some_and(|(duration,streams)|duration.abs_diff(s.total_ms)<=if expected_frames.is_some() {100.max(frame_ms)}else{1000.max(s.total_ms/200)}
                        && streams.iter().filter(|v|v.codec_type=="video"&&!v.attached_pic).count()==1
                        && streams.iter().any(|v|v.codec_type=="video"&&!v.attached_pic&&(v.width,v.height)==(Some(expected_dimensions.0),Some(expected_dimensions.1))&&v.codec_name=="hevc"&&v.pix_fmt.as_deref()==Some("yuv420p10le")&&v.r_frame_rate.as_deref().and_then(|s|crate::project::FrameRate::parse(s).ok())==Some(rate))
                        && streams.iter().filter(|v|v.codec_type=="subtitle").count()==expected_subtitles
                        && streams.iter().filter(|v|v.attached_pic).count()==usize::from(expected_cover.is_some())
                        && expected_cover.as_ref().is_none_or(|cover|streams.iter().any(|v|v.attached_pic&&v.codec_name==cover.codec_name&&v.width==Some(cover.width)&&v.height==Some(cover.height))));
                    s.finish(&output);
                    if valid {s.encoded_ms=s.total_ms;s.state="complete".into();s.message=format!("Output duration, HEVC Main10, {} fps and subtitle track count verified. Check playback before archiving.",rate.label());}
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
        if let Some(p)=child.as_mut(){p.kill().map_err(|e|e.to_string())?;status.state="cancelling".into();status.eta_ms=None;status.projected_bytes=None;}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_estimates_wait_for_a_sample_and_track_actual_size(){
        let mut parser=Progress::default();
        assert!(parser.line("total_size=2048").is_none());
        assert!(parser.line("out_time_us=500000").is_none());
        let mut status=JobStatus{state:"running".into(),total_ms:10_000,elapsed_ms:1_000,..JobStatus::default()};
        status.progress(parser.line("progress=continue").unwrap());
        assert_eq!(status.encoded_ms,500);assert_eq!(status.output_bytes,Some(2048));
        assert_eq!(status.eta_ms,None);assert_eq!(status.projected_bytes,None);
        status.elapsed_ms=5_000;
        parser.line("out_time_us=2000000");parser.line("total_size=10000");
        status.progress(parser.line("progress=continue").unwrap());
        assert_eq!(status.eta_ms,Some(20_000));assert_eq!(status.projected_bytes,Some(50_000));
        // Bad/absent fields do not reset reported progress or fabricate new estimates.
        parser.line("out_time_us=-1");parser.line("total_size=N/A");
        status.progress(parser.line("progress=continue").unwrap());
        assert_eq!(status.encoded_ms,2_000);assert_eq!(status.output_bytes,Some(10_000));
        assert_eq!(scale(u64::MAX,u64::MAX,1),None);
        let runner=Runner::default();status.elapsed_ms=16_000;
        *runner.status.lock().unwrap()=status;
        assert_eq!(runner.status().unwrap().eta_ms,None); // stale progress
        let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("output.mp4");
        fs::write(&path,[0u8;123]).unwrap();
        let mut status=runner.status.lock().unwrap();status.finish(&path);
        assert_eq!(status.elapsed_ms,16_000);assert_eq!(status.output_bytes,Some(123));assert_eq!(status.projected_bytes,None);assert_eq!(status.eta_ms,None);
    }
    #[test]
    fn ffmpeg_progress_total_size_matches_synthetic_mp4(){
        if media::command("ffmpeg").arg("-version").output().is_err(){return;}
        let tmp=tempfile::tempdir().unwrap();let output=tmp.path().join("output.mp4");
        let run=media::command("ffmpeg").args(["-v","error","-f","lavfi","-i","testsrc2=duration=1:size=64x64:rate=24","-c:v","mpeg4","-an","-progress","pipe:1","-nostats"]).arg(&output).output().unwrap();
        assert!(run.status.success(),"{}",String::from_utf8_lossy(&run.stderr));
        let mut progress=Progress::default();
        let final_record=String::from_utf8(run.stdout).unwrap().lines().filter_map(|line|progress.line(line)).last().unwrap();
        assert!(final_record.encoded_ms.unwrap()>0);assert_eq!(final_record.bytes,output_size(&output));
    }
}
