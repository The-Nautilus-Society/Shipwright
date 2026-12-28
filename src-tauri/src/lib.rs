mod project;
use project::{Clip, Project, ExportJob};
use std::{fs, path::Path};
use tauri::{AppHandle, Manager};

fn approve(app: &AppHandle, path: &Path) -> Result<(), String> {
    app.asset_protocol_scope().allow_file(path).map_err(|e| e.to_string())
}
#[tauri::command]
async fn import_clips(app: AppHandle, path: String, ffprobe: String) -> Result<Vec<Clip>, String> {
    let clips = tauri::async_runtime::spawn_blocking(move || project::import_dir(Path::new(&path), &ffprobe)).await.map_err(|e| e.to_string())??;
    for clip in &clips { approve(&app, Path::new(&clip.path))?; }
    Ok(clips)
}
#[tauri::command]
fn save_project(path: String, project: Project) -> Result<(), String> {
    project.validate()?;
    let p = Path::new(&path);
    if !path.ends_with(".shipwright.json") { return Err("Choose a .shipwright.json project file".into()); }
    let dir = p.parent().ok_or("Missing destination directory")?;
    let temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    fs::write(temp.path(), serde_json::to_vec_pretty(&project).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    temp.persist(p).map_err(|e| e.to_string())?;
    Ok(())
}
#[tauri::command]
fn load_project(app: AppHandle, path: String) -> Result<Project, String> {
    let p: Project = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    p.validate()?;
    for clip in &p.clips { if Path::new(&clip.path).is_file() { approve(&app, Path::new(&clip.path))?; } }
    Ok(p)
}
#[tauri::command]
async fn export_job(project: Project, directory: String, ffprobe: String) -> Result<ExportJob, String> {
    tauri::async_runtime::spawn_blocking(move || project::export(&project, Path::new(&directory), &ffprobe)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
fn release_channel() -> &'static str { option_env!("SHIPWRIGHT_CHANNEL").unwrap_or("development") }
#[tauri::command]
fn signing_enabled() -> bool { option_env!("SHIPWRIGHT_SIGNED") == Some("1") }
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init()).plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![import_clips, save_project, load_project, export_job, release_channel, signing_enabled])
        .run(tauri::generate_context!()).expect("Shipwright failed to start");
}
