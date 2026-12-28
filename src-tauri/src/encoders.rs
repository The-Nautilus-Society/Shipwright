//! Encoder settings and bounded, real synthetic capability probes.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::project::FrameRate;

type Result<T> = std::result::Result<T, String>;
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const OUTPUT_LIMIT: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encoder {
    #[default]
    Cpu,
    Nvenc,
    Amf,
    Qsv,
}
impl Encoder {
    const ALL: [Self; 4] = [Self::Cpu, Self::Nvenc, Self::Amf, Self::Qsv];
    fn ffmpeg(self) -> &'static str {
        match self {
            Self::Cpu => "libx265",
            Self::Nvenc => "hevc_nvenc",
            Self::Amf => "hevc_amf",
            Self::Qsv => "hevc_qsv",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU (libx265)",
            Self::Nvenc => "NVIDIA NVENC",
            Self::Amf => "AMD AMF",
            Self::Qsv => "Intel Quick Sync",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareQuality {
    pub quality: u8,
    pub preset: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EncoderSettings {
    pub selected: Encoder,
    pub nvenc: HardwareQuality,
    pub amf: HardwareQuality,
    pub qsv: HardwareQuality,
}
impl Default for EncoderSettings {
    fn default() -> Self {
        let quality = |preset: &str| HardwareQuality { quality: 20, preset: preset.into() };
        Self {
            selected: Encoder::Cpu,
            nvenc: quality("p5"),
            amf: quality("quality"),
            qsv: quality("slow"),
        }
    }
}
impl EncoderSettings {
    pub fn validate(&self) -> Result<()> {
        for (encoder, setting, min, presets) in [
            (Encoder::Nvenc, &self.nvenc, 1, &["p1", "p2", "p3", "p4", "p5", "p6", "p7"][..]),
            (Encoder::Amf, &self.amf, 0, &["speed", "balanced", "quality"][..]),
            (Encoder::Qsv, &self.qsv, 1, &["veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow"][..]),
        ] {
            if !(min..=51).contains(&setting.quality) || !presets.contains(&setting.preset.as_str()) {
                return Err(format!("Invalid {} quality or preset", encoder.label()));
            }
        }
        Ok(())
    }
    /// QSV is explicitly initialized as hardware, then receives uploaded P010 frames.
    /// This avoids accepting a software-only Media SDK session as hardware.
    pub fn global_args(&self) -> Vec<String> {
        if self.selected == Encoder::Qsv {
            vec!["-init_hw_device".into(), "qsv=shipqsv:hw_any".into(),
                 "-filter_hw_device".into(), "shipqsv".into()]
        } else {
            Vec::new()
        }
    }
    pub fn video_args(&self, filter: String, crf: u8, cpu_preset: &str) -> Vec<String> {
        let (filter, pix) = match self.selected {
            Encoder::Cpu => (filter, "yuv420p10le"),
            Encoder::Nvenc | Encoder::Amf => (format!("{filter},format=p010le"), "p010le"),
            Encoder::Qsv => (format!("{filter},format=p010le,hwupload=extra_hw_frames=32"), "qsv"),
        };
        let mut args = vec![
            "-vf".into(), filter, "-c:v".into(), self.selected.ffmpeg().into(),
            "-profile:v".into(), "main10".into(), "-pix_fmt".into(), pix.into(),
        ];
        match self.selected {
            Encoder::Cpu => args.extend(["-preset".into(), cpu_preset.into(), "-crf".into(), crf.to_string()]),
            Encoder::Nvenc => args.extend([
                "-preset".into(), self.nvenc.preset.clone(), "-rc".into(), "vbr".into(),
                "-cq".into(), self.nvenc.quality.to_string(), "-b:v".into(), "0".into(),
            ]),
            Encoder::Amf => args.extend([
                "-quality".into(), self.amf.preset.clone(), "-rc".into(), "cqp".into(),
                "-qp_i".into(), self.amf.quality.to_string(), "-qp_p".into(), self.amf.quality.to_string(),
            ]),
            Encoder::Qsv => args.extend([
                "-preset".into(), self.qsv.preset.clone(), "-global_quality".into(), self.qsv.quality.to_string(),
            ]),
        }
        args
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EncoderCapability {
    pub encoder: Encoder,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Default)]
pub struct EncoderCache {
    entries: Arc<Mutex<HashMap<(String, String, FrameRate), Vec<EncoderCapability>>>>,
}
impl EncoderCache {
    fn get_or_probe(
        &self, ffmpeg: &str, ffprobe: &str, rate: FrameRate, force: bool,
        probe: impl FnOnce() -> Vec<EncoderCapability>,
    ) -> Result<Vec<EncoderCapability>> {
        let key = (ffmpeg.to_owned(), ffprobe.to_owned(), rate);
        if !force {
            if let Some(saved) = self.entries.lock().map_err(|e| e.to_string())?.get(&key).cloned() {
                return Ok(saved);
            }
        }
        // Never hold the cache lock while initializing a driver or waiting on a process.
        let result = probe();
        self.entries.lock().map_err(|e| e.to_string())?.insert(key, result.clone());
        Ok(result)
    }
    pub fn detect(&self, ffmpeg: &str, ffprobe: &str, rate: FrameRate, force: bool) -> Result<Vec<EncoderCapability>> {
        self.get_or_probe(ffmpeg, ffprobe, rate, force, || detect(ffmpeg, ffprobe, rate))
    }
    pub fn require(&self, encoder: Encoder, ffmpeg: &str, ffprobe: &str, rate: FrameRate) -> Result<()> {
        let result = self.detect(ffmpeg, ffprobe, rate, false)?;
        if result.iter().any(|status| status.encoder == encoder && status.available) {
            return Ok(());
        }
        let reason = result.iter().find(|r| r.encoder == encoder)
            .and_then(|r| r.reason.as_deref()).unwrap_or("Could not initialize encoder");
        Err(format!("{} is unavailable at {} fps: {reason}. Recheck encoders or explicitly choose another encoder or frame rate.", encoder.label(), rate.label()))
    }
}

/// Redirect output into temporary files: no pipe-fill deadlock, and no
/// unbounded memory buffering. A synthetic command that hangs is killed/reaped.
pub(crate) fn bounded(mut command: Command, timeout: Duration) -> Result<String> {
    let mut stdout = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut stderr = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut child = command.stdin(Stdio::null())
        .stdout(Stdio::from(stdout.try_clone().map_err(|e| e.to_string())?))
        .stderr(Stdio::from(stderr.try_clone().map_err(|e| e.to_string())?))
        .spawn().map_err(|e| format!("Cannot start media tool: {e}"))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {},
            Err(e) => { let _ = child.kill(); let _ = child.wait(); return Err(format!("Could not wait for media tool: {e}")); }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Media tool initialization timed out".into());
        }
        let size = stdout.metadata().and_then(|a| stderr.metadata().map(|b| a.len().max(b.len())));
        match size {
            Ok(size) if size <= OUTPUT_LIMIT => {}
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Media tool produced unexpected probe output".into());
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    fn read(file: &mut std::fs::File) -> Result<String> {
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(OUTPUT_LIMIT + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > OUTPUT_LIMIT { return Err("Unexpected probe output".into()); }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
    if !status.success() {
        let diagnostic = read(&mut stderr)?;
        let short = diagnostic.lines().find(|l| !l.trim().is_empty())
            .unwrap_or("Media tool exited unsuccessfully").chars().take(250).collect::<String>();
        return Err(short);
    }
    read(&mut stdout)
}

pub fn tool_works(tool: &str) -> bool {
    let mut command=crate::media::command(tool);
    command.arg("-version");
    bounded(command, PROBE_TIMEOUT).is_ok()
}

// FFmpeg 7+ accepts the modern file-argument syntax. Older installations
// (notably FFmpeg 6) use the legacy option. Probe actual execution, not a
// version string or help listing, only when preparing an affected trim job.
pub fn filter_graph_file_option(ffmpeg:&str)->Result<&'static str>{
    let dir=tempfile::tempdir().map_err(|e|e.to_string())?;
    std::fs::write(dir.path().join("probe.ffgraph"),"[0:v:0]null[outv]").map_err(|e|e.to_string())?;
    let mut reason=String::new();
    for flag in ["-/filter_complex","-filter_complex_script"] {
        let mut command=crate::media::command(ffmpeg);
        command.current_dir(dir.path()).args(["-nostdin","-hide_banner","-v","error","-f","lavfi","-i","color=c=black:s=16x16:r=60:d=0.05",flag,"probe.ffgraph","-map","[outv]","-frames:v","1","-f","null","-"]);
        match bounded(command,PROBE_TIMEOUT){Ok(_)=>return Ok(flag),Err(e)=>reason=e}
    }
    Err(format!("The configured FFmpeg cannot load a trim filter graph: {reason}. Update FFmpeg or select a compatible executable."))
}

fn collect_capabilities(
    listed: &str, mut initialize: impl FnMut(Encoder) -> Result<()>,
) -> Vec<EncoderCapability> {
    Encoder::ALL.into_iter().map(|encoder| {
        let available = listed.lines().any(|line| line.split_whitespace().nth(1) == Some(encoder.ffmpeg()));
        let attempt = if available { initialize(encoder) } else {
            Err("Encoder is not included in this FFmpeg build".into())
        };
        EncoderCapability { encoder, available: attempt.is_ok(), reason: attempt.err() }
    }).collect()
}

fn detect(ffmpeg: &str, ffprobe: &str, rate: FrameRate) -> Vec<EncoderCapability> {
    let mut command = crate::media::command(ffmpeg);
    command.args(["-hide_banner", "-encoders"]);
    match bounded(command, PROBE_TIMEOUT) {
        Ok(listed) => collect_capabilities(&listed, |encoder| initialize(encoder, ffmpeg, ffprobe, rate)),
        Err(reason) => Encoder::ALL.into_iter().map(|encoder| EncoderCapability {
            encoder, available: false, reason: Some(reason.clone()),
        }).collect(),
    }
}

fn initialize(encoder: Encoder, ffmpeg: &str, ffprobe: &str, rate: FrameRate) -> Result<()> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = dir.path().join("synthetic.mp4");
    let settings = EncoderSettings { selected: encoder, ..Default::default() };
    let mut command = crate::media::command(ffmpeg);
    command.args(["-nostdin", "-hide_banner", "-v", "error"])
        .args(settings.global_args())
        .args(["-f", "lavfi", "-i", &format!("color=c=blue:s=256x256:r={}",rate.as_str()), "-frames:v", "6", "-an"])
        .args(settings.video_args(format!("fps={}",rate.as_str()), 20, "fast"));
    if encoder == Encoder::Cpu {
        // Probe only: use a small thread pool, not the real export's settings.
        command.args(["-x265-params", "pools=1:frame-threads=1:log-level=error"]);
    }
    command.args(["-tag:v", "hvc1", "-n"]).arg(&output);
    bounded(command, PROBE_TIMEOUT)?;
    verify_main10_rate(&output, ffprobe, rate, Some(6))
}

#[derive(Deserialize)]
struct ProbeOutput { streams: Vec<VideoProbe> }
#[derive(Deserialize)]
struct VideoProbe { codec_name: Option<String>, profile: Option<String>, pix_fmt: Option<String>, r_frame_rate: Option<String>, nb_frames: Option<String> }

pub fn verify_main10(path: &Path, ffprobe: &str) -> Result<()> {
    verify_main10_rate(path,ffprobe,FrameRate::default(),None)
}
pub fn verify_main10_frames(path: &Path, ffprobe: &str, expected_frames: Option<u64>) -> Result<()> {
    verify_main10_rate(path,ffprobe,FrameRate::default(),expected_frames)
}
pub fn verify_main10_rate(path: &Path, ffprobe: &str, rate: FrameRate, expected_frames: Option<u64>) -> Result<()> {
    let mut command = crate::media::command(if ffprobe.trim().is_empty() { "ffprobe" } else { ffprobe });
    command.args(["-v", "error", "-select_streams", "V:0",
                  "-show_entries", "stream=codec_name,profile,pix_fmt,r_frame_rate,nb_frames", "-of", "json"]).arg(path);
    let output = bounded(command, PROBE_TIMEOUT)?;
    let output: ProbeOutput = serde_json::from_str(&output).map_err(|e| format!("Cannot inspect encoded video: {e}"))?;
    if output.streams.iter().any(|v|
        v.codec_name.as_deref() == Some("hevc")
        && v.profile.as_deref().is_some_and(|p| p.eq_ignore_ascii_case("main 10"))
        && v.pix_fmt.as_deref() == Some("yuv420p10le")
        && v.r_frame_rate.as_deref().and_then(|s|FrameRate::parse(s).ok()) == Some(rate)
        && expected_frames.is_none_or(|n| v.nb_frames.as_deref().and_then(|s|s.parse().ok())==Some(n))
    ) { Ok(()) } else { Err(format!("Encoder output was not HEVC Main10, 10-bit, {} fps with the expected frame count {:?}. Probe: {}",rate.label(),expected_frames,output.chars().take(600).collect::<String>())) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flags_and_defaults() {
        let mut settings = EncoderSettings::default();
        assert_eq!(settings.selected, Encoder::Cpu);
        let flags = |s: &EncoderSettings| s.video_args("fps=60".into(), 20, "slow");
        let contains = |args: &[String], key: &str, value: &str| args.windows(2).any(|p| p[0] == key && p[1] == value);
        assert!(contains(&flags(&settings), "-crf", "20"));
        assert!(contains(&flags(&settings), "-pix_fmt", "yuv420p10le"));
        settings.selected = Encoder::Nvenc;
        assert!(contains(&flags(&settings), "-rc", "vbr"));
        assert!(contains(&flags(&settings), "-cq", "20"));
        assert!(contains(&flags(&settings), "-pix_fmt", "p010le"));
        settings.selected = Encoder::Amf;
        assert!(contains(&flags(&settings), "-rc", "cqp"));
        assert!(contains(&flags(&settings), "-qp_i", "20"));
        assert!(contains(&flags(&settings), "-qp_p", "20"));
        settings.selected = Encoder::Qsv;
        assert!(contains(&flags(&settings), "-global_quality", "20"));
        assert!(contains(&flags(&settings), "-pix_fmt", "qsv"));
        assert!(contains(&settings.global_args(), "-init_hw_device", "qsv=shipqsv:hw_any"));
        assert!(flags(&settings).iter().any(|s| s.contains("format=p010le,hwupload")));
        settings.nvenc.quality = 0;
        assert!(settings.validate().is_err());
        settings.nvenc.quality = 20;
        settings.amf.preset = "p5".into();
        assert!(settings.validate().is_err());
        assert_eq!(serde_json::from_str::<EncoderSettings>("{}").unwrap(), EncoderSettings::default());
    }

    #[test]
    fn listed_is_not_initialized_and_cache_is_path_scoped() {
        let mut called = Vec::new();
        let statuses = collect_capabilities(" V..... libx265 CPU\n V..... hevc_nvenc NVIDIA\n V..... hevc_qsv Intel", |e| {
            called.push(e);
            if e == Encoder::Cpu { Ok(()) } else { Err("mock driver initialization timed out".into()) }
        });
        assert_eq!(called, vec![Encoder::Cpu, Encoder::Nvenc, Encoder::Qsv]);
        assert_eq!(statuses.iter().filter(|r|r.available).count(), 1);
        assert!(statuses[1].reason.as_deref().unwrap().contains("timed out"));
        assert!(!statuses[2].available);
        let cache = EncoderCache::default();
        cache.get_or_probe("ffmpeg", "ffprobe", FrameRate::F60, false, || statuses.clone()).unwrap();
        cache.get_or_probe("ffmpeg", "ffprobe", FrameRate::F60, false, || panic!("cached")).unwrap();
        cache.get_or_probe("new-ffmpeg", "ffprobe", FrameRate::F60, false, || Vec::new()).unwrap();
        assert!(cache.get_or_probe("ffmpeg", "ffprobe", FrameRate::F120, false, || Vec::new()).unwrap().is_empty());
        assert!(cache.get_or_probe("ffmpeg", "ffprobe", FrameRate::F60, true, || Vec::new()).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn hung_process_times_out() {
        let mut command = Command::new("sleep");
        command.arg("5");
        let start = Instant::now();
        assert!(bounded(command, Duration::from_millis(100)).unwrap_err().contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn synthetic_cpu_main10_probe() {
        if Command::new("ffmpeg").arg("-version").output().is_err()
            || Command::new("ffprobe").arg("-version").output().is_err() { return; }
        let cache=EncoderCache::default();
        let capabilities=cache.detect("ffmpeg","ffprobe",FrameRate::F60,false).unwrap();
        for capability in &capabilities {
            println!("{}: {} {}",capability.encoder.label(),capability.available,
                     capability.reason.as_deref().unwrap_or(""));
        }
        assert!(capabilities.iter().any(|c|c.encoder==Encoder::Cpu&&c.available));
        for unavailable in capabilities.iter().filter(|c|!c.available) {
            assert!(cache.require(unavailable.encoder,"ffmpeg","ffprobe",FrameRate::F60).is_err());
        }
        cache.require(Encoder::Cpu,"ffmpeg","ffprobe",FrameRate::F60).unwrap();
    }
}
