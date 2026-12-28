//! Signed portable update download and public release history.
//! The installer updater remains Tauri's normal mechanism for installed copies.
use serde::{Deserialize,Serialize};
use std::{path::{Path,PathBuf},time::Duration};
#[cfg(windows)] use crate::update_handshake as handshake;

const REPO:&str="The-Nautilus-Society/Shipwright";
const MAX_EXE:usize=128*1024*1024;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
fn client()->Result<reqwest::Client,String>{
    reqwest::Client::builder().user_agent("Shipwright-updater").https_only(true)
        .connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(180)).build().map_err(err)
}
async fn fetch(client:&reqwest::Client,url:&str,limit:usize,mut progress:impl FnMut(u64,Option<u64>))->Result<Vec<u8>,String>{
    let mut response=client.get(url).send().await.map_err(err)?.error_for_status().map_err(err)?;
    let total=response.content_length();
    if total.is_some_and(|n|n>limit as u64){return Err("Download is larger than expected.".into())}
    let mut bytes=Vec::new();
    while let Some(chunk)=response.chunk().await.map_err(err)?{
        if bytes.len().saturating_add(chunk.len())>limit{return Err("Download size limit exceeded.".into())}
        bytes.extend_from_slice(&chunk);progress(bytes.len() as u64,total);
    }
    Ok(bytes)
}
fn version_key(value:&str)->Option<[u64;3]>{
    let parts:Vec<_>=value.split('.').map(str::parse::<u64>).collect::<Result<_,_>>().ok()?;
    let key:[u64;3]=parts.try_into().ok()?;
    (format!("{}.{}.{}",key[0],key[1],key[2])==value).then_some(key)
}
fn portable_name(version:&str)->String{format!("Shipwright_{version}_x64-portable.exe")}
fn verify_portable(bytes:&[u8],sig_b64:&str,key_b64:&str,version:&str)->Result<(),String>{
    use base64::{Engine as _,engine::general_purpose::STANDARD};
    if version_key(version).is_none(){return Err("Invalid release version".into())}
    let decode=|s:&str|String::from_utf8(STANDARD.decode(s.trim()).map_err(err)?).map_err(err);
    let key=minisign_verify::PublicKey::decode(&decode(key_b64)?).map_err(err)?;
    let sig=minisign_verify::Signature::decode(&decode(sig_b64)?).map_err(err)?;
    key.verify(bytes,&sig,true).map_err(|_|"Portable release signature verification failed.".to_owned())?;
    // The global minisign signature covers the trusted comment. Bind the
    // payload to both the version and *portable executable* asset name;
    // an installer signed with the same key is not a portable update.
    let comment=sig.trusted_comment();
    let expected_name=portable_name(version);
    if !comment.split('\t').any(|f|f.strip_prefix("version:")==Some(version))
        || !comment.split('\t').any(|f|f.strip_prefix("file:")==Some(expected_name.as_str()))
        || !bytes.starts_with(b"MZ") {
        return Err("Signature does not identify the exact portable EXE and release version.".into())
    }
    Ok(())
}
#[derive(Serialize,Deserialize,Clone)]
#[serde(rename_all="camelCase")]
pub struct ReleaseNote{pub version:String,pub date:String,pub title:String,pub body:String,pub prerelease:bool}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct History{releases:Vec<ReleaseNote>,has_more:bool}
#[derive(Deserialize)]
struct GitHubRelease{tag_name:String,name:Option<String>,body:Option<String>,published_at:Option<String>,draft:bool,prerelease:bool}
#[tauri::command]
pub async fn release_history(page:u32)->Result<History,String>{
    if !(1..=100).contains(&page){return Err("Invalid changelog page".into())}
    let url=format!("https://api.github.com/repos/{REPO}/releases?per_page=30&page={page}");
    let bytes=fetch(&client()?,&url,2*1024*1024,|_,_|{}).await?;
    let source:Vec<GitHubRelease>=serde_json::from_slice(&bytes).map_err(err)?;
    let has_more=source.len()==30;
    let mut releases:Vec<_>=source.into_iter().filter_map(|r|{
        let version=r.tag_name.strip_prefix('v')?;
        if r.draft||version_key(version).is_none(){return None}
        Some(ReleaseNote{version:version.into(),date:r.published_at.unwrap_or_default(),title:r.name.unwrap_or_default(),body:r.body.unwrap_or_default(),prerelease:r.prerelease})
    }).collect();
    releases.sort_by_key(|r|std::cmp::Reverse(version_key(&r.version)));
    Ok(History{releases,has_more})
}
#[tauri::command]
pub fn open_release(version:String)->Result<(),String>{
    if version_key(&version).is_none(){return Err("Invalid release version".into())}
    let url=format!("https://github.com/{REPO}/releases/tag/v{version}");
    #[cfg(windows)]
    let launcher=std::env::var_os("SystemRoot").map(PathBuf::from).ok_or("Missing Windows directory")?.join("explorer.exe");
    #[cfg(target_os="macos")]
    let launcher=PathBuf::from("/usr/bin/open");
    #[cfg(not(any(windows,target_os="macos")))]
    let launcher=PathBuf::from("xdg-open");
    std::process::Command::new(launcher).arg(url).spawn().map(|_|()).map_err(err)
}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
struct Progress{message:String,downloaded:u64,total:Option<u64>}
#[cfg(windows)]
fn ensure_file(p:&Path)->Result<(),String>{
    use std::os::windows::fs::MetadataExt;
    let m=handshake::retry_locked(||std::fs::symlink_metadata(p)).map_err(err)?;
    if !m.is_file()||m.file_attributes()&0x400!=0{return Err(format!("Not a normal file: {}",p.display()))}
    Ok(())
}
#[cfg(windows)]
fn ensure_dir(p:&Path)->Result<(),String>{
    use std::os::windows::fs::MetadataExt;
    let m=handshake::retry_locked(||std::fs::symlink_metadata(p)).map_err(err)?;
    if !m.is_dir()||m.file_attributes()&0x400!=0{return Err(format!("Not a normal directory: {}",p.display()))}
    Ok(())
}
#[cfg(windows)]
fn rename_no_replace(from:&Path,to:&Path)->std::io::Result<()>{
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let wide=|p:&Path|p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    // No REPLACE_EXISTING flag: never overwrite a path occupied by another
    // process, even after an existence check.
    let (from,to)=(wide(from),wide(to));
    handshake::retry_locked(||{
        if unsafe{MoveFileExW(from.as_ptr(),to.as_ptr(),8)}!=0{Ok(())}
        else{Err(std::io::Error::last_os_error())}
    })
}
#[cfg(not(windows))]
#[cfg(test)]
fn rename_no_replace(from:&Path,to:&Path)->std::io::Result<()>{
    if to.exists(){return Err(std::io::ErrorKind::AlreadyExists.into())}
    std::fs::rename(from,to)
}
#[cfg(any(windows,test))]
fn swap_files(target:&Path,new:&Path,backup:&Path,launch:impl FnOnce(&Path)->std::io::Result<()>)->Result<(),String>{
    rename_no_replace(target,backup).map_err(err)?;
    if let Err(e)=rename_no_replace(new,target){
        return match rename_no_replace(backup,target){
            Ok(())=>Err(format!("Could not replace executable; previous version restored: {e}")),
            Err(rollback)=>Err(format!("Update failed: {e}. Restore {} manually: {rollback}",backup.display()))
        }
    }
    if let Err(e)=launch(target){
        // The new copy has not launched. Preserve it instead of deleting any file.
        let rollback=rename_no_replace(target,new).and_then(|_|rename_no_replace(backup,target));
        return match rollback{Ok(())=>Err(format!("Could not restart; previous version restored: {e}")),Err(r)=>Err(format!("Could not restart: {e}. Previous version: {} ({r})",backup.display()))}
    }
    Ok(())
}
#[cfg(windows)]
struct PreparedUpdate {
    stage: PathBuf,
    child: std::process::Child,
    token: String,
    authorized: bool,
}
#[cfg(windows)]
impl PreparedUpdate {
    fn decline(self, reason:&str)->String {
        handshake::terminal(&self.stage,reason);
        format!("{reason} (attempt {})",self.stage.file_name().unwrap_or_default().to_string_lossy())
    }
    fn authorize(mut self)->Result<(),String> {
        let result=(||{
            if self.child.try_wait().map_err(err)?.is_some(){return Err("Update helper exited before the app could authorize restart.".into())}
            let _=handshake::log(&self.stage,"Parent verified helper readiness; authorizing shutdown.");
            handshake::publish_marker(&self.stage.join("proceed.txt"),&self.token).map_err(err)?;
            Ok::<_,String>(())
        })();
        match result {
            Ok(())=>{self.authorized=true;Ok(())},
            Err(e)=>Err(self.decline(&e)),
        }
    }
}
#[cfg(windows)]
impl Drop for PreparedUpdate {
    fn drop(&mut self){
        if !self.authorized {
            let _=self.child.kill();
            let _=self.child.wait();
            handshake::terminal(&self.stage,"Parent abandoned the update before authorizing the swap; app was not asked to exit.");
        }
    }
}
#[cfg(windows)]
fn stage_update(data:&Path,bytes:&[u8],signature:&str,version:&str)->Result<PreparedUpdate,String>{
    use std::{fs,io::Write};
    let exe=std::env::current_exe().map_err(err)?;
    let root=exe.parent().ok_or("Missing installation directory")?;
    if !exe.file_name().is_some_and(|n|n.eq_ignore_ascii_case("Shipwright.exe"))
        || data!=root.join("Shipwright-data"){return Err("Automatic update requires the normal Shipwright.exe portable layout. Use manual ZIP replacement.".into())}
    ensure_dir(root)?;ensure_dir(data)?;ensure_file(&exe)?;ensure_file(&root.join("portable"))?;
    // Retain even failed attempts, with their own durable log and outcome.
    let stage=tempfile::Builder::new().prefix("portable-update-").tempdir_in(data).map_err(err)?.keep();
    handshake::initialize_log(&stage).map_err(err)?;
    let result=(||{
        let _=handshake::log(&stage,&format!("Parent preparing verified portable release {version}."));
        let new=stage.join("new.exe");
        let mut file=fs::OpenOptions::new().write(true).create_new(true).open(&new).map_err(err)?;
        file.write_all(bytes).and_then(|_|file.sync_all()).map_err(err)?;drop(file);
        for (name,payload) in [("release.sig",signature),("version.txt",version)] {
            let mut file=fs::OpenOptions::new().write(true).create_new(true).open(stage.join(name)).map_err(err)?;
            file.write_all(payload.as_bytes()).and_then(|_|file.sync_all()).map_err(err)?;
        }
        let helper=stage.join("helper.exe");
        handshake::retry_locked(||fs::copy(&exe,&helper)).map_err(err)?;
        ensure_file(&helper)?;
        // Launch while the exact parent is still alive; no image changes until
        // helper validates the signed payload and acknowledges the live handle.
        let child=handshake::retry_locked(||crate::media::command(&helper.to_string_lossy())
            .current_dir(root).arg("--apply-portable-update").arg(std::process::id().to_string()).spawn())
            .map_err(|e|format!("Could not launch update helper: {e}"))?;
        let token=handshake::token(std::process::id(),child.id(),version);
        let mut prepared=PreparedUpdate{stage:stage.clone(),child,token,authorized:false};
        let _=handshake::log(&stage,"Helper launched; waiting for verified readiness.");
        if let Err(e)=handshake::wait_ready(&stage,&mut prepared.child,&prepared.token,handshake::READY_TIMEOUT) {
            // If the helper failed before ready, its per-attempt terminal
            // result may identify the actual preflight problem.
            let detail=bounded_read(&stage.join("attempt-result.txt"),16*1024).ok()
                .and_then(|bytes|String::from_utf8(bytes).ok());
            let reason=detail.map_or(e.clone(),|detail|format!("{e} {}",detail.chars().take(500).collect::<String>()));
            return Err(prepared.decline(&reason));
        }
        Ok(prepared)
    })();
    if let Err(e)=&result{handshake::terminal(&stage,&format!("Staging or handshake failed: {e}"));}
    result
}
#[tauri::command]
pub async fn install_portable_update(app:tauri::AppHandle,state:tauri::State<'_,crate::media::MediaState>,runner:tauri::State<'_,crate::encoding::Runner>,save:tauri::State<'_,crate::identity::SaveState>,version:String)->Result<(),String>{
    #[cfg(windows)]{
        use tauri::{Emitter,Manager};
        use tauri_plugin_updater::UpdaterExt;
        if !cfg!(target_arch="x86_64")||!state.portable{return Err("Only the Windows x64 portable edition uses this updater.".into())}
        if option_env!("SHIPWRIGHT_SIGNED")!=Some("1"){return Err("Unsigned development build; updating is disabled.".into())}
        let current=app.package_info().version.to_string();
        if version_key(&version).zip(version_key(&current)).is_none_or(|(v,c)|v<=c){return Err("Only a newer signed release can be installed.".into())}
        if ["running","cancelling","verifying"].contains(&runner.status()?.state.as_str()){return Err("An encode is running.".into())}
        let (_cancel,_guard)=save.begin()?;
        let offer=app.updater().map_err(err)?.check().await.map_err(err)?.ok_or("No newer update is available")?;
        if offer.version!=version{return Err("The release offer changed; check again before updating.".into())}
        let key=option_env!("SHIPWRIGHT_UPDATE_PUBKEY").ok_or("No release verification key configured")?;
        let name=portable_name(&version);let url=format!("https://github.com/{REPO}/releases/download/v{version}/{name}");
        let http=client()?;
        let signature=String::from_utf8(fetch(&http,&format!("{url}.sig"),16*1024,|_,_|{}).await?).map_err(err)?;
        let bytes=fetch(&http,&url,MAX_EXE,|downloaded,total|{let _=app.emit("portable-update-progress",Progress{message:"Downloading the signed portable EXE…".into(),downloaded,total});}).await?;
        verify_portable(&bytes,&signature,key,&version)?;
        if ["running","cancelling","verifying"].contains(&runner.status()?.state.as_str()){return Err("An encode started; update cancelled.".into())}
        let length=bytes.len() as u64;
        let _=app.emit("portable-update-progress",Progress{message:"Verified. Waiting for the update helper to be ready…".into(),downloaded:length,total:Some(length)});
        let data=state.data.clone();
        let prepared=tauri::async_runtime::spawn_blocking(move||stage_update(&data,&bytes,&signature,&version)).await.map_err(err)??;
        if ["running","cancelling","verifying"].contains(&runner.status()?.state.as_str()){
            return Err(prepared.decline("An encode started before restart; update cancelled."));
        }
        prepared.authorize()?;
        let _=app.emit("portable-update-progress",Progress{message:"Update helper ready. Restarting this portable installation…".into(),downloaded:length,total:Some(length)});
        app.exit(0);
        Ok(())
    }
    #[cfg(not(windows))]{let _=(app,state,runner,save,version);Err("Portable in-place updates currently support Windows x64.".into())}
}
#[cfg(windows)]
struct ParentProcess(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Drop for ParentProcess {
    fn drop(&mut self){unsafe{windows_sys::Win32::Foundation::CloseHandle(self.0);}}
}
#[cfg(windows)]
impl ParentProcess {
    fn open(pid:u32,target:&Path)->Result<Self,String>{
        use windows_sys::Win32::System::Threading::{OpenProcess,QueryFullProcessImageNameW,PROCESS_QUERY_LIMITED_INFORMATION};
        let handle=handshake::retry_locked(||{
            let handle=unsafe{OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|0x00100000,0,pid)};
            if handle.is_null(){Err(std::io::Error::last_os_error())}else{Ok(handle)}
        }).map_err(|e|format!("Could not open the live update parent: {e}"))?;
        let parent=Self(handle);
        if !parent.alive()?{return Err("Update parent exited before readiness could be verified.".into())}
        let path=handshake::retry_locked(||{
            let mut buf=vec![0u16;32768];let mut len=buf.len() as u32;
            if unsafe{QueryFullProcessImageNameW(parent.0,0,buf.as_mut_ptr(),&mut len)}==0{
                return Err(std::io::Error::last_os_error())
            }
            Ok(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        }).map_err(|e|format!("Could not identify the live update parent: {e}"))?;
        if handshake::retry_locked(||path.canonicalize()).map_err(err)?!=handshake::retry_locked(||target.canonicalize()).map_err(err)?{
            return Err("Update parent is not the intended Shipwright executable.".into())
        }
        if !parent.alive()?{return Err("Update parent exited before readiness could be verified.".into())}
        Ok(parent)
    }
    fn alive(&self)->Result<bool,String>{
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        match unsafe{WaitForSingleObject(self.0,0)}{
            0=>Ok(false),258=>Ok(true),_=>Err(format!("Could not observe the update parent: {}",std::io::Error::last_os_error()))
        }
    }
    fn wait_exit(&self)->Result<(),String>{
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        if unsafe{WaitForSingleObject(self.0,handshake::PARENT_EXIT_TIMEOUT.as_millis() as u32)}!=0{
            return Err("Previous Shipwright instance did not exit. No executable changed.".into())
        }
        Ok(())
    }
}
#[cfg(windows)]
fn bounded_read(path:&Path,limit:usize)->Result<Vec<u8>,String>{
    use std::{fs::OpenOptions,io::{self,Read},os::windows::fs::{MetadataExt,OpenOptionsExt}};
    handshake::retry_locked(||{
        // Open the final object itself: a reparse point must not be followed.
        let file=OpenOptions::new().read(true).custom_flags(0x00200000).open(path)?;
        let meta=file.metadata()?;
        if !meta.is_file()||meta.file_attributes()&0x400!=0||meta.len()>limit as u64{
            return Err(io::Error::new(io::ErrorKind::InvalidData,"Invalid staged update file or size"))
        }
        let mut bytes=Vec::new();
        file.take(limit as u64+1).read_to_end(&mut bytes)?;
        if bytes.len()>limit{return Err(io::Error::new(io::ErrorKind::InvalidData,"Staged update file is too large"))}
        Ok(bytes)
    }).map_err(err)
}
#[cfg(windows)]
fn validate_stage(stage:&Path,target:&Path,helper:&Path)->Result<String,String>{
    // Target still equals the copied previous executable. Verify before
    // readiness AND again immediately after the parent exits.
    if bounded_read(target,MAX_EXE)?!=bounded_read(helper,MAX_EXE)?{
        return Err("The installed executable changed while staging the update.".into())
    }
    let version=String::from_utf8(bounded_read(&stage.join("version.txt"),64)?).map_err(err)?;
    let old=option_env!("SHIPWRIGHT_VERSION").ok_or("Unknown helper version")?;
    if option_env!("SHIPWRIGHT_SIGNED")!=Some("1")||version_key(&version).zip(version_key(old)).is_none_or(|(v,c)|v<=c){
        return Err("Invalid staged version.".into())
    }
    let signature=String::from_utf8(bounded_read(&stage.join("release.sig"),16*1024)?).map_err(err)?;
    let bytes=bounded_read(&stage.join("new.exe"),MAX_EXE)?;
    verify_portable(&bytes,&signature,option_env!("SHIPWRIGHT_UPDATE_PUBKEY").ok_or("Missing release verification key")?,&version)?;
    Ok(version)
}
#[cfg(windows)]
fn launch_with_retry(path:&Path,root:&Path)->std::io::Result<()>{
    handshake::retry_locked(||std::process::Command::new(path).current_dir(root).spawn().map(|_|()))
}
#[cfg(windows)]
fn global_result(data:&Path,message:&str){
    use std::io::Write;
    // Best-effort atomic replace: the durable per-attempt result is separate.
    let _=(||{
        let mut file=tempfile::NamedTempFile::new_in(data)?;
        file.write_all(message.as_bytes())?;file.as_file().sync_all()?;
        file.persist(data.join("update-result.txt")).map_err(|e|e.error)?;
        Ok::<_,std::io::Error>(())
    })();
}
#[cfg(windows)]
fn apply_helper(pid:u32)->Result<(),String>{
    let helper=std::env::current_exe().map_err(err)?;
    let stage=helper.parent().ok_or("Missing staging folder")?;
    let data=stage.parent().ok_or("Missing data folder")?;
    let root=data.parent().ok_or("Missing install folder")?;
    if !helper.file_name().is_some_and(|n|n.eq_ignore_ascii_case("helper.exe"))
        || !stage.file_name().is_some_and(|n|n.to_string_lossy().starts_with("portable-update-"))
        || !data.file_name().is_some_and(|n|n.eq_ignore_ascii_case("Shipwright-data")) {return Err("Unexpected update helper path".into())}
    ensure_dir(root)?;ensure_dir(data)?;ensure_dir(stage)?;
    let target=root.join("Shipwright.exe");let new=stage.join("new.exe");let backup=stage.join("previous.exe");
    let stage_name=stage.file_name().unwrap_or_default().to_string_lossy();
    let success=format!("Installed signed portable update. Previous executable retained at {stage_name}/previous.exe");
    let mut authorized=false;
    let mut parent_exited=false;
    let result=(||{
        let _=handshake::log(stage,"Helper started. Validating live parent and staged update.");
        ensure_file(&root.join("portable"))?;ensure_file(&target)?;ensure_file(&helper)?;ensure_file(&new)?;
        ensure_file(&stage.join("version.txt"))?;ensure_file(&stage.join("release.sig"))?;
        let parent=ParentProcess::open(pid,&target)?;
        let version=validate_stage(stage,&target,&helper)?;
        if !parent.alive()?{return Err("Previous Shipwright exited before helper readiness.".into())}
        let token=handshake::token(pid,std::process::id(),&version);
        let _=handshake::log(stage,"Signed staged bytes and live parent verified; acknowledging readiness.");
        handshake::publish_marker(&stage.join("ready.txt"),&token).map_err(err)?;
        handshake::wait_proceed(stage,&token,handshake::PROCEED_TIMEOUT,||parent.alive())?;
        authorized=true;
        let _=handshake::log(stage,"Parent authorized shutdown; waiting on the original process handle.");
        parent.wait_exit()?;
        parent_exited=true;
        let _=handshake::log(stage,"Original process exited; revalidating before swap.");
        ensure_dir(root)?;ensure_dir(data)?;ensure_dir(stage)?;ensure_file(&root.join("portable"))?;
        if validate_stage(stage,&target,&helper)?!=version{return Err("Staged version changed after readiness.".into())}
        let _=handshake::log(stage,"Reverified signed bytes; attempting no-overwrite replacement.");
        swap_files(&target,&new,&backup,|p|{
            let _=handshake::log(stage,"New executable placed; launching.");
            global_result(data,&success);
            launch_with_retry(p,root)
        })?;
        Ok::<_,String>(())
    })();
    let mut message=match &result{
        Ok(())=>success,
        Err(e)=>format!("Portable update failed: {e}. Previous executable or backup remains in {stage_name}."),
    };
    // A pre-ready failure never closes or restarts the running app. After
    // authorized shutdown, restore/relaunch only an exact previous image.
    if authorized {global_result(data,&message);}
    if result.is_err()&&parent_exited {
        if bounded_read(&target,MAX_EXE).ok().is_some_and(|old|bounded_read(&helper,MAX_EXE).ok().as_ref()==Some(&old)){
            match launch_with_retry(&target,root){
                Ok(())=>message.push_str(" Previous Shipwright was restarted."),
                Err(e)=>message.push_str(&format!(" Could not restart previous Shipwright automatically: {e}. Launch it manually.")),
            }
        }
    }
    handshake::terminal(stage,&message);
    if authorized {global_result(data,&message);}
    result
}
pub fn run_helper_if_requested()->bool{
    #[cfg(windows)]{
        let args:Vec<_>=std::env::args().collect();
        if args.get(1).is_some_and(|s|s=="--apply-portable-update"){
            let result=args.get(2).and_then(|p|p.parse::<u32>().ok()).ok_or("Invalid update parent PID".to_owned()).and_then(apply_helper);
            if result.is_err(){std::process::exit(1)}
            return true
        }
    }
    false
}
#[tauri::command]
pub fn portable_update_result(state:tauri::State<'_,crate::media::MediaState>)->Option<String>{
    let path=state.data.join("update-result.txt");
    if std::fs::metadata(&path).ok()?.len()>16*1024{return None}
    std::fs::read_to_string(path).ok()
}
#[tauri::command]
pub fn portable_update_supported(state:tauri::State<'_,crate::media::MediaState>)->bool{cfg!(all(windows,target_arch="x86_64"))&&state.portable}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn portable_swap_preserves_previous_and_rolls_back(){
        let t=tempfile::tempdir().unwrap();let target=t.path().join("Shipwright.exe");let new=t.path().join("new.exe");let backup=t.path().join("previous.exe");
        std::fs::write(&target,b"old").unwrap();std::fs::write(&new,b"new").unwrap();
        assert!(swap_files(&target,&new,&backup,|_|Err(std::io::Error::other("launch failed"))).is_err());
        assert_eq!(std::fs::read(&target).unwrap(),b"old");assert_eq!(std::fs::read(&new).unwrap(),b"new");assert!(!backup.exists());
        std::fs::write(&backup,b"unrelated").unwrap();assert!(swap_files(&target,&new,&backup,|_|Ok(())).is_err());assert_eq!(std::fs::read(&backup).unwrap(),b"unrelated");std::fs::remove_file(&backup).unwrap();
        swap_files(&target,&new,&backup,|_|Ok(())).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(),b"new");assert_eq!(std::fs::read(&backup).unwrap(),b"old");
    }
    #[test]fn signed_portable_fixture_binds_version_type_and_bytes(){
        let key=include_str!("../tests/fixtures/portable-test.pub");
        let sig=include_str!("../tests/fixtures/portable-test.sig");
        let installer_sig=include_str!("../tests/fixtures/installer-test.sig");
        let bytes=b"MZShipwright portable-update fixture only\n";
        assert!(verify_portable(bytes,sig,key,"0.1.999").is_ok());
        assert!(verify_portable(bytes,installer_sig,key,"0.1.999").is_err());
        assert!(verify_portable(bytes,sig,key,"0.1.998").is_err());
        assert!(verify_portable(b"MZmodified",sig,key,"0.1.999").is_err());
    }
    #[cfg(windows)]
    #[test]fn waits_for_exact_process_handle(){
        let exe=std::env::current_exe().unwrap();
        let mut child=std::process::Command::new(&exe).args(["--exact","updates::tests::helper_wait_fixture"]).spawn().unwrap();
        let parent=ParentProcess::open(child.id(),&exe).unwrap();
        parent.wait_exit().unwrap();
        assert!(child.wait().unwrap().success());
    }
    #[cfg(windows)]
    #[test]fn helper_wait_fixture(){std::thread::sleep(Duration::from_secs(1))}
    #[test]fn reject_invalid_version_and_bad_signature(){
        assert_eq!(version_key("0.1.7"),Some([0,1,7]));assert!(version_key("../x").is_none());assert!(version_key("0.1.07").is_none());
        assert!(verify_portable(b"MZ","bogus","bogus","0.1.7").is_err());
    }
}
