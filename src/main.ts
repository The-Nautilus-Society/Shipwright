import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getVersion } from "@tauri-apps/api/app";
import { open, save, ask } from "@tauri-apps/plugin-dialog";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import "./style.css";

type Subtitle = {path:string;language:string};
type Clip = {path:string;label:string;durationMs:number;repeats:number;chapter:boolean;streams:unknown[];subtitles:Subtitle[];warnings:string[]};
type Project = {version:number;name:string;clips:Clip[];crf:number;preset:string;crop:null|{width:number;height:number;x:number;y:number}};
type ExportJob = {directory:string;args:string[];durationMs:number;languages:string[]};
let project:Project={version:1,name:"Untitled project",clips:[],crf:20,preset:"slow",crop:null};
let selected=-1, projectPath:string|null=null, dirty=false, drag=-1, update:Update|null=null;
const $=<T extends HTMLElement>(id:string)=>document.getElementById(id) as T;
const root=$<HTMLDivElement>("app");
root.innerHTML=`<header><div class="brand"><span>⚓</span><div><h1>Shipwright</h1><small>Video Assembly &amp; Compression</small></div></div><div class="actions">
<button id="import">Import folder</button><button id="open">Open project</button><button id="save">Save project</button><button id="export" class="primary">Export FFmpeg job</button></div></header>
<main><section class="workspace"><div class="sectionHead"><h2 id="projectTitle">Untitled project</h2><span id="summary">0 clips</span></div><label class="field">Project name<input id="name"/></label><label class="field">FFprobe executable<input id="ffprobe" placeholder="ffprobe (PATH)"/><button id="chooseProbe">Browse</button></label>
<div class="preview"><video id="video" controls preload="metadata"></video><div id="previewHint">Select a clip to preview the original file.</div></div>
<div class="sectionHead"><h2>Timeline</h2><span id="runtime"></span></div><p class="hint">Drag blocks into order; right-click to repeat. Timeline duration includes all repeats.</p><div id="timeline" class="timeline"></div>
<div id="list" class="list"></div></section><aside><h2>Selected clip</h2><div id="clipPanel">No clip selected.</div><hr><h2>Export settings</h2><label class="field">Quality (CRF)<input id="crf" type="number" min="0" max="51" value="20"></label><label class="field">Encoder preset<select id="preset"><option>fast</option><option>medium</option><option selected>slow</option><option>slower</option></select></label><p class="hint">HEVC Main10 · 60fps · source dimensions · AAC · MP4. One final encode.</p>
<details><summary>Crop black padding (optional)</summary><div class="grid"><label>Width<input id="cw" type="number" min="0" step="2"></label><label>Height<input id="ch" type="number" min="0" step="2"></label><label>X<input id="cx" type="number" min="0" step="2" value="0"></label><label>Y<input id="cy" type="number" min="0" step="2" value="0"></label></div><button id="cropApply">Apply crop</button> <button id="cropClear">Clear</button></details>
<hr><h2>Updates</h2><p id="version">Development</p><button id="check">Check for updates</button><button id="install" hidden>Install &amp; restart</button><pre id="changes"></pre><hr><h2>Job output</h2><pre id="status" role="status">Ready.</pre></aside></main>
<div id="menu" class="menu" hidden><button id="loop">Repeat +1</button><button id="unloop">Repeat −1</button><button id="omit">Remove clip</button></div>`;
const fmt=(ms:number)=>{const s=Math.floor(ms/1000);return [Math.floor(s/3600),Math.floor(s/60)%60,s%60].map(n=>String(n).padStart(2,"0")).join(":")};
function status(s:unknown){$("status").textContent=String(s);}
function change(){dirty=true;render();}
function move(from:number,to:number){if(from<0||to<0||from===to||from>=project.clips.length||to>=project.clips.length)return;const [c]=project.clips.splice(from,1);project.clips.splice(to,0,c);selected=to;change();}
function choose(i:number){selected=i;const v=$<HTMLVideoElement>("video");v.src=convertFileSrc(project.clips[i].path);$("previewHint").textContent=project.clips[i].label;render();}
function button(label:string,callback:()=>void){const b=document.createElement("button");b.type="button";b.textContent=label;b.onclick=callback;return b;}
function text(tag:string,value:string){const e=document.createElement(tag);e.textContent=value;return e;}
function field(label:string,control:HTMLElement){const l=document.createElement("label");l.className="field";l.append(text("span",label),control);return l;}
function render(){
 $("projectTitle").textContent=project.name+(dirty?" *":"");
 const duration=project.clips.reduce((s,c)=>s+c.durationMs*c.repeats,0);
 $("summary").textContent=`${project.clips.length} clips · ${fmt(duration)}`;
 $("runtime").textContent=fmt(duration);
 const tl=$("timeline"), list=$("list");tl.replaceChildren();list.replaceChildren();
 project.clips.forEach((c,i)=>{
  const block=button(`${c.label} ×${c.repeats}`,()=>choose(i));block.className="block"+(selected===i?" selected":"");block.style.width=`${Math.max(100,c.durationMs*c.repeats/1000*4)}px`;block.title=`${fmt(c.durationMs*c.repeats)}`;block.draggable=true;
  block.ondragstart=()=>{drag=i};block.ondragover=e=>e.preventDefault();block.ondrop=e=>{e.preventDefault();move(drag,i);drag=-1};
  block.oncontextmenu=e=>{e.preventDefault();selected=i;render();const menu=$("menu");menu.hidden=false;menu.style.left=Math.min(e.clientX,window.innerWidth-160)+"px";menu.style.top=Math.min(e.clientY,window.innerHeight-112)+"px"};
  tl.append(block);
  const row=document.createElement("div");row.className="row"+(selected===i?" selected":"");row.append(button(String(i+1),()=>choose(i)),text("span",c.label),text("small",`${fmt(c.durationMs)} ×${c.repeats} · ${c.subtitles.map(s=>s.language).join(", ")||"no subtitles"}`),button("↑",()=>move(i,i-1)),button("↓",()=>move(i,i+1)));list.append(row);
 });
 const pane=$("clipPanel");pane.replaceChildren();const c=project.clips[selected];
 if(!c){pane.textContent="No clip selected.";return}
 pane.append(text("p",c.path));
 const label=document.createElement("input");label.value=c.label;label.onchange=()=>{c.label=label.value;change()};pane.append(field("Clip label / chapter name",label));
 const count=document.createElement("input");count.type="number";count.min="1";count.max="100";count.value=String(c.repeats);count.onchange=()=>{c.repeats=Math.min(100,Math.max(1,Math.floor(Number(count.value)||1)));change()};pane.append(field("Repeat count",count));
 const chapter=document.createElement("input");chapter.type="checkbox";chapter.checked=c.chapter;chapter.onchange=()=>{c.chapter=chapter.checked;change()};pane.append(field("Create chapter",chapter));
 c.warnings.forEach(w=>pane.append(text("p",w)));
 pane.append(text("h3","Soft subtitles"));
 c.subtitles.forEach((s,i)=>{const row=document.createElement("div");row.className="row";const lang=document.createElement("input");lang.value=s.language;lang.maxLength=3;lang.onchange=()=>{s.language=lang.value.toLowerCase();change()};row.append(lang,text("small",s.path.split(/[\\/]/).at(-1)??s.path),button("Remove",()=>{c.subtitles.splice(i,1);change()}));pane.append(row)});
 pane.append(button("Add subtitle…",()=>void run(async()=>{const p=await open({filters:[{name:"SubRip",extensions:["srt"]}]});if(typeof p==="string"){c.subtitles.push({path:p,language:"und"});change()}})));
}
async function run(fn:()=>Promise<void>){try{await fn()}catch(e){status(e)}}
async function saveProject(){if(!projectPath){const p=await save({defaultPath:project.name+".shipwright.json",filters:[{name:"Shipwright project",extensions:["json"]}]});if(!p)return false;projectPath=p.endsWith(".shipwright.json")?p:p+".shipwright.json"}await invoke("save_project",{path:projectPath,project});dirty=false;render();status("Project saved.");return true;}
$("import").onclick=()=>void run(async()=>{const path=await open({directory:true});if(typeof path!=="string")return;status("Inspecting clips using FFprobe…");const clips=await invoke<Clip[]>("import_clips",{path,ffprobe:$<HTMLInputElement>("ffprobe").value});const collator=new Intl.Collator(undefined,{numeric:true,sensitivity:"base"});const order=(c:Clip)=>/^op(?:_|$)/i.test(c.label)?-1:/^end\d*/i.test(c.label)?1:0;clips.sort((a,b)=>order(a)-order(b)||collator.compare(a.label,b.label));project.clips.push(...clips);if(project.name==="Untitled project")project.name=path.split(/[\\/]/).at(-1)??project.name;$<HTMLInputElement>("name").value=project.name;change();status(`Imported ${clips.length} clips. Review numerical/branch order before export.`)});
$("chooseProbe").onclick=()=>void run(async()=>{const p=await open();if(typeof p==="string"){$<HTMLInputElement>("ffprobe").value=p;localStorage.setItem("ffprobe",p)}});
$<HTMLInputElement>("ffprobe").value=localStorage.getItem("ffprobe")??"";
$<HTMLInputElement>("ffprobe").onchange=e=>localStorage.setItem("ffprobe",(e.target as HTMLInputElement).value);
$("save").onclick=()=>void run(async()=>{await saveProject()});
$("open").onclick=()=>void run(async()=>{if(dirty&&!await ask("Discard unsaved changes?"))return;const p=await open({filters:[{name:"Shipwright project",extensions:["json"]}]});if(typeof p!=="string")return;project=await invoke<Project>("load_project",{path:p});projectPath=p;dirty=false;selected=-1;$<HTMLInputElement>("name").value=project.name;$<HTMLInputElement>("crf").value=String(project.crf);$<HTMLSelectElement>("preset").value=project.preset;$<HTMLVideoElement>("video").removeAttribute("src");render();status("Project opened.")});
$("export").onclick=()=>void run(async()=>{const directory=await open({directory:true});if(typeof directory!=="string")return;const job=await invoke<ExportJob>("export_job",{project,directory,ffprobe:$<HTMLInputElement>("ffprobe").value});status(`Exported FFmpeg job: ${job.directory}\nDuration: ${fmt(job.durationMs)}\nSubtitles: ${job.languages.join(", ")||"none"}\nRun run.ps1 with FFmpeg on PATH. No source modified.`)});
$<HTMLInputElement>("name").value=project.name;
$<HTMLInputElement>("name").onchange=e=>{project.name=(e.target as HTMLInputElement).value;change()};
$<HTMLInputElement>("crf").onchange=e=>{project.crf=Math.min(51,Math.max(0,Math.floor(Number((e.target as HTMLInputElement).value)||0)));change()};
$<HTMLSelectElement>("preset").onchange=e=>{project.preset=(e.target as HTMLSelectElement).value;change()};
$("cropApply").onclick=()=>{const n=(id:string)=>Number($<HTMLInputElement>(id).value);project.crop={width:n("cw"),height:n("ch"),x:n("cx"),y:n("cy")};change()};
$("cropClear").onclick=()=>{project.crop=null;change()};
$("loop").onclick=()=>{const c=project.clips[selected];if(c){c.repeats=Math.min(100,c.repeats+1);change()}$("menu").hidden=true};
$("unloop").onclick=()=>{const c=project.clips[selected];if(c){c.repeats=Math.max(1,c.repeats-1);change()}$("menu").hidden=true};
$("omit").onclick=()=>{if(selected>=0){project.clips.splice(selected,1);selected=-1;change()}$("menu").hidden=true};
document.addEventListener("pointerdown",e=>{if(!$("menu").contains(e.target as Node))$("menu").hidden=true});
$<HTMLVideoElement>("video").onerror=()=>{$("previewHint").textContent="This system's video decoder does not support the source. A proxy or external player may be needed. No conversion was made."};
void getCurrentWindow().onCloseRequested(async e=>{if(dirty){e.preventDefault();if(await ask("Discard unsaved project changes?")){dirty=false;await getCurrentWindow().close()}}});
void run(async()=>{const version=await getVersion();const channel=await invoke<string>("release_channel");const signed=await invoke<boolean>("signing_enabled");$("version").textContent=`${version} · ${channel}`;$<HTMLButtonElement>("check").disabled=!signed;if(!signed)$("changes").textContent="Unsigned development build. Updates are disabled."});
$("check").onclick=()=>void run(async()=>{update=await check();$("changes").textContent=update?`Version ${update.version}\n${update.body??""}`:"Up to date.";$("install").hidden=!update});
$("install").onclick=()=>void run(async()=>{if(!update)return;if(dirty&&!await saveProject())return;if(!await ask(`Install signed version ${update.version} and restart?`))return;await update.downloadAndInstall(e=>{if(e.event==="Started")status("Downloading update…");if(e.event==="Finished")status("Verified download; installing…")});await relaunch()});
render();
