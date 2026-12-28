mod project;
mod media;
mod encoding;
mod identity;
use project::{Project, ExportJob};
use std::{fs, path::Path};
use tauri::{AppHandle, Emitter, Manager, State};
use media::MediaState;

fn approve(app: &AppHandle, path: &Path) -> Result<(), String> {
    app.asset_protocol_scope().allow_file(path).map_err(|e| e.to_string())
}
#[tauri::command]
async fn import_clips(app: AppHandle, path: String, ffprobe: String) -> Result<project::ImportReport, String> {
    let report = tauri::async_runtime::spawn_blocking(move || project::import_dir(Path::new(&path), &ffprobe)).await.map_err(|e| e.to_string())??;
    for clip in &report.clips { approve(&app, Path::new(&clip.path))?; }
    Ok(report)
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
    for clip in &p.clips { if Path::new(&clip.path).is_file() { approve(&app, Path::new(&clip.path))?; } }
    Ok(p)
}
#[tauri::command]
async fn export_job(runner:State<'_,encoding::Runner>,project: Project, directory: String, ffprobe: String) -> Result<ExportJob, String> {
    let job=tauri::async_runtime::spawn_blocking(move || project::export(&project, Path::new(&directory), &ffprobe)).await.map_err(|e| e.to_string())??;
    runner.remember(job.clone())?;
    Ok(job)
}
#[tauri::command]
fn start_encode(runner:State<'_,encoding::Runner>,ffmpeg:String,ffprobe:String)->Result<(),String>{runner.start(&ffmpeg,&ffprobe)}
#[tauri::command]
fn cancel_encode(runner:State<'_,encoding::Runner>)->Result<(),String>{runner.cancel()}
#[tauri::command]
fn encode_status(runner:State<'_,encoding::Runner>)->Result<encoding::JobStatus,String>{runner.status()}
#[tauri::command]
async fn clip_thumbnail(app:AppHandle, state:State<'_,MediaState>, path:String, duration_ms:u64, ffmpeg:String)->Result<String,String>{
    let dir=state.data.join("cache/thumbs"); let lock=state.thumbnails.clone();
    let thumb=tauri::async_runtime::spawn_blocking(move||{
        let _guard=lock.lock().map_err(|e|e.to_string())?;
        media::thumbnail(Path::new(&path),duration_ms,&dir,&ffmpeg)
    }).await.map_err(|e|e.to_string())??;
    approve(&app,&thumb)?; Ok(thumb.to_string_lossy().into_owned())
}
#[tauri::command]
async fn clip_proxy(app:AppHandle,state:State<'_,MediaState>,path:String,duration_ms:u64,ffmpeg:String)->Result<String,String>{
    let dir=state.previews.path().to_path_buf();
    let proxy=tauri::async_runtime::spawn_blocking(move||media::proxy(Path::new(&path),duration_ms,&dir,&ffmpeg)).await.map_err(|e|e.to_string())??;
    approve(&app,&proxy)?; Ok(proxy.to_string_lossy().into_owned())
}
#[tauri::command]
async fn detect_crop(project:Project,ffmpeg:String)->Result<media::CropResult,String>{
    tauri::async_runtime::spawn_blocking(move||media::detect(&project,&ffmpeg)).await.map_err(|e|e.to_string())?
}
#[tauri::command]
fn portable_mode(state:State<'_,MediaState>)->bool{state.portable}
#[tauri::command]
fn project_directory(state:State<'_,MediaState>)->String{state.data.join("projects").to_string_lossy().into_owned()}
#[tauri::command]
fn release_channel() -> &'static str { option_env!("SHIPWRIGHT_CHANNEL").unwrap_or("development") }
#[tauri::command]
fn signing_enabled() -> bool { option_env!("SHIPWRIGHT_SIGNED") == Some("1") }
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default().manage(encoding::Runner::default()).manage(identity::SaveState::default())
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
        .invoke_handler(tauri::generate_handler![import_clips, save_project, cancel_project_save, load_project, export_job, clip_thumbnail, clip_proxy, detect_crop, portable_mode, project_directory, release_channel, signing_enabled, start_encode, cancel_encode, encode_status])
        .run(tauri::generate_context!()).expect("Shipwright failed to start");
}
