use std::path::{Path,PathBuf};

pub fn supported()->bool {cfg!(all(windows,target_arch="x86_64"))}
const BUILD:&str="ffmpeg-9.1-essentials_build";
pub fn managed_bin(data:&Path)->PathBuf {data.join("tools").join(BUILD).join("bin")}

// Bare executable names still use PATH; ./ paths are relative to Shipwright's
// actual data directory, not the process's working directory.
pub fn resolve(data:&Path, value:&str)->String {
    let value=value.trim();
    if value.starts_with("./") || value.starts_with(".\\"){
        return data.join(&value[2..]).to_string_lossy().into_owned();
    }
    value.to_owned()
}
pub fn relative_setting(data:&Path,value:&str)->String{
    let path=Path::new(value);
    let relative=|p:&Path|format!("./{}",p.to_string_lossy().replace('\\',"/"));
    if let Ok(rest)=path.strip_prefix(data){return relative(rest)}
    // Migrate an old absolute setting when a portable copy was moved or copied.
    if let Some(name)=path.file_name().filter(|n|n.eq_ignore_ascii_case("ffmpeg.exe")||n.eq_ignore_ascii_case("ffprobe.exe")){
        let old_suffix=Path::new("Shipwright-data").join("tools").join(BUILD).join("bin").join(name);
        let managed=managed_bin(data).join(name);
        if path.is_absolute()&&path.ends_with(old_suffix)&&managed.is_file(){
            if let Ok(rest)=managed.strip_prefix(data){return relative(rest)}
        }
    }
    value.to_owned()
}
#[test]
fn settings_follow_data_directory(){
    let original=tempfile::tempdir().unwrap();
    let moved=tempfile::tempdir().unwrap();
    let a=original.path().join("Shipwright-data");
    let b=moved.path().join("Shipwright-data");
    let old=managed_bin(&a).join("ffprobe.exe");
    let new=managed_bin(&b).join("ffprobe.exe");
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    std::fs::write(&new,b"fixture").unwrap();
    let stored=relative_setting(&a,&old.to_string_lossy());
    assert_eq!(stored,format!("./tools/{BUILD}/bin/ffprobe.exe"));
    assert_eq!(PathBuf::from(resolve(&b,&stored)),new);
    assert_eq!(relative_setting(&b,&old.to_string_lossy()),stored);
    assert_eq!(resolve(&b,"ffprobe"),"ffprobe");
    let outside=original.path().join("externally-managed-ffprobe.exe");
    assert_eq!(relative_setting(&b,&outside.to_string_lossy()),outside.to_string_lossy().into_owned());
}

#[cfg(all(windows,target_arch="x86_64"))]
pub fn install(data:&Path,progress:impl Fn(&str))->Result<PathBuf,String>{
    use std::{fs,io::Read,sync::Mutex};
    use sha2::{Digest,Sha256};
    static RUNNING:Mutex<()>=Mutex::new(());
    let _guard=RUNNING.try_lock().map_err(|_|"A media tool installation is already running")?;
    const URL:&str="https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip";
    const SHA:&str="b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";
    const LENGTH:u64=119467219;
    let err=|e:std::io::Error|e.to_string();
    let root=data.join("tools");
    fs::create_dir_all(&root).map_err(err)?;
    let target=root.join(BUILD);
    fn verify_bin(bin:&Path)->Result<(),String>{
        let probe=crate::media::command(&bin.join("ffprobe.exe").to_string_lossy()).arg("-version").output().map_err(|e|e.to_string())?;
        let enc=crate::media::command(&bin.join("ffmpeg.exe").to_string_lossy()).args(["-hide_banner","-encoders"]).output().map_err(|e|e.to_string())?;
        if !probe.status.success()||!enc.status.success()||!String::from_utf8_lossy(&enc.stdout).contains("libx265"){
            return Err("Downloaded media tools did not pass FFprobe and HEVC encoder checks.".into())
        }
        Ok(())
    }
    if target.exists(){
        if fs::read_to_string(target.join("source.sha256")).ok().as_deref()!=Some(SHA){return Err("An unrecognized FFmpeg folder already exists in Shipwright-data/tools; it was not overwritten.".into())}
        verify_bin(&target.join("bin"))?;
        return Ok(target.join("bin"))
    }
    // Only OS-supplied Windows binaries receive a fixed HTTPS URL and a temp path.
    let system=PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows SystemRoot is missing")?).join("System32");
    let scratch=tempfile::Builder::new().prefix("ffmpeg-download-").tempdir_in(&root).map_err(err)?;
    let archive=scratch.path().join("ffmpeg.zip");
    progress("Downloading FFmpeg 9.1 from its build publisher (114 MiB)…");
    let out=crate::media::command(&system.join("curl.exe").to_string_lossy())
        .args(["--fail","--location","--proto","=https","--proto-redir","=https","--connect-timeout","15","--max-time","600","--retry","2","--max-filesize","119467219","--output"])
        .arg(&archive).arg(URL).output().map_err(err)?;
    if !out.status.success(){return Err(format!("FFmpeg download failed: {}",String::from_utf8_lossy(&out.stderr).chars().rev().take(400).collect::<String>().chars().rev().collect::<String>()))}
    progress("Verifying pinned SHA-256 before extraction…");
    let mut file=fs::File::open(&archive).map_err(err)?;
    if file.metadata().map_err(err)?.len()!=LENGTH{return Err("FFmpeg archive size did not match the pinned release.".into())}
    let mut hash=Sha256::new();let mut buf=vec![0;1024*1024];
    loop{let n=file.read(&mut buf).map_err(err)?;if n==0{break}hash.update(&buf[..n]);}
    if format!("{:x}",hash.finalize())!=SHA{return Err("FFmpeg download failed SHA-256 verification; no tools installed.".into())}
    drop(file);
    // Archive bytes are authenticated by the pinned SHA before extraction.
    progress("Extracting the verified package and checking HEVC support…");
    let out=crate::media::command(&system.join("tar.exe").to_string_lossy()).arg("-xf").arg(&archive).arg("-C").arg(scratch.path()).output().map_err(err)?;
    if !out.status.success(){return Err("Windows could not extract the verified FFmpeg archive.".into())}
    let extracted=scratch.path().join(BUILD);
    verify_bin(&extracted.join("bin"))?;
    fs::write(extracted.join("source.sha256"),SHA).map_err(err)?;
    // Preserve upstream license, documentation, and all other extracted files.
    fs::rename(&extracted,&target).map_err(err)?;
    progress("FFmpeg and FFprobe are ready.");
    Ok(target.join("bin"))
}
#[cfg(not(all(windows,target_arch="x86_64")))]
pub fn install(_data:&Path,_progress:impl Fn(&str))->Result<PathBuf,String>{
    Err("Automatic FFmpeg installation currently supports Windows x64. Install FFmpeg with your operating system package manager.".into())
}
#[cfg(all(test,windows,target_arch="x86_64"))]
#[test]
fn download_and_reuse_verified_tools(){
    if std::env::var_os("SHIPWRIGHT_TEST_DOWNLOAD").is_none(){return}
    let tmp=tempfile::tempdir().unwrap();
    let bin=install(tmp.path(),|_|{}).unwrap();
    assert!(bin.join("ffmpeg.exe").is_file()&&bin.join("ffprobe.exe").is_file());
    assert_eq!(bin,install(tmp.path(),|_|{}).unwrap());
}
