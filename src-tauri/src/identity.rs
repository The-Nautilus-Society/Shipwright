//! Stable, local content references for every media file in a saved project.
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,fs::{self,File,Metadata},io::{self,Read},path::Path,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},time::{Instant,UNIX_EPOCH}};
use crate::project::Project;

#[derive(Clone,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct MediaIdentity{
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub sha256:Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub sha256_size:Option<u64>,
    // A decimal string retains full timestamp precision across JSON/JS.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub sha256_modified:Option<String>,
}
fn valid_hash(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn fingerprint(meta:&Metadata)->Result<(u64,String),String>{
    let time=meta.modified().map_err(|e|e.to_string())?;
    let nanos=match time.duration_since(UNIX_EPOCH){Ok(d)=>d.as_nanos().to_string(),Err(e)=>format!("-{}",e.duration().as_nanos())};
    Ok((meta.len(),nanos))
}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Progress{
    pub completed:usize,pub total:usize,pub file:String,pub bytes:u64,pub length:u64,
}
fn check_cancel(cancel:&AtomicBool)->Result<(),String>{if cancel.load(Ordering::Relaxed){Err("Project save cancelled. Previous save and source files were not changed.".into())}else{Ok(())}}
fn identify(path:&str,prior:&MediaIdentity,cancel:&AtomicBool,notify:&mut impl FnMut(u64,u64))->Result<MediaIdentity,String>{
    check_cancel(cancel)?;
    let old=prior.sha256.as_deref().filter(|s|valid_hash(s)).map(str::to_ascii_lowercase);
    let meta=match fs::metadata(path){
        Ok(m)=>m,
        Err(e) if e.kind()==io::ErrorKind::NotFound && old.is_some()=>{
            // The existing identity is useful precisely when a media path
            // has gone missing. Keep it for future relinking by hash.
            let mut retained=prior.clone(); retained.sha256=old; notify(0,0); return Ok(retained);
        },
        Err(e)=>return Err(format!("Cannot identify {}: {e}",Path::new(path).display()))
    };
    if !meta.is_file(){return Err(format!("Not a media file: {path}"))}
    let (size,modified)=fingerprint(&meta)?;
    if old.is_some()&&prior.sha256_size==Some(size)&&prior.sha256_modified.as_deref() == Some(modified.as_str()){
        // ponytail: cache the digest against metadata; a later Hydrus or
        // Argonaut relink must still verify the resolved bytes.
        notify(size,size);return Ok(MediaIdentity{sha256:old,sha256_size:Some(size),sha256_modified:Some(modified)})
    }
    let mut file=File::open(path).map_err(|e|e.to_string())?;
    if fingerprint(&file.metadata().map_err(|e|e.to_string())?)? != (size,modified.clone()){return Err("Media changed while being opened; retry after it has finished writing.".into())}
    let mut hasher=Sha256::new();let mut buffer=vec![0u8;1024*1024];let mut done=0u64;let mut last=Instant::now();notify(0,size);
    loop{
        check_cancel(cancel)?;
        let n=file.read(&mut buffer).map_err(|e|e.to_string())?;
        if n==0{break}
        hasher.update(&buffer[..n]);done+=n as u64;
        if last.elapsed()>=std::time::Duration::from_millis(250){notify(done,size);last=Instant::now()}
    }
    if done!=size||fingerprint(&fs::metadata(path).map_err(|e|e.to_string())?)? != (size,modified.clone()){return Err("Media changed while hashing; retry once it has finished writing.".into())}
    let hash=format!("{:x}",hasher.finalize());
    if old.as_ref().is_some_and(|known|known!=&hash){return Err(format!("Media no longer matches the saved SHA-256: {path}. Re-import the changed file instead of silently replacing its identity."))}
    notify(done,size);
    Ok(MediaIdentity{sha256:Some(hash),sha256_size:Some(size),sha256_modified:Some(modified)})
}
pub fn fill(project:&mut Project,cancel:&AtomicBool,mut progress:impl FnMut(Progress))->Result<(),String>{
    let mut paths:BTreeMap<String,MediaIdentity>=BTreeMap::new();
    for (path,identity) in project.clips.iter().flat_map(|c|std::iter::once((&c.path,&c.identity)).chain(c.subtitles.iter().map(|s|(&s.path,&s.identity)))).chain(project.tracks.cover_art.iter().map(|c|(&c.path,&c.identity))){
        let slot=paths.entry(path.clone()).or_default();
        if let (Some(a),Some(b))=(&slot.sha256,&identity.sha256){if !a.eq_ignore_ascii_case(b){return Err(format!("Conflicting saved hashes for {path}"))}}
        if identity.sha256.is_some(){*slot=identity.clone()}
    }
    let total=paths.len();
    for (index,(path,identity)) in paths.iter_mut().enumerate(){
        let name=Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut notify=|bytes,length|progress(Progress{completed:index,total,file:name.clone(),bytes,length});
        *identity=identify(path,identity,cancel,&mut notify)?;
    }
    check_cancel(cancel)?;
    for c in &mut project.clips{
        c.identity=paths[&c.path].clone();
        for s in &mut c.subtitles{s.identity=paths[&s.path].clone()}
    }
    if let Some(cover)=&mut project.tracks.cover_art{cover.identity=paths[&cover.path].clone();}
    progress(Progress{completed:total,total,file:String::new(),bytes:0,length:0});
    Ok(())
}
#[derive(Default)]
pub struct SaveState{ pub active:Arc<Mutex<Option<Arc<AtomicBool>>>> }
pub struct SaveGuard(pub Arc<Mutex<Option<Arc<AtomicBool>>>>);
impl Drop for SaveGuard{fn drop(&mut self){if let Ok(mut active)=self.0.lock(){*active=None}}}
impl SaveState{
    pub fn begin(&self)->Result<(Arc<AtomicBool>,SaveGuard),String>{
        let mut active=self.active.lock().map_err(|e|e.to_string())?;
        if active.is_some(){return Err("A project save is already running.".into())}
        let cancel=Arc::new(AtomicBool::new(false));*active=Some(cancel.clone());
        Ok((cancel,SaveGuard(self.active.clone())))
    }
    pub fn cancel(&self){if let Ok(active)=self.active.lock(){if let Some(cancel)=active.as_ref(){cancel.store(true,Ordering::Relaxed)}}}
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn hash_known_file_and_preserve_relink_identity(){
        let tmp=tempfile::tempdir().unwrap();let video=tmp.path().join("clip.mp4");let sub=tmp.path().join("clip.eng.srt");
        fs::write(&video,b"abc").unwrap();fs::write(&sub,b"caption").unwrap();
        let mut p:Project=serde_json::from_value(serde_json::json!({"version":1,"name":"test","clips":[{"path":video,"label":"clip","durationMs":1000,"repeats":2,"chapter":true,"streams":[],"subtitles":[{"path":sub,"language":"eng"}]}],"crf":20,"preset":"slow","crop":null})).unwrap();
        let cancel=AtomicBool::new(false);let mut seen=0;
        fill(&mut p,&cancel,|progress|seen=progress.completed).unwrap();
        assert_eq!(seen,2);
        assert_eq!(p.clips[0].identity.sha256.as_deref(),Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert_eq!(p.clips[0].subtitles[0].identity.sha256.as_ref().unwrap().len(),64);
        let json=serde_json::to_value(&p).unwrap();assert_eq!(json["clips"][0]["sha256"],"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(json["clips"][0]["subtitles"][0]["sha256"].is_string());
        fs::remove_file(&video).unwrap();fill(&mut p,&cancel,|_|{}).unwrap();
        fs::write(&video,b"different content").unwrap();assert!(fill(&mut p,&cancel,|_|{}).is_err());
        cancel.store(true,Ordering::Relaxed);assert!(fill(&mut p,&cancel,|_|{}).is_err());
    }
}
