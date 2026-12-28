import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getVersion } from "@tauri-apps/api/app";
import { open, save, ask } from "@tauri-apps/plugin-dialog";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import "./style.css";

type MediaIdentity = {sha256?:string;sha256Size?:number;sha256Modified?:string};
type Subtitle = {path:string;language:string} & MediaIdentity;
type Stream = {codecType:string;codecName:string;width?:number;height?:number;rFrameRate?:string;pixFmt?:string};
type Clip = {path:string;label:string;durationMs:number;repeats:number;chapter:boolean;streams:Stream[];subtitles:Subtitle[];warnings:string[]} & MediaIdentity;
type Crop = {width:number;height:number;x:number;y:number};
type Project = {version:number;name:string;clips:Clip[];crf:number;preset:string;crop:Crop|null};
type ExportJob = {directory:string;args:string[];durationMs:number;languages:string[]};
type ImportReport = {clips:Clip[];sourceDirectory:string;unmatchedSubtitles:string[]};
type JobStatus = {state:string;encodedMs:number;totalMs:number;directory:string;message:string};
const fresh=():Project=>({version:1,name:"Untitled project",clips:[],crf:20,preset:"slow",crop:null});
let project=fresh(), selected=-1, repetition=0, projectPath:string|null=null, dirty=false, drag=-1, menuIndex=-1, update:Update|null=null, portable=false, projectsDir="", timelinePlaying=false, pendingSeek=0, activeJob=false, exported=false;
let saving=false;
let observer:IntersectionObserver|null=null;
const thumbnails=new Map<string,string>();
const $=<T extends HTMLElement>(id:string)=>document.getElementById(id) as T;
const root=$<HTMLDivElement>("app");
root.innerHTML=`
<header><div class="brand"><span>⚓</span><div><h1>Shipwright</h1><small>Video Assembly &amp; Compression</small></div></div><div class="actions">
<button id="new">New</button><button id="import">Import folder</button><button id="open">Open project</button><button id="save">Save</button><button id="saveAs">Export project</button><button id="export" class="primary">Prepare encode</button></div></header>
<main><section class="workspace"><div class="sectionHead"><h2 id="projectTitle">Untitled project</h2><span id="summary">0 clips</span></div>
<div class="row wrap"><label class="field grow">Project name<input id="name"/></label><label class="field">Recent projects<select id="recent"><option value="">Choose…</option></select></label></div>
<details class="tools"><summary>Media tools</summary><label class="field">FFprobe executable<input id="ffprobe" placeholder="ffprobe (PATH)"/><button id="chooseProbe">Browse</button></label><label class="field">FFmpeg executable<input id="ffmpeg" placeholder="ffmpeg (PATH)"/><button id="chooseFfmpeg">Browse</button></label></details>
<div class="preview"><video id="video" controls preload="metadata"></video><div class="previewFooter"><span id="previewHint">Select a clip to preview the original file.</span><button id="proxy" hidden>Make local preview</button></div></div>
<div class="sectionHead"><h2>Timeline</h2><span id="runtime">00:00:00</span></div>
<div class="row timelineControls"><button id="playTimeline">▶ Play timeline</button><button id="repeatLoops">Set named loops ×2</button><input id="playhead" aria-label="Timeline position" type="range" min="0" max="1" value="0" step="100"><span id="position">00:00:00</span></div>
<p class="hint">Drag blocks into order; right-click to repeat or remove. Original media is not modified.</p><div id="timeline" class="timeline"></div>
<div id="list" class="list"></div></section><aside><h2>Selected clip</h2><div id="clipPanel">No clip selected.</div><hr><h2>Export settings</h2><label class="field">Quality (CRF)<input id="crf" type="number" min="0" max="51" value="20"></label><label class="field">Encoder preset<select id="preset"><option>fast</option><option>medium</option><option selected>slow</option><option>slower</option></select></label><p class="hint">HEVC Main10 · 60fps · source dimensions · AAC · MP4 · one final encode</p>
<details><summary>Crop black padding (optional)</summary><button id="cropDetect">Detect consistent borders</button><p id="cropHint" class="hint">Samples every clip before suggesting one consistent crop.</p><div class="grid"><label>Width<input id="cw" type="number" min="0" step="2"></label><label>Height<input id="ch" type="number" min="0" step="2"></label><label>X<input id="cx" type="number" min="0" step="2" value="0"></label><label>Y<input id="cy" type="number" min="0" step="2" value="0"></label></div><button id="cropApply">Apply crop</button> <button id="cropClear">Clear</button></details>
<hr><h2>Encode job</h2><div class="row wrap"><button id="encode" disabled class="primary">Start encode</button><button id="cancel" hidden>Cancel</button></div><progress id="encodeProgress" max="100" value="0" hidden></progress><pre id="status" role="status">Ready.</pre>
<hr><h2>Updates</h2><p id="version">Development</p><button id="check">Check for updates</button><button id="install" hidden>Install &amp; restart</button><pre id="changes"></pre></aside></main>
<dialog id="saveProgress"><div class="sectionHead"><h2>Saving project references</h2><button id="cancelSave">Cancel</button></div><p>Calculating SHA-256 for source files. Unchanged files use their stored hash. No videos are modified.</p><progress id="saveFileProgress" value="0" max="100"></progress><p id="saveProgressText" class="hint">Preparing…</p></dialog>
<div id="menu" class="menu" hidden><button id="loop">Repeat +1</button><button id="unloop">Repeat −1</button><button id="omit">Remove clip</button></div>`;
const fmt=(ms:number)=>{const s=Math.floor(Math.max(0,ms)/1000);return [Math.floor(s/3600),Math.floor(s/60)%60,s%60].map(n=>String(n).padStart(2,"0")).join(":")};
const ffmpeg=()=>$<HTMLInputElement>("ffmpeg").value;
const ffprobe=()=>$<HTMLInputElement>("ffprobe").value;
const video=()=>$<HTMLVideoElement>("video");
function duration(){return project.clips.reduce((sum,c)=>sum+c.durationMs*c.repeats,0)}
function startOf(i:number){return project.clips.slice(0,i).reduce((sum,c)=>sum+c.durationMs*c.repeats,0)}
function status(s:unknown){$("status").textContent=String(s)}
function change(){dirty=true;render()}
function resetPreview(){timelinePlaying=false;selected=-1;repetition=0;pendingSeek=0;video().pause();video().removeAttribute("src");video().load();$("proxy").hidden=true;$("previewHint").textContent="Select a clip to preview the original file.";position(0);}
function position(ms:number){$<HTMLInputElement>("playhead").value=String(Math.round(ms));$("position").textContent=fmt(ms)}
function seekTo(ms:number,play:boolean){
 if(!project.clips.length)return;
 let at=Math.max(0,Math.min(duration()-1,ms));
 for(let i=0;i<project.clips.length;i++){
  const c=project.clips[i],len=c.durationMs*c.repeats;
  if(at<len){const rep=Math.floor(at/c.durationMs),offset=(at%c.durationMs)/1000;choose(i,rep,offset,play);return}at-=len;
 }
}
function choose(i:number,rep=0,offset=0,play=false){
 if(i<0||i>=project.clips.length)return;
 const c=project.clips[i], v=video();
 const same=selected===i&&!!v.src&&v.readyState>0;
 selected=i;repetition=rep;pendingSeek=offset;
 $("proxy").hidden=true;$("previewHint").textContent=`${c.label} · loop ${rep+1}/${c.repeats}`;
 if(same){v.currentTime=offset;if(play)void v.play().catch(()=>{});else v.pause();}
 else{v.src=convertFileSrc(c.path);v.load();if(play)v.dataset.autoPlay="true";else delete v.dataset.autoPlay;}
 position(startOf(i)+rep*c.durationMs+offset*1000);render();
}
function move(from:number,to:number){
 if(from<0||to<0||from===to||from>=project.clips.length||to>=project.clips.length)return;
 const [c]=project.clips.splice(from,1);project.clips.splice(to,0,c);resetPreview();change();choose(to);
}
function button(label:string,callback:()=>void){const b=document.createElement("button");b.type="button";b.textContent=label;b.onclick=callback;return b}
function text(tag:string,value:string){const e=document.createElement(tag);e.textContent=value;return e}
function field(label:string,control:HTMLElement){const l=document.createElement("label");l.className="field";l.append(text("span",label),control);return l}
function thumbnail(c:Clip,img:HTMLImageElement){
 const cached=thumbnails.get(c.path);if(cached){img.src=cached;return;}
 void invoke<string>("clip_thumbnail",{path:c.path,durationMs:c.durationMs,ffmpeg:ffmpeg()}).then(path=>{
  const src=convertFileSrc(path);thumbnails.set(c.path,src);if(img.isConnected)img.src=src;
 }).catch(()=>{if(img.isConnected)img.hidden=true});
}
function render(){
 $("projectTitle").textContent=project.name+(dirty?" *":"");
 const total=duration();$("summary").textContent=`${project.clips.length} clips · ${fmt(total)}`;$("runtime").textContent=fmt(total);
 $<HTMLInputElement>("playhead").max=String(Math.max(total,1));
 $("playTimeline").textContent=timelinePlaying?"⏸ Pause timeline":"▶ Play timeline";
 const tl=$("timeline"),list=$("list"),scroll=tl.scrollLeft;
 observer?.disconnect();tl.replaceChildren();list.replaceChildren();
 observer=new IntersectionObserver(entries=>{for(const e of entries){if(e.isIntersecting){const img=e.target as HTMLImageElement;observer?.unobserve(img);const c=project.clips[Number(img.dataset.index)];if(c)thumbnail(c,img)}}},{root:tl,rootMargin:"120px"});
 project.clips.forEach((c,i)=>{
  const block=button("",()=>{timelinePlaying=false;choose(i)});block.className="block"+(selected===i?" selected":"");block.style.width=`${Math.max(112,Math.min(480,c.durationMs*c.repeats/1000*4))}px`;block.title=`${fmt(c.durationMs*c.repeats)}`;block.draggable=true;
  const img=document.createElement("img");img.alt="";img.className="thumb";img.dataset.index=String(i);img.loading="lazy";
  const name=text("span",c.label),info=text("small",`${fmt(c.durationMs)} ×${c.repeats}${c.chapter?" · chapter":""}`);
  block.append(img,name,info);
  block.ondragstart=e=>{drag=i;e.dataTransfer?.setData("text/plain",String(i));if(e.dataTransfer)e.dataTransfer.effectAllowed="move"};
  block.ondragend=()=>drag=-1;
  block.ondragover=e=>e.preventDefault();block.ondrop=e=>{e.preventDefault();move(drag,i);drag=-1};
  block.oncontextmenu=e=>{e.preventDefault();menuIndex=i;const menu=$("menu");menu.hidden=false;menu.style.left=Math.max(0,Math.min(e.clientX,window.innerWidth-160))+"px";menu.style.top=Math.max(0,Math.min(e.clientY,window.innerHeight-112))+"px"};
  tl.append(block);observer?.observe(img);
  const row=document.createElement("div");row.className="row"+(selected===i?" selected":"");
  row.append(button(String(i+1),()=>{timelinePlaying=false;choose(i)}),text("span",c.label),text("small",`${fmt(c.durationMs)} ×${c.repeats} · ${c.subtitles.map(s=>s.language).join(", ")||"no subtitles"}`),button("↑",()=>move(i,i-1)),button("↓",()=>move(i,i+1)));list.append(row);
 });tl.scrollLeft=scroll;
 const pane=$("clipPanel");pane.replaceChildren();const c=project.clips[selected];
 if(!c){pane.textContent="No clip selected.";return}
 pane.append(text("p",c.path));
 const identity=document.createElement("details");identity.append(text("summary","Media identity"),text("p",c.sha256?"SHA-256: "+c.sha256:"SHA-256 will be calculated on first save."));pane.append(identity);
 const v=c.streams.find(s=>s.codecType==="video");if(v)pane.append(text("small",`${v.width??"?"}×${v.height??"?"} · ${v.codecName} · ${v.rFrameRate??"unknown"} fps · ${v.pixFmt??""}`));
 const label=document.createElement("input");label.value=c.label;label.onchange=()=>{c.label=label.value;change()};pane.append(field("Clip label / chapter name",label));
 const count=document.createElement("input");count.type="number";count.min="1";count.max="100";count.value=String(c.repeats);count.onchange=()=>{c.repeats=Math.min(100,Math.max(1,Math.floor(Number(count.value)||1)));repetition=Math.min(repetition,c.repeats-1);change()};pane.append(field("Repeat count",count));
 const chapter=document.createElement("input");chapter.type="checkbox";chapter.checked=c.chapter;chapter.onchange=()=>{c.chapter=chapter.checked;change()};pane.append(field("Create chapter",chapter));
 c.warnings.forEach(w=>pane.append(text("p",w)));
 pane.append(text("h3","Soft subtitles"));
 c.subtitles.forEach((s,i)=>{const row=document.createElement("div");row.className="row";const lang=document.createElement("input");lang.value=s.language;lang.maxLength=3;lang.className="language";lang.onchange=()=>{s.language=lang.value.toLowerCase();change()};row.append(lang,text("small",s.path.split(/[\\/]/).at(-1)??s.path),button("Remove",()=>{c.subtitles.splice(i,1);change()}));pane.append(row)});
 pane.append(button("Add subtitle…",()=>void run(async()=>{const p=await open({filters:[{name:"SubRip",extensions:["srt"]}]});if(typeof p==="string"){const match=p.match(/\.(eng|en|chn|chi|zho|zh|jpn|ja)\.srt$/i);const code=match?.[1].toLowerCase()??"und";c.subtitles.push({path:p,language:({en:"eng",chn:"zho",chi:"zho",zh:"zho",ja:"jpn"} as Record<string,string>)[code]??code});change()}})));
}
async function run(fn:()=>Promise<void>){try{await fn()}catch(e){status(e)}}
function recent(){try{return JSON.parse(localStorage.getItem("recent")??"[]") as string[]}catch{return []}}
function refreshRecent(){const select=$<HTMLSelectElement>("recent");select.replaceChildren(new Option("Choose…",""));for(const path of recent())select.append(new Option(path.split(/[\\/]/).at(-1)??path,path))}
function remember(path:string){localStorage.setItem("recent",JSON.stringify([path,...recent().filter(p=>p!==path)].slice(0,15)));refreshRecent();}
function syncFields(){$<HTMLInputElement>("name").value=project.name;$<HTMLInputElement>("crf").value=String(project.crf);$<HTMLSelectElement>("preset").value=project.preset;setCropFields(project.crop);}
function setCropFields(c:Crop|null){for(const [id,key] of [["cw","width"],["ch","height"],["cx","x"],["cy","y"]] as const)$<HTMLInputElement>(id).value=c?String(c[key]):key==="width"||key==="height"?"":"0"}
async function saveProject(saveAs=false){let path=saveAs?null:projectPath;
 if(!path){const safe=project.name.replace(/[<>:"/\\|?*]/g,"_")||"project";const sep=projectsDir.includes("\\")?"\\":"/";const p=await save({defaultPath:(projectsDir?projectsDir+sep:"")+safe+".shipwright.json",filters:[{name:"Shipwright project",extensions:["json"]}]});if(!p)return false;path=p.endsWith(".shipwright.json")?p:p+".shipwright.json"}
 if(saving)return false;
 saving=true;const modal=$<HTMLDialogElement>("saveProgress");$<HTMLButtonElement>("cancelSave").disabled=false;$<HTMLProgressElement>("saveFileProgress").value=0;$("saveProgressText").textContent="Preparing…";modal.showModal();
 try {project=await invoke<Project>("save_project",{path,project});projectPath=path;dirty=false;remember(path);render();status("Project saved with SHA-256 media references: "+path);return true;}
 finally{saving=false;modal.close();}

}
async function canDiscard(){return !dirty||await ask("Discard unsaved project changes?")}
async function load(path:string){if(!await canDiscard())return;const p=await invoke<Project>("load_project",{path});project=p;projectPath=path;dirty=false;resetPreview();thumbnails.clear();syncFields();remember(path);render();status("Project opened.")}
$("new").onclick=()=>void run(async()=>{if(!await canDiscard())return;project=fresh();projectPath=null;dirty=false;resetPreview();thumbnails.clear();syncFields();render();status("New project.")});
$("import").onclick=()=>void run(async()=>{const path=await open({directory:true});if(typeof path!=="string")return;
 const b=$<HTMLButtonElement>("import");b.disabled=true;status("Inspecting media and subtitles…");
 try{const report=await invoke<ImportReport>("import_clips",{path,ffprobe:ffprobe()});const collator=new Intl.Collator(undefined,{numeric:true,sensitivity:"base"});const order=(c:Clip)=>/^op(?:_|$)/i.test(c.label)?-1:/^end\d*/i.test(c.label)?1:0;
 const clips=report.clips.filter(c=>!project.clips.some(existing=>existing.path===c.path)).sort((a,b)=>order(a)-order(b)||collator.compare(a.label,b.label));project.clips.push(...clips);if(project.name==="Untitled project")project.name=path.split(/[\\/]/).at(-1)??project.name;syncFields();change();status(`Imported ${clips.length} clips from ${report.sourceDirectory}. Review order before export.${report.unmatchedSubtitles.length?"\nUnmatched subtitles (review or attach manually):\n"+report.unmatchedSubtitles.map(p=>p.split(/[\\/]/).at(-1)).join("\n"):""}`)}finally{b.disabled=false}});
for(const [fieldId,buttonId] of [["ffprobe","chooseProbe"],["ffmpeg","chooseFfmpeg"]] as const){
 const f=$<HTMLInputElement>(fieldId);f.value=localStorage.getItem(fieldId)??"";f.onchange=()=>localStorage.setItem(fieldId,f.value);
 $(buttonId).onclick=()=>void run(async()=>{const p=await open();if(typeof p==="string"){f.value=p;localStorage.setItem(fieldId,p);if(fieldId==="ffprobe"&&!ffmpeg()){const target=p.replace(/ffprobe(\.exe)?$/i,"ffmpeg$1");if(target!==p){$<HTMLInputElement>("ffmpeg").value=target;localStorage.setItem("ffmpeg",target)}}}});
}
const saveProgress=$<HTMLDialogElement>("saveProgress");
async function cancelSave(){if(!saving)return;$<HTMLButtonElement>("cancelSave").disabled=true;$("saveProgressText").textContent="Cancelling…";await invoke("cancel_project_save")}
$("cancelSave").onclick=()=>void run(cancelSave);
saveProgress.oncancel=e=>{if(saving){e.preventDefault();void run(cancelSave)}};
void listen<{completed:number;total:number;file:string;bytes:number;length:number}>("project-save-progress",({payload:p})=>{
 if(!saving)return;
 $<HTMLProgressElement>("saveFileProgress").value=p.length?Math.round(p.bytes*100/p.length):(p.total&&p.completed===p.total?100:0);
 $("saveProgressText").textContent=`${p.completed}/${p.total} media files · ${p.file||"Finishing…"}${p.length?` · ${(p.bytes/1048576).toFixed(1)}/${(p.length/1048576).toFixed(1)} MiB`:""}`;
});
$("save").onclick=()=>void run(async()=>{await saveProject()});
$("saveAs").onclick=()=>void run(async()=>{await saveProject(true)});
$("open").onclick=()=>void run(async()=>{const p=await open({filters:[{name:"Shipwright project",extensions:["json"]}]});if(typeof p==="string")await load(p)});
$<HTMLSelectElement>("recent").onchange=e=>{const path=(e.target as HTMLSelectElement).value;if(path)void run(()=>load(path))};
$("repeatLoops").onclick=()=>void run(async()=>{const loops=project.clips.filter(c=>/loop/i.test(c.label));if(!loops.length){status("No named loop clips found.");return}if(await ask(`Set ${loops.length} clips with 'loop' in their filename to two repetitions?`)){for(const c of loops)c.repeats=2;change()}});
$("export").onclick=()=>void run(async()=>{if(activeJob)throw Error("An encode is running");const directory=await open({directory:true});if(typeof directory!=="string")return;const b=$<HTMLButtonElement>("export");b.disabled=true;status("Validating clip metadata and preparing the job…");try{const job=await invoke<ExportJob>("export_job",{project,directory,ffprobe:ffprobe()});exported=true;$<HTMLButtonElement>("encode").disabled=false;status(`Prepared ${job.directory}\nDuration: ${fmt(job.durationMs)}\nSubtitles: ${job.languages.join(", ")||"none"}\nStart here or run run.ps1 independently. No source modified.`)}finally{b.disabled=false}});
$("encode").onclick=()=>void run(async()=>{if(!exported||activeJob)return;if(!await ask("Start the HEVC encode? FFmpeg may use substantial CPU and disk space."))return;await invoke("start_encode",{ffmpeg:ffmpeg(),ffprobe:ffprobe()});exported=false;activeJob=true;$<HTMLButtonElement>("encode").disabled=true;$("cancel").hidden=false;$("encodeProgress").hidden=false;pollJob()});
$("cancel").onclick=()=>void run(async()=>{if(await ask("Cancel this encode? The partial output will be kept for review."))await invoke("cancel_encode")});
async function pollJob(){try{const s=await invoke<JobStatus>("encode_status");$<HTMLProgressElement>("encodeProgress").value=s.totalMs?Math.round(s.encodedMs*100/s.totalMs):0;status(`${s.state} · ${fmt(s.encodedMs)}/${fmt(s.totalMs)}\n${s.message}\n${s.directory}`);activeJob=["running","cancelling","verifying"].includes(s.state);$("cancel").hidden=s.state!=="running";if(activeJob)setTimeout(pollJob,750)}catch(e){status(e);setTimeout(pollJob,2000)}}
$<HTMLInputElement>("name").onchange=e=>{project.name=(e.target as HTMLInputElement).value;change()};
$<HTMLInputElement>("crf").onchange=e=>{project.crf=Math.min(51,Math.max(0,Math.floor(Number((e.target as HTMLInputElement).value)||0)));change()};
$<HTMLSelectElement>("preset").onchange=e=>{project.preset=(e.target as HTMLSelectElement).value;change()};
$("cropDetect").onclick=()=>void run(async()=>{const b=$<HTMLButtonElement>("cropDetect");b.disabled=true;$("cropHint").textContent="Checking two samples per clip…";try{const r=await invoke<{crop:Crop|null;samples:number;message:string}>("detect_crop",{project,ffmpeg:ffmpeg()});$("cropHint").textContent=`${r.message} (${r.samples} samples)`;if(r.crop)setCropFields(r.crop)}finally{b.disabled=false}});
$("cropApply").onclick=()=>{const n=(id:string)=>Number($<HTMLInputElement>(id).value);project.crop={width:n("cw"),height:n("ch"),x:n("cx"),y:n("cy")};change();$("cropHint").textContent="Crop selected; export validates it against every source frame."};
$("cropClear").onclick=()=>{project.crop=null;setCropFields(null);change()};
function menuAction(action:(index:number)=>void){if(menuIndex>=0)action(menuIndex);menuIndex=-1;$("menu").hidden=true}
$("loop").onclick=()=>menuAction(i=>{const c=project.clips[i];c.repeats=Math.min(100,c.repeats+1);change()});
$("unloop").onclick=()=>menuAction(i=>{const c=project.clips[i];c.repeats=Math.max(1,c.repeats-1);change()});
$("omit").onclick=()=>menuAction(i=>{project.clips.splice(i,1);resetPreview();change()});
document.addEventListener("pointerdown",e=>{if(!$("menu").contains(e.target as Node))$("menu").hidden=true});document.addEventListener("keydown",e=>{if(e.key==="Escape")$("menu").hidden=true});
$("timeline").onscroll=()=>{$("menu").hidden=true};
$("playTimeline").onclick=()=>{if(timelinePlaying){timelinePlaying=false;video().pause();render();return}if(!project.clips.length)return;timelinePlaying=true;seekTo(Number($<HTMLInputElement>("playhead").value),true)};
$<HTMLInputElement>("playhead").onchange=e=>seekTo(Number((e.target as HTMLInputElement).value),timelinePlaying);
video().onloadedmetadata=()=>{const v=video();v.currentTime=Math.min(pendingSeek,Math.max(0,v.duration-.01));if(v.dataset.autoPlay){delete v.dataset.autoPlay;void v.play().catch(()=>{})}};
video().ontimeupdate=()=>{if(selected>=0){const c=project.clips[selected];if(c)position(startOf(selected)+repetition*c.durationMs+Math.min(c.durationMs,video().currentTime*1000))}};
video().onended=()=>{if(!timelinePlaying||selected<0)return;const c=project.clips[selected];if(repetition+1<c.repeats)choose(selected,repetition+1,0,true);else if(selected+1<project.clips.length)choose(selected+1,0,0,true);else{timelinePlaying=false;position(duration());render()}};
video().onerror=()=>{if(selected<0)return;timelinePlaying=false;$("previewHint").textContent="Original decoder unavailable. Create a local low-resolution preview; source kept intact.";$("proxy").hidden=false;$("playTimeline").textContent="▶ Play timeline"};
$("proxy").onclick=()=>void run(async()=>{const i=selected,c=project.clips[i];if(!c)return;const b=$<HTMLButtonElement>("proxy");b.disabled=true;$("previewHint").textContent="Preparing a temporary local preview…";try{const proxy=await invoke<string>("clip_proxy",{path:c.path,durationMs:c.durationMs,ffmpeg:ffmpeg()});if(selected===i&&project.clips[i]===c){pendingSeek=0;video().src=convertFileSrc(proxy);video().load();$("previewHint").textContent="Local preview (720p maximum). Final render uses the original.";b.hidden=true}}finally{b.disabled=false}});
void getCurrentWindow().onCloseRequested(async e=>{if(saving){e.preventDefault();return}if(activeJob){e.preventDefault();status("An encode is running. Cancel it or let it finish before closing.");return}if(dirty){e.preventDefault();if(await ask("Discard unsaved project changes?")){dirty=false;await getCurrentWindow().close()}}});
void run(async()=>{const version=await getVersion();const channel=await invoke<string>("release_channel");const signed=await invoke<boolean>("signing_enabled");portable=await invoke<boolean>("portable_mode");projectsDir=await invoke<string>("project_directory");$("version").textContent=`${version} · ${channel}${portable?" · portable":""}`;$<HTMLButtonElement>("check").disabled=!signed;if(!signed)$("changes").textContent="Unsigned development build. Updates are disabled.";else if(portable)$("changes").textContent="Portable edition: replace only the executable from a verified ZIP. Installer updates are disabled."});
$("check").onclick=()=>void run(async()=>{try{update=await check();$("changes").textContent=update?`Version ${update.version}\n${update.body??""}`:"Up to date.";$("install").hidden=!update||portable;if(update&&portable)$("changes").textContent+="\nDownload the signed portable ZIP from the release page."}catch(e){$("changes").textContent=`Update check unavailable. Private GitHub releases require authorized distribution.\n${e}`}});
$("install").onclick=()=>void run(async()=>{if(!update||portable||activeJob)return;if(dirty&&!await saveProject())return;if(!await ask(`Install signed version ${update.version} and restart?`))return;await update.downloadAndInstall(e=>{if(e.event==="Started")status("Downloading update…");if(e.event==="Finished")status("Verified download; installing…")});await relaunch()});
syncFields();refreshRecent();render();
