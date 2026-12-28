mod project;
mod media;
mod encoding;
mod samples;
mod encoders;
mod identity;
mod tools;
mod updates;
#[cfg(any(windows,test))] mod update_handshake;
use project::{Project, ExportJob};
use std::{fs, path::{Path,PathBuf}};
use tauri::{AppHandle, Emitter, Manager, State};
use media::MediaState;

fn approve(app: &AppHandle, path: &Path) -> Result<(), String> {
    app.asset_protocol_scope().allow_file(path).map_err(|e| e.to_string())
}
#[tauri::command]
async fn import_clips(app: AppHandle, state:State<'_,MediaState>, paths: Vec<String>, ffprobe: String) -> Result<project::ImportReport, String> {
    let ffprobe=tools::resolve(&state.data,&ffprobe);
    let report = tauri::async_runtime::spawn_blocking(move || {
        let paths:Vec<PathBuf>=paths.into_iter().map(PathBuf::from).collect();
        if paths.len()==1 && paths[0].is_dir(){project::import_dir(&paths[0],&ffprobe)}
        else{project::import_files(paths,&ffprobe)}
    }).await.map_err(|e| e.to_string())??;
    for clip in &report.clips { approve(&app, Path::new(&clip.path))?; for sub in &clip.subtitles {approve(&app,Path::new(&sub.path))?;} }
    Ok(report)
}
#[derive(serde::Serialize)]
#[serde(rename_all="camelCase")]
struct ToolStatus { ffmpeg:String, ffprobe:String, ffmpeg_ok:bool, ffprobe_ok:bool, can_download:bool }
fn tool_path(data:&Path, requested:&str, other:&str, name:&str)->(String,bool){
    let binary=if cfg!(windows){format!("{name}.exe")}else{name.into()};
    let mut candidates=Vec::new();
    if !requested.trim().is_empty(){candidates.push(tools::resolve(data,&tools::relative_setting(data,requested.trim())));}
    else{
        if let Some(dir)=Path::new(&tools::resolve(data,other)).parent().filter(|p|p.is_absolute()){candidates.push(dir.join(&binary).to_string_lossy().into_owned());}
        let managed=tools::managed_bin(data).join(&binary);if managed.is_file(){candidates.push(managed.to_string_lossy().into_owned());}
        if let Ok(exe)=std::env::current_exe(){if let Some(dir)=exe.parent(){
            for sub in ["","bin","tools"]{let p=dir.join(sub).join(&binary);if p.is_file(){candidates.push(p.to_string_lossy().into_owned());}}
        }}
        candidates.push(binary);
    }
    for candidate in &candidates{
        if encoders::tool_works(candidate){return (tools::relative_setting(data,candidate),true);}
    }
    (requested.to_owned(),false)
}
#[tauri::command]
async fn check_tools(state:State<'_,MediaState>,ffmpeg:String,ffprobe:String)->Result<ToolStatus,String>{
    let data=state.data.clone();
    tauri::async_runtime::spawn_blocking(move||{
        let (ffmpeg,ffmpeg_ok)=tool_path(&data,&ffmpeg,&ffprobe,"ffmpeg");
        let (ffprobe,ffprobe_ok)=tool_path(&data,&ffprobe,&ffmpeg,"ffprobe");
        ToolStatus{ffmpeg,ffprobe,ffmpeg_ok,ffprobe_ok,can_download:tools::supported()}
    }).await.map_err(|e|e.to_string())
}
#[tauri::command]
async fn download_media_tools(app:AppHandle,state:State<'_,MediaState>)->Result<ToolStatus,String>{
    let data=state.data.clone();
    tauri::async_runtime::spawn_blocking(move||{
        let bin=tools::install(&data,|message|{let _=app.emit("media-tools-progress",message);})?;
        Ok(ToolStatus{ffmpeg:tools::relative_setting(&data,&bin.join("ffmpeg.exe").to_string_lossy()),ffprobe:tools::relative_setting(&data,&bin.join("ffprobe.exe").to_string_lossy()),ffmpeg_ok:true,ffprobe_ok:true,can_download:tools::supported()})
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn save_project(app:AppHandle,state:State<'_,identity::SaveState>,path:String,mut project:Project)->Result<Project,String>{
    project.validate()?;
    if !path.ends_with(".shipwright.json"){return Err("Choose a .shipwright.json project file".into())}
    let (cancel,guard)=state.begin()?;
    tauri::async_runtime::spawn_blocking(move||{
        let _guard=guard;
        identity::fill(&mut project,&cancel,|progress|{let _=app.emit("project-save-progress",progress);})?;
        let p=Path::new(&path);
        let dir=p.parent().ok_or("Missing destination directory")?;
        let temp=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
        fs::write(temp.path(),serde_json::to_vec_pretty(&project).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        if cancel.load(std::sync::atomic::Ordering::Relaxed){return Err("Project save cancelled".into())}
        temp.persist(p).map_err(|e|e.to_string())?;
        Ok(project)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
fn cancel_project_save(state:State<'_,identity::SaveState>){state.cancel()}
#[tauri::command]
fn load_project(app: AppHandle, path: String) -> Result<Project, String> {
    let p: Project = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    p.validate()?;
    for clip in &p.clips { if Path::new(&clip.path).is_file() { approve(&app, Path::new(&clip.path))?; } for sub in &clip.subtitles {if Path::new(&sub.path).is_file(){approve(&app,Path::new(&sub.path))?;}} }
    if let Some(cover)=&p.tracks.cover_art{if Path::new(&cover.path).is_file(){approve(&app,Path::new(&cover.path))?;}}
    Ok(p)
}
#[tauri::command]
async fn select_cover_art(app:AppHandle,state:State<'_,MediaState>,path:String,ffmpeg:String,ffprobe:String)->Result<project::CoverArt,String>{
    let ffmpeg=tools::resolve(&state.data,&ffmpeg);
    let ffprobe=tools::resolve(&state.data,&ffprobe);
    let cover=tauri::async_runtime::spawn_blocking(move||{
        let cover=project::CoverArt{path,identity:Default::default()};
        let dir=tempfile::tempdir().map_err(|e|e.to_string())?;
        project::stage_cover(&cover,dir.path(),&ffmpeg,&ffprobe)?;
        Ok::<_,String>(cover)
    }).await.map_err(|e|e.to_string())??;
    approve(&app,Path::new(&cover.path))?;
    Ok(cover)
}
#[tauri::command]
async fn preview_subtitles(app:AppHandle,project:Project,language:String)->Result<Vec<project::Cue>,String>{
    if !project.clips.iter().flat_map(|clip|&clip.subtitles).filter(|sub|sub.language==language).all(|sub|app.asset_protocol_scope().is_allowed(Path::new(&sub.path))){return Err("Subtitle is not in an approved project or file selection.".into())}
    tauri::async_runtime::spawn_blocking(move||project::timeline_subtitles(&project,Some(&language)).map(|mut all|all.remove(&language).unwrap_or_default())).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn detect_encoders(state:State<'_,MediaState>,cache:State<'_,encoders::EncoderCache>,ffmpeg:String,ffprobe:String,output_fps:project::FrameRate,force:bool)->Result<Vec<encoders::EncoderCapability>,String>{
    let ffmpeg=tools::resolve(&state.data,&ffmpeg);
    let ffprobe=tools::resolve(&state.data,&ffprobe);
    let cache=cache.inner().clone();
    tauri::async_runtime::spawn_blocking(move||cache.detect(&ffmpeg,&ffprobe,output_fps,force)).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn export_job(runner:State<'_,encoding::Runner>,state:State<'_,MediaState>,cache:State<'_,encoders::EncoderCache>,project: Project, directory: String, ffmpeg:String,ffprobe: String) -> Result<ExportJob, String> {
    let ffmpeg=tools::resolve(&state.data,&ffmpeg);
    let ffprobe=tools::resolve(&state.data,&ffprobe);
    let cache=cache.inner().clone();
    let (job,ffmpeg,ffprobe)=tauri::async_runtime::spawn_blocking(move ||{
        project.validate()?;
        cache.require(project.encoder.selected,&ffmpeg,&ffprobe,project.resolved_output_fps()?)?;
        let job=project::export(&project,Path::new(&directory),&ffmpeg,&ffprobe)?;
        Ok::<_,String>((job,ffmpeg,ffprobe))
    }).await.map_err(|e|e.to_string())??;
    runner.remember(job.clone(),&ffmpeg,&ffprobe)?;
    Ok(job)
}
#[tauri::command]
async fn start_sample(app:AppHandle,state:State<'_,MediaState>,cache:State<'_,encoders::EncoderCache>,project:Project,start_ms:u64,length_ms:u64,selected_clip:Option<usize>,ffmpeg:String,ffprobe:String)->Result<samples::SampleJob,String>{
    for clip in &project.clips{
        for path in std::iter::once(&clip.path).chain(clip.subtitles.iter().map(|s|&s.path)){
            if !app.asset_protocol_scope().is_allowed(Path::new(path)){return Err("Sample source is not in an approved project or file selection.".into())}
        }
    }
    let ffmpeg=tools::resolve(&state.data,&ffmpeg);let ffprobe=tools::resolve(&state.data,&ffprobe);
    let app=app.clone();let cache=cache.inner().clone();let dir=state.previews.path().to_path_buf();let lock=state.samples.clone();
    tauri::async_runtime::spawn_blocking(move||{
        let _guard=lock.lock().map_err(|e|e.to_string())?;
        samples::start(&app.state::<encoding::Runner>(),&cache,&project,&dir,&ffmpeg,&ffprobe,start_ms,length_ms,selected_clip)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn sample_result(app:AppHandle,state:State<'_,MediaState>,directory:String,ffmpeg:String,ffprobe:String)->Result<samples::SampleMedia,String>{
    let ffmpeg=tools::resolve(&state.data,&ffmpeg);let ffprobe=tools::resolve(&state.data,&ffprobe);
    let dir=state.previews.path().to_path_buf();let lock=state.samples.clone();let handle=app.clone();
    let result=tauri::async_runtime::spawn_blocking(move||{
        let _guard=lock.lock().map_err(|e|e.to_string())?;
        samples::result(&handle.state::<encoding::Runner>(),&dir,&ffmpeg,&ffprobe,Path::new(&directory))
    }).await.map_err(|e|e.to_string())??;
    approve(&app,Path::new(&result.video))?;
    if let Some(frame)=&result.frame{approve(&app,Path::new(frame))?;}
    Ok(result)
}
#[tauri::command]
async fn clear_samples(app:AppHandle,state:State<'_,MediaState>)->Result<(),String>{
    let dir=state.previews.path().to_path_buf();let lock=state.samples.clone();
    tauri::async_runtime::spawn_blocking(move||{
        let _guard=lock.lock().map_err(|e|e.to_string())?;
        samples::clear(&app.state::<encoding::Runner>(),&dir)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
fn start_encode(runner:State<'_,encoding::Runner>,state:State<'_,MediaState>,ffmpeg:String,ffprobe:String)->Result<(),String>{runner.start(&tools::resolve(&state.data,&ffmpeg),&tools::resolve(&state.data,&ffprobe))}
#[tauri::command]
fn cancel_encode(runner:State<'_,encoding::Runner>)->Result<(),String>{runner.cancel()}
#[tauri::command]
fn encode_status(runner:State<'_,encoding::Runner>)->Result<encoding::JobStatus,String>{runner.status()}
#[tauri::command]
async fn clip_thumbnail(app:AppHandle, state:State<'_,MediaState>, path:String, duration_ms:u64, ffmpeg:String)->Result<String,String>{
    let ffmpeg=tools::resolve(&state.data,&ffmpeg);
    let dir=state.data.join("cache/thumbs"); let lock=state.thumbnails.clone();
    let thumb=tauri::async_runtime::spawn_blocking(move||{
        let _guard=lock.lock().map_err(|e|e.to_string())?;
        media::thumbnail(Path::new(&path),duration_ms,&dir,&ffmpeg)
    }).await.map_err(|e|e.to_string())??;
    approve(&app,&thumb)?; Ok(thumb.to_string_lossy().into_owned())
}
#[tauri::command]
async fn clip_proxy(app:AppHandle,state:State<'_,MediaState>,path:String,duration_ms:u64,ffmpeg:String)->Result<String,String>{
    let ffmpeg=tools::resolve(&state.data,&ffmpeg);
    let dir=state.previews.path().to_path_buf();
    let proxy=tauri::async_runtime::spawn_blocking(move||media::proxy(Path::new(&path),duration_ms,&dir,&ffmpeg)).await.map_err(|e|e.to_string())??;
    approve(&app,&proxy)?; Ok(proxy.to_string_lossy().into_owned())
}
#[tauri::command]
async fn detect_crop(state:State<'_,MediaState>,project:Project,ffmpeg:String)->Result<media::CropResult,String>{
    let ffmpeg=tools::resolve(&state.data,&ffmpeg);
    tauri::async_runtime::spawn_blocking(move||media::detect(&project,&ffmpeg)).await.map_err(|e|e.to_string())?
}
#[tauri::command]
fn portable_mode(state:State<'_,MediaState>)->bool{state.portable}
#[tauri::command]
fn project_directory(state:State<'_,MediaState>)->String{state.data.join("projects").to_string_lossy().into_owned()}
#[tauri::command]
fn list_projects(state:State<'_,MediaState>)->Result<Vec<String>,String>{
    saved_projects(&state.data.join("projects"))
}
fn saved_projects(dir:&Path)->Result<Vec<String>,String>{
    let mut projects=Vec::new();
    for entry in fs::read_dir(dir).map_err(|e|e.to_string())?{
        let entry=entry.map_err(|e|e.to_string())?;
        if entry.file_type().map_err(|e|e.to_string())?.is_file()&&entry.file_name().to_string_lossy().ends_with(".shipwright.json"){
            let modified=entry.metadata().and_then(|m|m.modified()).ok();
            projects.push((modified,entry.path().to_string_lossy().into_owned()));
        }
    }
    projects.sort_by(|a,b|b.cmp(a));
    Ok(projects.into_iter().map(|(_,path)|path).collect())
}
#[test]
fn lists_only_saved_project_files(){
    let tmp=tempfile::tempdir().unwrap();
    let p=tmp.path().join("test.shipwright.json");
    fs::write(&p,b"{}").unwrap();
    fs::write(tmp.path().join("other.json"),b"{}").unwrap();
    fs::create_dir(tmp.path().join("not-a-file.shipwright.json")).unwrap();
    assert_eq!(saved_projects(tmp.path()).unwrap(),vec![p.to_string_lossy().into_owned()]);
}
#[tauri::command]
fn release_channel() -> &'static str { option_env!("SHIPWRIGHT_CHANNEL").unwrap_or("development") }
#[tauri::command]
fn signing_enabled() -> bool { option_env!("SHIPWRIGHT_SIGNED") == Some("1") }
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if updates::run_helper_if_requested(){return}
    tauri::Builder::default().manage(encoding::Runner::default()).manage(encoders::EncoderCache::default()).manage(identity::SaveState::default())
        .plugin(tauri_plugin_dialog::init()).plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app|{
            let portable=media::portable_dir();
            let data=match &portable{Some(dir)=>dir.clone(),None=>app.path().app_data_dir()?};
            app.manage(media::init(data.clone(),portable.is_some())?);
            let mut window=tauri::WebviewWindowBuilder::from_config(app.handle(),&app.config().app.windows[0])?;
            if portable.is_some(){window=window.data_directory(data.join("webview"));}
            window.build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![updates::release_history, updates::open_release, updates::install_portable_update, updates::portable_update_result, updates::portable_update_supported, import_clips, check_tools, detect_encoders, download_media_tools, save_project, cancel_project_save, load_project, select_cover_art, preview_subtitles, export_job, clip_thumbnail, clip_proxy, detect_crop, portable_mode, project_directory, list_projects, start_sample, sample_result, clear_samples, release_channel, signing_enabled, start_encode, cancel_encode, encode_status])
        .run(tauri::generate_context!()).expect("Shipwright failed to start");
}
