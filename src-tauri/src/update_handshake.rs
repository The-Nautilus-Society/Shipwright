//! Private per-attempt updater handshake and bounded retry helpers.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
    process::Child,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const READY_TIMEOUT: Duration = Duration::from_secs(40);
pub const PROCEED_TIMEOUT: Duration = Duration::from_secs(45);
pub const PARENT_EXIT_TIMEOUT: Duration = Duration::from_secs(120);
const RETRY_ATTEMPTS: u32 = 30;
const MAX_MARKER: u64 = 128;

pub fn transient_lock(e: &io::Error) -> bool {
    // Windows access denied, sharing violation and lock violation. Never
    // retry an occupied destination or other permanent filesystem failure.
    matches!(e.raw_os_error(), Some(5 | 32 | 33))
}
fn retry_with<T>(mut operation: impl FnMut() -> io::Result<T>, mut pause: impl FnMut(u32)) -> io::Result<T> {
    for attempt in 0..RETRY_ATTEMPTS {
        match operation() {
            Ok(v) => return Ok(v),
            Err(e) if attempt+1 < RETRY_ATTEMPTS && transient_lock(&e) => pause(attempt),
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}
#[cfg(windows)]
pub fn retry_locked<T>(operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    retry_with(operation, |attempt| {
        // ~27 seconds maximum between attempts, enough for brief antivirus,
        // image-section and WebView shutdown locks without endless retries.
        std::thread::sleep(Duration::from_millis((250 * (attempt as u64+1)).min(1000)));
    })
}

pub fn token(parent: u32, helper: u32, version: &str) -> String {
    format!("parent={parent}\nhelper={helper}\nversion={version}\n")
}

fn normal_file(meta: &fs::Metadata) -> bool {
    if !meta.is_file() { return false; }
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return false; }
    }
    true
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub fn initialize_log(stage: &Path) -> io::Result<()> {
    write_new(&stage.join("attempt.log"), b"Shipwright portable update attempt\n")
}
pub fn log(stage: &Path, message: &str) -> io::Result<()> {
    let path = stage.join("attempt.log");
    if !normal_file(&fs::symlink_metadata(&path)?) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Not a normal attempt log"));
    }
    let mut options = OpenOptions::new();
    options.append(true);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        // Do not follow a final reparse point if the log was replaced.
        options.custom_flags(0x00200000);
    }
    let mut file = options.open(path)?;
    if !normal_file(&file.metadata()?) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Not a normal attempt log"));
    }
    let millis = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let line = format!("{millis} {}\n", message.replace(['\r','\n'], " "));
    file.write_all(line.as_bytes())?;
    file.sync_data()
}

/// Keep the first terminal status on disk even when a later attempt succeeds.
pub fn terminal(stage: &Path, message: &str) {
    let _ = log(stage, message);
    let _ = write_new(&stage.join("attempt-result.txt"), message.as_bytes());
}

pub fn publish_marker(path: &Path, expected: &str) -> io::Result<()> {
    if expected.len() as u64 > MAX_MARKER {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Oversized update handshake marker"));
    }
    write_new(path, expected.as_bytes())
}
fn marker_matches(path: &Path, expected: &str) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind()==io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if !normal_file(&meta) || meta.len()>MAX_MARKER {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid update handshake marker"));
    }
    let mut file = File::open(path)?;
    if !normal_file(&file.metadata()?) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid update handshake marker"));
    }
    use std::io::Read;
    let mut data = Vec::new();
    Read::by_ref(&mut file).take(MAX_MARKER+1).read_to_end(&mut data)?;
    if data == expected.as_bytes() { return Ok(true); }
    // A create_new/write may briefly expose the empty/partial expected file.
    if expected.as_bytes().starts_with(&data) { return Ok(false); }
    Err(io::Error::new(io::ErrorKind::InvalidData, "Unexpected update handshake token"))
}

pub fn poll_marker(path: &Path, expected: &str) -> Result<bool,String> {
    match marker_matches(path, expected) {
        Ok(matched) => Ok(matched),
        Err(e) if transient_lock(&e) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

pub fn wait_ready(stage:&Path, child:&mut Child, expected:&str, timeout:Duration) -> Result<(),String> {
    let deadline=Instant::now()+timeout;
    loop {
        if let Some(status)=child.try_wait().map_err(|e|e.to_string())? {
            return Err(format!("Update helper exited before readiness acknowledgement ({status})."));
        }
        if poll_marker(&stage.join("ready.txt"),expected)? {
            if child.try_wait().map_err(|e|e.to_string())?.is_none() { return Ok(()); }
            return Err("Update helper exited after signalling readiness.".into());
        }
        if Instant::now()>=deadline {
            return Err("Update helper did not acknowledge readiness before timeout. Shipwright will remain open.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn wait_proceed(stage:&Path, expected:&str, timeout:Duration, mut parent_alive:impl FnMut()->Result<bool,String>) -> Result<(),String> {
    let deadline=Instant::now()+timeout;
    loop {
        // If the parent already exited, the durable proceed marker must
        // exist: it is published before requesting the app exit.
        if poll_marker(&stage.join("proceed.txt"),expected)? { return Ok(()); }
        if !parent_alive()? {
            return Err("Update parent exited without authorizing the swap.".into());
        }
        if Instant::now()>=deadline {
            return Err("Update parent did not authorize the swap before timeout.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    #[test]
    fn transient_retries_bounded_and_permanent_errors_never_retried() {
        let mut tries=0;
        let mut sleeps=0;
        retry_with(||{tries+=1;if tries<4{Err(io::Error::from_raw_os_error(32))}else{Ok(())}}, |_|{sleeps+=1}).unwrap();
        assert_eq!((tries,sleeps),(4,3));
        let mut tries=0;
        assert!(retry_with::<()>(||{tries+=1;Err(io::Error::from_raw_os_error(80))}, |_|panic!("destination conflict must not be retried")).is_err());
        assert_eq!(tries,1);
        let mut tries=0;
        assert!(retry_with::<()>(||{tries+=1;Err(io::Error::from_raw_os_error(5))}, |_|{}).is_err());
        assert_eq!(tries,RETRY_ATTEMPTS);
    }
    #[test]
    fn durable_per_attempt_status_does_not_overwrite_previous() {
        let root=tempfile::tempdir().unwrap();
        let a=root.path().join("first");let b=root.path().join("second");
        fs::create_dir(&a).unwrap();fs::create_dir(&b).unwrap();
        initialize_log(&a).unwrap();initialize_log(&b).unwrap();
        terminal(&a,"first failed before swap");terminal(&b,"second succeeded");
        terminal(&a,"later attempt did not erase first result");
        assert_eq!(fs::read_to_string(a.join("attempt-result.txt")).unwrap(),"first failed before swap");
        assert_eq!(fs::read_to_string(b.join("attempt-result.txt")).unwrap(),"second succeeded");
        assert!(fs::read_to_string(a.join("attempt.log")).unwrap().contains("later attempt"));
    }
    #[test]
    fn marker_and_proceed_require_exact_token() {
        let stage=tempfile::tempdir().unwrap();let t=token(10,20,"0.1.9");
        assert!(!poll_marker(&stage.path().join("ready.txt"),&t).unwrap());
        publish_marker(&stage.path().join("ready.txt"),&t).unwrap();
        assert!(poll_marker(&stage.path().join("ready.txt"),&t).unwrap());
        assert!(publish_marker(&stage.path().join("ready.txt"),&t).is_err());
        assert!(poll_marker(&stage.path().join("ready.txt"),&token(10,21,"0.1.9")).is_err());
        assert!(wait_proceed(stage.path(),&t,Duration::from_millis(20),||Ok(false)).is_err());
        publish_marker(&stage.path().join("proceed.txt"),&t).unwrap();
        assert!(wait_proceed(stage.path(),&t,Duration::from_millis(20),||Ok(false)).is_ok());
    }
    #[test]
    fn real_helper_acknowledges_then_waits_for_authorization() {
        let stage=tempfile::tempdir().unwrap();
        let mut child=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","update_handshake::tests::helper_fixture"])
            .env("SHIPWRIGHT_HANDSHAKE_TEST_STAGE",stage.path())
            .env("SHIPWRIGHT_TEST_PARENT_PID",std::process::id().to_string())
            .spawn().unwrap();
        let t=token(std::process::id(),child.id(),"0.1.9");
        wait_ready(stage.path(),&mut child,&t,Duration::from_secs(5)).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        assert!(!stage.path().join("observed-proceed").exists());
        publish_marker(&stage.path().join("proceed.txt"),&t).unwrap();
        assert!(child.wait().unwrap().success());
        assert!(stage.path().join("observed-proceed").exists());
    }
    #[test]
    fn absent_readiness_times_out_without_proceed_marker() {
        let stage=tempfile::tempdir().unwrap();
        let mut child=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","update_handshake::tests::unready_helper_fixture"])
            .env("SHIPWRIGHT_UNREADY_TEST","1").spawn().unwrap();
        let t=token(std::process::id(),child.id(),"0.1.9");
        assert!(wait_ready(stage.path(),&mut child,&t,Duration::from_millis(100)).is_err());
        let _=child.kill();let _=child.wait();
        assert!(!stage.path().join("proceed.txt").exists());
    }
    #[test]
    fn dead_helper_cannot_authorize_parent_exit_even_with_ready_marker() {
        let stage=tempfile::tempdir().unwrap();
        let mut child=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","update_handshake::tests::helper_exits_after_ready_fixture"])
            .env("SHIPWRIGHT_DEAD_HELPER_STAGE",stage.path())
            .env("SHIPWRIGHT_TEST_PARENT_PID",std::process::id().to_string())
            .spawn().unwrap();
        let t=token(std::process::id(),child.id(),"0.1.9");
        assert!(child.wait().unwrap().success());
        assert!(poll_marker(&stage.path().join("ready.txt"),&t).unwrap());
        assert!(wait_ready(stage.path(),&mut child,&t,Duration::from_millis(100)).is_err());
        assert!(!stage.path().join("proceed.txt").exists());
    }
    #[test]
    fn helper_exits_after_ready_fixture() {
        let Some(stage)=std::env::var_os("SHIPWRIGHT_DEAD_HELPER_STAGE") else{return};
        let parent=std::env::var("SHIPWRIGHT_TEST_PARENT_PID").unwrap().parse().unwrap();
        let t=token(parent,std::process::id(),"0.1.9");
        publish_marker(&std::path::PathBuf::from(stage).join("ready.txt"),&t).unwrap();
    }
    #[test]
    fn helper_fixture() {
        let Some(stage)=std::env::var_os("SHIPWRIGHT_HANDSHAKE_TEST_STAGE") else{return};
        let stage=std::path::PathBuf::from(stage);
        // The production helper receives its parent's actual PID; fixture
        // obtains it from the process ID written by the test harness below.
        let parent=std::env::var("SHIPWRIGHT_TEST_PARENT_PID").unwrap().parse().unwrap();
        let t=token(parent,std::process::id(),"0.1.9");
        publish_marker(&stage.join("ready.txt"),&t).unwrap();
        wait_proceed(&stage,&t,Duration::from_secs(5),||Ok(true)).unwrap();
        publish_marker(&stage.join("observed-proceed"),&t).unwrap();
    }
    #[test]
    fn unready_helper_fixture() {
        if std::env::var_os("SHIPWRIGHT_UNREADY_TEST").is_some(){std::thread::sleep(Duration::from_secs(2))}
    }
}
