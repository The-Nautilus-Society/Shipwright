import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getVersion } from "@tauri-apps/api/app";
import { open, save, ask } from "@tauri-apps/plugin-dialog";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import "./style.css";
import releaseHistory from "./releaseHistory.json";
import { findLoopGroups, repeatLoopGroups, resetLoops } from "./loopGroups";
import { freshEncoder, encoderControls, encoderPresetLabel, type EncoderKind, type EncoderSettings, type EncoderCapability } from "./encoders";

type MediaIdentity = {sha256?:string;sha256Size?:number;sha256Modified?:string};
type Subtitle = {path:string;language:string} & MediaIdentity;
type Stream = {codecType:string;codecName:string;width?:number;height?:number;rFrameRate?:string;pixFmt?:string};
type Clip = {path:string;label:string;durationMs:number;trimStartMs?:number;trimEndMs?:number|null;repeats:number;groupRepeatCopy?:boolean;chapter:boolean;streams:Stream[];subtitles:Subtitle[];warnings:string[]} & MediaIdentity;
type Crop = {width:number;height:number;x:number;y:number};
type SubtitleBurnIn={language:string;fontFamily:string;fontSize:number;color:string};
type TrackMetadata = {videoLanguage:string;audioLanguage:string;videoTitle:string;hardSubtitleLanguage:string;subtitleLanguages:Record<string,string>;burnIn:SubtitleBurnIn};
type Project = {version:number;name:string;clips:Clip[];crf:number;preset:string;crop:Crop|null;previewMuted:boolean;tracks:TrackMetadata;encoder:EncoderSettings};
type ExportJob = {directory:string;args:string[];durationMs:number;languages:string[]};
type ImportReport = {clips:Clip[];sourceDirectory:string;unmatchedSubtitles:string[];errors:string[]};
type ToolStatus = {ffmpeg:string;ffprobe:string;ffmpegOk:boolean;ffprobeOk:boolean;canDownload:boolean};
type JobStatus = {state:string;encodedMs:number;totalMs:number;directory:string;message:string;elapsedMs:number;etaMs:number|null;outputBytes:number|null;projectedBytes:number|null};
const freshBurnIn=():SubtitleBurnIn=>({language:"",fontFamily:"Arial",fontSize:20,color:"#ffffff"});
const freshTracks=():TrackMetadata=>({videoLanguage:"",audioLanguage:"",videoTitle:"",hardSubtitleLanguage:"",subtitleLanguages:{},burnIn:freshBurnIn()});
const fresh=():Project=>({version:1,name:"Untitled project",clips:[],crf:20,preset:"slow",crop:null,previewMuted:true,tracks:freshTracks(),encoder:freshEncoder()});
let savedProjects:string[]=[];
let project=fresh(), selected=-1, repetition=0, projectPath:string|null=null, dirty=false, menuIndex=-1, update:Update|null=null, portable=false, projectsDir="", timelinePlaying=false, pendingSeek=0, activeJob=false, exported=false;
let scrubbing=false;
let saving=false, downloadingTools=false, closing=false, preparing=false, updating=false, checking=false;
let signedBuild=false, installedVersion="0.0.0", installedChannel="development", portableUpdater=false, historyPage=0, historyMore=false, historyLoading=false;
type ReleaseNote={version:string;date:string;title:string;body:string;prerelease:boolean};
let releases:ReleaseNote[]=[...releaseHistory];
let observer:IntersectionObserver|null=null;
const thumbnails=new Map<string,string>();
const pendingThumbs=new Map<string,Promise<string>>();
let gridView=localStorage.getItem("orderView")==="grid";
let boardFilter="", batchSelection=new Set<Clip>(), selectionAnchor:Clip|null=null;
const $=<T extends HTMLElement>(id:string)=>document.getElementById(id) as T;
const root=$<HTMLDivElement>("app");
root.innerHTML=`
<header><div class="brand"><span>⚓</span><div><h1>Shipwright</h1><small>Video Assembly &amp; Compression <button id="buildBadge" class="buildBadge" title="Left-click: changelog · Right-click: check for updates">dev</button></small></div></div><div class="actions">
<button id="new">New</button><button id="import">Import folder</button><button id="importFiles">Import files</button><button id="open">Open project</button><button id="save">Save</button><button id="saveAs">Export project</button><button id="encodeSettings">Encode settings</button><button id="export" class="primary">Prepare encode</button><button id="settings">Settings</button></div></header>
<main id="main"><section class="workspace" id="workspace"><div class="sectionHead"><h2 id="projectTitle">Untitled project</h2><span id="summary">0 clips</span></div>
<div class="row wrap"><label class="field grow">Project name<input id="name"/></label><label class="field">Saved &amp; recent projects<select id="recent"><option value="">Choose…</option></select></label></div>
<div class="row wrap"><span id="toolState" class="hint">Checking media tools…</span><button id="configureTools" hidden>Configure media tools</button></div>
<details id="projectMedia" class="tools"><summary id="mediaSummary">Project media overview</summary><div id="mediaGroups"></div></details>
<div id="importStatus" class="importStatus" role="status">Import a folder, select files, or drop videos here.</div>
<div class="preview" id="preview"><div id="previewStage" class="previewStage"><video id="video" muted preload="metadata" aria-label="Clip preview"></video><div id="previewCaption" class="previewCaption" hidden></div><button id="exitFullscreen" class="exitFullscreen" title="Exit fullscreen (Escape)" hidden>Exit fullscreen</button></div><div class="previewFooter"><span id="previewHint">Select a clip to preview the original file.</span><button id="proxy" hidden>Make local preview</button><label class="previewSubtitleControl">Subtitles <select id="previewSubtitle" aria-label="Preview subtitle language" aria-describedby="previewSubtitleStatus"><option value="off">Off</option></select></label><button id="mutePreview" aria-pressed="true">Unmute</button><button id="fullscreenPreview" title="Toggle fullscreen preview">Fullscreen</button></div><span id="previewSubtitleStatus" class="subtitleStatus" role="status" hidden></span></div>
<div id="previewResize" class="splitter horizontal" role="separator" tabindex="0" aria-label="Resize video preview height" aria-orientation="horizontal" aria-controls="preview"></div>
<div class="row timelineControls" role="group" aria-labelledby="timelineTitle"><h2 id="timelineTitle">Timeline</h2><button id="playTimeline">▶ Play timeline</button><button id="repeatLoops">Set named loops ×2</button><button id="repeatGroups" title="Repeat consecutive A/B/C camera-angle sets in order">Repeat angle groups ×2</button><button id="resetLoops" title="Reset individual repeats and remove generated group copies">Reset loops</button><span class="timeReadout" aria-label="Elapsed and total timeline duration"><span id="position">00:00:00</span> / <span id="totalTime">00:00:00</span></span><button id="clipDetails" disabled>Clip details</button></div>
<div class="timelineScale"><div class="mergedScrubber"><div id="chapterTrack" class="chapterTrack" aria-hidden="true"></div><input id="playhead" aria-label="Merged timeline position" aria-describedby="timelineLegend" type="range" min="0" max="1" value="0" step="1"></div><p id="timelineLegend" class="hint compactHint">Highlighted sections: chapters · thin dividers: loop repeats</p></div>
<div id="timeline" class="timeline"></div><p class="hint compactHint">Drag to reorder · Right-click for repeat, rename and chapter options.</p>
<section class="jobPanel"><div class="sectionHead"><h2>Encode job</h2><div class="row wrap"><button id="encode" disabled class="primary">Start encode</button><button id="cancel" hidden>Cancel</button></div></div><progress id="encodeProgress" max="100" value="0" hidden></progress><pre id="status" role="status">Ready.</pre>
</section></section><div id="boardResize" class="splitter vertical" role="separator" tabindex="0" aria-label="Resize clip order width" aria-orientation="vertical" aria-controls="board"></div><aside class="board" id="board"><div class="sectionHead"><div><h2>Clip order</h2><small id="boardCount">0 clips</small></div><button id="orderView">Grid view</button></div><div class="boardFilter"><input id="clipFilter" type="search" placeholder="Filter filename… (Ctrl+F)" aria-label="Filter clips by filename"/><button id="selectVisible">Select visible</button><button id="clearSelection">Clear</button></div><div class="row wrap bulkControls"><span id="selectionCount">0 selected</span><label>Repeats <input id="bulkRepeat" type="number" min="1" max="100" value="2" aria-label="Bulk repeat count"/></label><button id="applyRepeat" disabled>Apply</button><button id="removeSelected" title="Remove selected timeline entries, never source files" disabled>Remove selected</button></div><p class="hint compactHint">Drag or edit a number to reorder · Double-click names to rename · Ctrl/Shift-click to select.</p><div id="list" class="list"></div></aside></main>
<dialog id="clipDialog"><div class="sectionHead"><h2>Clip details</h2><button id="closeClip">Close</button></div><div id="clipPanel">No clip selected.</div></dialog>
<dialog id="encodeDialog"><div class="sectionHead"><h2>Encode settings</h2><button id="closeEncode">Close</button></div><label class="field">HEVC encoder<select id="encoderKind"><option>Checking encoders…</option></select></label><p id="encoderStatus" class="hint" role="status">Testing available encoders with a short synthetic video…</p><button id="retryEncoders">Recheck encoders</button><label class="field"><span id="qualityLabel">Quality (CRF)</span><input id="crf" type="number" min="0" max="51" value="20"></label><label class="field">Encoder preset<select id="preset"></select></label><p class="hint">Lower quality numbers generally preserve more detail. CRF, CQ, CQP and ICQ are different quality scales.</p><p class="hint">HEVC Main10 · 60fps · source dimensions · AAC · MP4 · one final encode</p>
<section class="tools"><h2>Export track metadata</h2><p class="hint">Use three-letter ISO-639 language codes. Blank preserves the source language. Hardcoded subtitles describe the video track without creating a separate subtitle track.</p><div id="trackSettings"></div><datalist id="trackLanguages"><option value="und">Undetermined</option><option value="eng">English</option><option value="jpn">Japanese</option><option value="zho">Chinese</option><option value="fra">French</option><option value="deu">German</option><option value="spa">Spanish</option><option value="nor">Norwegian</option><option value="kor">Korean</option><option value="rus">Russian</option></datalist></section>
<details><summary>Crop black padding (optional)</summary><button id="cropDetect">Detect consistent borders</button><p id="cropHint" class="hint">Samples every clip before suggesting one consistent crop.</p><div class="grid"><label>Width<input id="cw" type="number" min="0" step="2"></label><label>Height<input id="ch" type="number" min="0" step="2"></label><label>X<input id="cx" type="number" min="0" step="2" value="0"></label><label>Y<input id="cy" type="number" min="0" step="2" value="0"></label></div><button id="cropApply">Apply crop</button> <button id="cropClear">Clear</button></details>
</dialog>
<dialog id="settingsDialog"><div class="sectionHead"><h2>Settings</h2><button id="closeSettings">Close</button></div><section class="tools"><h2>Media tools</h2><p id="settingsToolState" class="hint">Checking…</p><label class="field">FFprobe executable<input id="ffprobe" placeholder="ffprobe (PATH)"/><button id="chooseProbe">Browse</button></label><label class="field">FFmpeg executable<input id="ffmpeg" placeholder="ffmpeg (PATH)"/><button id="chooseFfmpeg">Browse</button></label><p class="hint">Use the one-click download on Windows x64, or browse to existing executables. Paths starting with ./ are relative to Shipwright-data (or the app data folder).</p><button id="checkTools">Check media tools</button> <button id="downloadTools" hidden class="primary">Download FFmpeg + FFprobe</button><p id="downloadStatus" class="hint" role="status"></p></section><section class="tools"><h2>Updates</h2><p id="version">Development</p><p class="hint">GPL-3.0-only · Copyright (C) 2026 CuddleBear</p><button id="check">Check for updates</button><button id="install" hidden>Install &amp; restart</button><pre id="changes"></pre></section></dialog>
<dialog id="changelogDialog"><div class="sectionHead"><h2>What's new</h2><button id="closeChangelog">Close</button></div><div class="row wrap changelogMeta"><span id="installedVersion">Installed: …</span><span id="updateOffer" class="hint">Checking…</span><button id="changelogCheck">Check now</button><button id="changelogInstall" class="primary" hidden>Install &amp; restart</button><label class="onlyNew"><input id="onlyNew" type="checkbox"/> From installed version on</label></div><p id="historyStatus" class="hint"></p><div id="changelogList"></div><button id="olderReleases" hidden>Older releases</button></dialog>
<dialog id="updateProgress"><div class="sectionHead"><h2>Installing signed update</h2></div><p id="updateProgressText">Preparing…</p><progress id="updateProgressBar" max="100"></progress><p class="hint">Shipwright will restart after the verified update. Your projects, media, and application data remain in place.</p></dialog>
<dialog id="unsavedDialog"><h2>Save project changes?</h2><p>Your timeline has unsaved changes.</p><form method="dialog" class="row wrap"><button value="save" class="primary" autofocus>Save</button><button value="discard">Discard</button><button value="cancel">Cancel</button></form></dialog>
<dialog id="saveProgress"><div class="sectionHead"><h2>Saving project references</h2><button id="cancelSave">Cancel</button></div><p>Calculating SHA-256 for source files. Unchanged files use their stored hash. No videos are modified.</p><progress id="saveFileProgress" value="0" max="100"></progress><p id="saveProgressText" class="hint">Preparing…</p></dialog>
<div id="menu" class="menu" hidden><button id="rename">Rename clip</button><button id="clipMenuDetails">Clip details…</button><button id="trimClip">Trim clip…</button><button id="loop">Repeat +1</button><button id="unloop">Repeat −1</button><button id="top">Move to top</button><button id="toggleChapter">Toggle chapter</button><button id="omit">Remove clip</button></div>`;
const fmt=(ms:number)=>{const s=Math.floor(Math.max(0,ms)/1000);return [Math.floor(s/3600),Math.floor(s/60)%60,s%60].map(n=>String(n).padStart(2,"0")).join(":")};
const ffmpeg=()=>$<HTMLInputElement>("ffmpeg").value;
const ffprobe=()=>$<HTMLInputElement>("ffprobe").value;
const video=()=>$<HTMLVideoElement>("video");
const trimStart=(c:Clip)=>c.trimStartMs??0;
const trimEnd=(c:Clip)=>c.trimEndMs??c.durationMs;
type SubtitleCue=[number,number,string];
let previewLanguage="eng",previewCues:SubtitleCue[]=[],visibleCueKey="",subtitleKey="",subtitleGeneration=0;
const languageNames=new Intl.DisplayNames(["en"],{type:"language"});
function subtitleLabel(code:string){return /^[a-z]{3}$/.test(code)?`${languageNames.of(code)??code} (${code})`:code||"Unknown"}
function subtitleStatus(message:string,error=false){const el=$("previewSubtitleStatus");el.textContent=message;el.hidden=!message;el.classList.toggle("error",error)}
function syncBurnPreviewStyle(){
 const el=$("previewCaption"),b=project.tracks.burnIn,v=video(),stage=$("previewStage");
 const styled=!!b.language&&previewLanguage===b.language;
 el.classList.toggle("burnedPreview",styled);
 if(!styled){el.style.removeProperty("font-family");el.style.removeProperty("font-size");el.style.removeProperty("color");el.style.removeProperty("--burn-outline");el.style.removeProperty("bottom");return}
 // SRT libass uses a 288-unit script height. The browser preview estimates that scale within the displayed video.
 const width=v.videoWidth||stage.clientWidth,height=v.videoHeight||stage.clientHeight;
 const shown=Math.min(stage.clientHeight,stage.clientWidth*height/Math.max(1,width));
 const scale=shown/288;
 el.style.fontFamily='"'+b.fontFamily+'", sans-serif';
 el.style.fontSize=Math.max(1,b.fontSize*scale)+"px";
 el.style.color=b.color;el.style.setProperty("--burn-outline",Math.max(.5,2*scale)+"px");
 el.style.bottom=((stage.clientHeight-shown)/2+14*scale)+"px";
}
function renderPreviewCue(){
 const v=video(),ms=v.currentTime*1000,active:number[]=[];
 // ponytail: only scan the one currently displayed SRT, never the entire project.
 if(v.readyState>0&&!v.seeking&&!scrubbing&&!v.error)for(let i=0;i<previewCues.length;i++){const [a,b]=previewCues[i];if(a<=ms&&ms<b)active.push(i)}
 const key=active.join(","),el=$("previewCaption");if(key===visibleCueKey)return;visibleCueKey=key;el.replaceChildren();el.hidden=!active.length;
 for(const i of active){const [a,b,text]=previewCues[i],span=document.createElement("span");
  // WebVTT's native cue parser handles safe italic/bold/line-break markup.
  if(typeof VTTCue!=="undefined"&&typeof VTTCue.prototype.getCueAsHTML==="function")span.append(new VTTCue(a/1000,b/1000,text).getCueAsHTML());else span.textContent=text;
  el.append(span);
 }
}
function clearPreviewSubtitles(){
 subtitleGeneration++;subtitleKey="";previewCues=[];renderPreviewCue();subtitleStatus("");
}
function syncPreviewSubtitles(){
 const c=project.clips[selected],select=$<HTMLSelectElement>("previewSubtitle");
 const languages=[...new Set(project.clips.flatMap(c=>c.subtitles.map(s=>s.language)).filter(code=>/^[a-z]{3}$/.test(code)))].sort((a,b)=>a==="eng"?-1:b==="eng"?1:a.localeCompare(b));
 const optionsKey=languages.join(",");
 if(select.dataset.languages!==optionsKey){select.dataset.languages=optionsKey;select.replaceChildren(new Option("Off","off"),...languages.map(code=>new Option(subtitleLabel(code),code)))}
 select.value=languages.includes(previewLanguage)?previewLanguage:"off";select.disabled=!c||!languages.length;syncBurnPreviewStyle();
 const matches=c&&select.value!=="off"?c.subtitles.filter(s=>s.language===select.value):[];
 const key=JSON.stringify([c?.path,select.value,matches.map(s=>s.path),c?.durationMs,c&&trimStart(c),c&&trimEnd(c)]);
 if(key===subtitleKey)return;
 clearPreviewSubtitles();subtitleKey=key;
 if(!c||select.value==="off")return;
 if(matches.length!==1){subtitleStatus(matches.length?"Multiple matching subtitles; choose one in Clip details.":`No ${subtitleLabel(select.value)} subtitles for this clip.`,matches.length>1);return}
 const generation=subtitleGeneration;
 subtitleStatus("Loading subtitles…");
 void invoke<SubtitleCue[]>("preview_subtitles",{path:matches[0].path,durationMs:c.durationMs,trimStartMs:trimStart(c),trimEndMs:trimEnd(c)}).then(cues=>{
  if(generation!==subtitleGeneration)return;
  previewCues=cues;renderPreviewCue();subtitleStatus("");
 }).catch(e=>{if(generation===subtitleGeneration){clearPreviewSubtitles();subtitleKey=key;subtitleStatus("Unable to preview "+matches[0].path.split(/[\\/]/).at(-1)+": "+String(e),true)}});
}
const clipDuration=(c:Clip)=>trimEnd(c)-trimStart(c);
const isTrimmed=(c:Clip)=>trimStart(c)>0||trimEnd(c)<c.durationMs;
const precise=(ms:number)=>{const rounded=Math.max(0,Math.round(ms));return fmt(rounded)+"."+String(rounded%1000).padStart(3,"0")};
let timelineHasTrims=false;
const timelineTime=(ms:number)=>timelineHasTrims?precise(ms):fmt(ms);
const clipTime=(c:Clip)=>isTrimmed(c)?precise(clipDuration(c)):fmt(c.durationMs);
function duration(){return project.clips.reduce((sum,c)=>sum+clipDuration(c)*c.repeats,0)}
function startOf(i:number){return project.clips.slice(0,i).reduce((sum,c)=>sum+clipDuration(c)*c.repeats,0)}
function localTime(c:Clip,sourceSeconds:number){return Math.max(0,Math.min(clipDuration(c),sourceSeconds*1000-trimStart(c)))}
function previewPosition(c:Clip,sourceSeconds:number){return startOf(selected)+repetition*clipDuration(c)+localTime(c,sourceSeconds)}
function status(s:unknown){$("status").textContent=String(s)}
let projectRevision=0;
function invalidatePrepared(){if(exported){exported=false;$<HTMLButtonElement>("encode").disabled=true;status("Project or media tools changed. Prepare a new encode.")}}
function change(){projectRevision++;dirty=true;invalidatePrepared();if(selected>=0&&project.clips[selected]){const c=project.clips[selected];repetition=Math.min(repetition,c.repeats-1);position(previewPosition(c,video().readyState?video().currentTime:pendingSeek))}render()}
function resetPreview(){timelinePlaying=false;scrubbing=false;selected=-1;repetition=0;pendingSeek=0;clearPreviewSubtitles();delete video().dataset.autoPlay;video().pause();video().removeAttribute("src");video().load();$("proxy").hidden=true;$("previewHint").textContent="Select a clip to preview the original file.";position(0);}
function position(ms:number){const total=duration(),at=Math.max(0,Math.min(total,Math.round(ms))),head=$<HTMLInputElement>("playhead");head.value=String(at);head.setAttribute("aria-valuetext",timelineTime(at)+" of "+timelineTime(total));$("position").textContent=timelineTime(at)}
function renderChapterTrack(){
 const track=$("chapterTrack"),total=duration();track.replaceChildren();
 let start=0;
 for(const clip of project.clips){const length=clipDuration(clip)*clip.repeats,segment=document.createElement("span");segment.className="chapterSegment"+(clip.chapter?" chapter":"");segment.style.flexGrow=String(length);segment.style.setProperty("--repeat-width",100/clip.repeats+"%");segment.title=clip.label+" · "+timelineTime(start)+" – "+timelineTime(start+length)+(clip.chapter?" · chapter":"");track.append(segment);start+=length}
 track.hidden=!total;
}
function syncMute(){video().muted=project.previewMuted;const mute=$<HTMLButtonElement>("mutePreview");mute.textContent=project.previewMuted?"Unmute":"Mute";mute.setAttribute("aria-pressed",String(project.previewMuted));mute.setAttribute("aria-label","Mute preview audio")}
function toggleTimeline(){
 if(timelinePlaying){timelinePlaying=false;delete video().dataset.autoPlay;video().pause();render();return}
 if(!project.clips.length)return;
 const at=Number($<HTMLInputElement>("playhead").value);timelinePlaying=true;seekTo(at>=duration()?0:at,true);
}
function setupSplitter(id:string,target:string,axis:"width"|"height",min:number,max:()=>number,key:string){
 const handle=$(id),panel=$(target),style=id==="boardResize"?"--board-width":"--preview-height";
 const set=(px:number,save=true)=>{const size=Math.round(Math.max(min,Math.min(max(),px)));root.style.setProperty(style,size+"px");handle.setAttribute("aria-valuemin",String(min));handle.setAttribute("aria-valuemax",String(Math.round(Math.max(min,max()))));handle.setAttribute("aria-valuenow",String(size));if(save)localStorage.setItem(key,String(size))};
 const saved=Number(localStorage.getItem(key));if(saved>0)set(saved,false);
 const read=()=>panel.getBoundingClientRect()[axis];
 handle.onfocus=()=>set(read(),false);
 handle.onpointerdown=e=>{if(e.button!==0)return;e.preventDefault();handle.focus();handle.setPointerCapture(e.pointerId);const initial=read(),start=axis==="width"?e.clientX:e.clientY;handle.classList.add("resizing");
  const resize=(ev:PointerEvent)=>set(initial+(axis==="width"?start-ev.clientX:ev.clientY-start));
  handle.onpointermove=resize;const end=()=>{handle.onpointermove=null;handle.classList.remove("resizing")};handle.onpointerup=end;handle.onpointercancel=end;handle.onlostpointercapture=end;
 };
 handle.onkeydown=e=>{const step=axis==="width"?({"ArrowLeft":16,"ArrowRight":-16} as Record<string,number>)[e.key]:({"ArrowUp":-16,"ArrowDown":16} as Record<string,number>)[e.key];if(step!==undefined||e.key==="Home"||e.key==="End"){e.preventDefault();set(e.key==="Home"?min:e.key==="End"?max():read()+step)}};
 handle.setAttribute("aria-valuemin",String(min));handle.setAttribute("aria-valuemax",String(Math.round(Math.max(min,max()))));handle.setAttribute("aria-valuenow",String(Math.round(read())));
}
setupSplitter("boardResize","board","width",315,()=>Math.max(315,$("main").clientWidth-400),"boardWidth");
setupSplitter("previewResize","preview","height",160,()=>Math.max(160,window.innerHeight-200),"previewHeight");
function seekTo(ms:number,play:boolean){
 if(!project.clips.length)return;
 const total=duration();
 if(ms>=total){timelinePlaying=false;const i=project.clips.length-1,c=project.clips[i];choose(i,c.repeats-1,clipDuration(c)/1000);position(total);return}
 let at=Math.max(0,Math.min(total-1,ms));
 for(let i=0;i<project.clips.length;i++){
  const c=project.clips[i],one=clipDuration(c),len=one*c.repeats;
  if(at<len){const rep=Math.floor(at/one),offset=(at%one)/1000;choose(i,rep,offset,play);return}at-=len;
 }
}
function choose(i:number,rep=0,offset=0,play=false){
 if(i<0||i>=project.clips.length)return;
 const c=project.clips[i], v=video();
 const same=selected===i&&!!v.src&&v.readyState>0;
 selected=i;repetition=rep;pendingSeek=trimStart(c)/1000+offset;video().muted=project.previewMuted;
 $("proxy").hidden=true;$("previewHint").textContent=`${c.label} · loop ${rep+1}/${c.repeats}`+(isTrimmed(c)?` · trim ${precise(trimStart(c))} – ${precise(trimEnd(c))}`:"");
 if(same){v.currentTime=Math.min(pendingSeek,v.duration);if(play)void v.play().catch(()=>{});else{delete v.dataset.autoPlay;v.pause()}}
 else{if(play)v.dataset.autoPlay="true";else delete v.dataset.autoPlay;v.src=convertFileSrc(c.path);v.load();}
 position(startOf(i)+rep*clipDuration(c)+offset*1000);render();
}
function move(from:number,to:number){
 if(from<0||to<0||from===to||from>=project.clips.length||to>=project.clips.length)return;
 const [c]=project.clips.splice(from,1);project.clips.splice(to,0,c);resetPreview();change();choose(to);$("list").querySelector(`.clipRow[data-index="${to}"]`)?.scrollIntoView({block:"nearest"});
}
function button(label:string,callback:()=>void){const b=document.createElement("button");b.type="button";b.textContent=label;b.onclick=callback;return b}
function text(tag:string,value:string){const e=document.createElement(tag);e.textContent=value;return e}
function field(label:string,control:HTMLElement){const l=document.createElement("label");l.className="field";l.append(text("span",label),control);return l}
function thumbnail(c:Clip,img:HTMLImageElement){
 const cached=thumbnails.get(c.path);if(cached){img.src=cached;return;}
 let pending=pendingThumbs.get(c.path);
 if(!pending){pending=invoke<string>("clip_thumbnail",{path:c.path,durationMs:c.durationMs,ffmpeg:ffmpeg()}).then(path=>{
  const src=convertFileSrc(path);thumbnails.set(c.path,src);return src;
 }).finally(()=>pendingThumbs.delete(c.path));pendingThumbs.set(c.path,pending);}
 void pending.then(src=>{if(img.isConnected)img.src=src}).catch(()=>{if(img.isConnected)img.hidden=true});
}
function reorderPointer(el:HTMLElement,i:number,selector:string,canStart:(e:PointerEvent)=>boolean=()=>true){
 let moved=false;
 el.onpointerdown=e=>{if(e.button!==0||!canStart(e))return;moved=false;const x=e.clientX,y=e.clientY;el.setPointerCapture(e.pointerId);
  el.onpointermove=ev=>{if(Math.hypot(ev.clientX-x,ev.clientY-y)>6){moved=true;el.classList.add("dragging")}};
  el.onpointerup=ev=>{el.classList.remove("dragging");el.onpointermove=null;el.onpointerup=null;
   if(moved){const target=document.elementFromPoint(ev.clientX,ev.clientY)?.closest<HTMLElement>(selector);if(target)move(i,Number(target.dataset.index));}};
  el.onpointercancel=()=>{el.classList.remove("dragging");el.onpointermove=null;el.onpointerup=null;moved=false};
 };
 return ()=>{const wasMoved=moved;moved=false;return wasMoved}
}
function visibleClips(){const q=boardFilter.trim().toLowerCase();return project.clips.map((c,i)=>({c,i})).filter(({c})=>!q||c.label.toLowerCase().includes(q)||(c.path.split(/[\\/]/).at(-1)??c.path).toLowerCase().includes(q))}
function resetBoard(){boardFilter="";$<HTMLInputElement>("clipFilter").value="";batchSelection.clear();selectionAnchor=null}
function selectBoard(i:number,e:MouseEvent){
 const c=project.clips[i];if(!c)return;
 const ctrl=e.ctrlKey||e.metaKey,vis=visibleClips().map(({c})=>c);
 if(e.shiftKey&&selectionAnchor&&vis.includes(selectionAnchor)){
  if(!ctrl)batchSelection.clear();
  const a=vis.indexOf(selectionAnchor),b=vis.indexOf(c);for(const p of vis.slice(Math.min(a,b),Math.max(a,b)+1))batchSelection.add(p);
 }else if(ctrl){if(batchSelection.has(c))batchSelection.delete(c);else batchSelection.add(c);selectionAnchor=c}
 else{batchSelection=new Set([c]);selectionAnchor=c;timelinePlaying=false;choose(i);return}
 render();
}
function showClipMenu(e:MouseEvent,i:number){
 e.preventDefault();e.stopPropagation();menuIndex=i;const menu=$("menu");menu.hidden=false;
 const rect=menu.getBoundingClientRect();menu.style.left=Math.max(0,Math.min(e.clientX,window.innerWidth-rect.width-4))+"px";menu.style.top=Math.max(0,Math.min(e.clientY,window.innerHeight-rect.height-4))+"px";
}
function renameClip(i:number){
 const c=project.clips[i];if(!c)return;
 const name=$("list").querySelector<HTMLElement>(`.clipRow[data-index="${i}"] .clipName`);if(!name)return;
 const input=document.createElement("input");input.className="renameInput";input.value=c.label;input.setAttribute("aria-label","Clip name");name.replaceWith(input);
 input.onpointerdown=e=>e.stopPropagation();input.onclick=e=>e.stopPropagation();
 let done=false;const finish=(commit:boolean)=>{if(done)return;done=true;const label=input.value.trim();if(commit&&label&&label!==c.label){c.label=label;change()}else render()};
 input.onkeydown=e=>{if(e.key==="Enter"||e.key==="Escape"){e.preventDefault();e.stopPropagation();finish(e.key==="Enter")}};input.onblur=()=>finish(true);input.scrollIntoView({block:"nearest"});input.focus();input.select();
}
function editPosition(index:HTMLButtonElement,i:number){
 const input=document.createElement("input");input.type="number";input.min="1";input.max=String(project.clips.length);input.step="1";input.value=String(i+1);input.className="positionInput";input.setAttribute("aria-label","Move clip to position");index.replaceWith(input);
 input.onpointerdown=e=>e.stopPropagation();input.onclick=e=>e.stopPropagation();
 let done=false;const finish=(commit:boolean,restoreFocus=false)=>{if(done)return;done=true;const n=Number(input.value);
  if(commit&&Number.isInteger(n)&&n>=1&&n<=project.clips.length&&n!==i+1){move(i,n-1);return}
  if(commit&&(!Number.isInteger(n)||n<1||n>project.clips.length))importMessage(`Enter a clip position between 1 and ${project.clips.length}.`,true);
  input.replaceWith(index);if(restoreFocus)index.focus();
 };
 input.onkeydown=e=>{if(e.key==="Enter"||e.key==="Escape"){e.preventDefault();e.stopPropagation();finish(e.key==="Enter",true)}};input.onblur=()=>finish(true);input.focus();input.select();
}
function showClipDetails(i=selected){
 if(i<0)return;
 timelinePlaying=false;delete video().dataset.autoPlay;video().pause();
 if(i!==selected)choose(i);else render();
 const dialog=$<HTMLDialogElement>("clipDialog");if(!dialog.open)dialog.showModal();
}
function videoDescription(c:Clip){
 const v=c.streams.find(s=>s.codecType==="video");if(!v)return "Unknown video stream";
 const [n,d]=v.rFrameRate?.split("/").map(Number)??[];
 const fps=n>0&&d>0?Number((n/d).toFixed(3))+" fps nominal":v.rFrameRate??"Unknown frame rate";
 const depth=v.pixFmt?.match(/p(9|10|12|14|16)(?:le|be)?$/)?.[1]??(v.pixFmt&&/^yuvj?\d{3}p$/.test(v.pixFmt)?"8":null);
 return `${v.width??"?"}×${v.height??"?"} · ${v.codecName||"Unknown codec"} · ${fps} · ${depth?depth+"-bit · ":""}${v.pixFmt??"Unknown pixel format"}`;
}
function renderMediaGroups(){
 const groups=new Map<string,number>();for(const c of project.clips){const key=videoDescription(c);groups.set(key,(groups.get(key)??0)+1)}
 const total=project.clips.length,container=$("mediaGroups");container.replaceChildren();
 $("mediaSummary").textContent=total?`Project media overview · ${groups.size===1?`${total}/${total} matching`:`${groups.size} different video formats`}`:"Project media overview · no clips";
 $("mediaSummary").classList.toggle("error",groups.size>1);
 for(const [desc,count] of [...groups].sort((a,b)=>b[1]-a[1])){
  const row=document.createElement("div");row.className="row mediaGroup";row.append(text("strong",`${count}/${total}`),text("span",desc));container.append(row)
 }
 if(groups.size>1)container.append(text("p","Review mismatches before preparing the final encode."));
}
function renderTrimSettings(c:Clip,pane:HTMLElement){
 const section=document.createElement("section");section.className="tools trimSettings";
 section.append(text("h3","Trim source range"),text("p",`Source duration ${precise(c.durationMs)} · retained ${precise(clipDuration(c))} per repeat`));
 function timeField(label:string,value:number){
  const input=document.createElement("input");input.type="number";input.min="0";input.max=String(c.durationMs/1000);input.step="0.001";input.value=(value/1000).toFixed(3);input.setAttribute("aria-label",label);
  const row=document.createElement("div");row.className="row wrap";row.append(field(label,input));
  const capture=button("Use preview position",()=>{const current=(video().readyState?video().currentTime:pendingSeek)*1000;input.value=(Math.max(0,Math.min(c.durationMs,Math.round(current)))/1000).toFixed(3)});
  capture.setAttribute("aria-label",label+" from preview position");row.append(capture);section.append(row);return input;
 }
 const start=timeField("Source start (seconds)",trimStart(c)),end=timeField("Source end (seconds)",trimEnd(c));
 const message=text("p","Keep only the selected time range. Original file, hash, and subtitles remain intact.");message.setAttribute("role","status");section.append(message);
 const occurrences=project.clips.reduce((sum,clip)=>sum+clip.repeats,0);
 const limit=text("p",`Trimmed export currently supports up to 64 clip occurrences including repeats (${occurrences} in this project). Untrimmed projects are unaffected.`);
 limit.className=occurrences>64?"error":"hint";section.append(limit);
 function apply(a:number,b:number){
  if(start.validity.stepMismatch||end.validity.stepMismatch||!Number.isFinite(a)||!Number.isFinite(b)||a<0||b>c.durationMs||a>=b||(b-a<17&&(a!==0||b!==c.durationMs))){
   message.textContent="Enter start and end in seconds to 0.001 precision, inside the source; keep at least 17 ms for a trimmed clip.";message.classList.add("error");return
  }
  if(a===trimStart(c)&&b===trimEnd(c)){message.textContent="Source range already set.";message.classList.remove("error");return}
  c.trimStartMs=a;c.trimEndMs=b===c.durationMs?null:b;
  timelinePlaying=false;video().pause();choose(selected,0,0,false);change();
 }
 const controls=document.createElement("div");controls.className="row wrap";
 controls.append(button("Apply trim",()=>apply(Math.round(start.valueAsNumber*1000),Math.round(end.valueAsNumber*1000))),button("Reset trim",()=>{start.value="0";end.value=(c.durationMs/1000).toFixed(3);apply(0,c.durationMs)}));
 section.append(controls);pane.append(section);
}
function render(){
 timelineHasTrims=project.clips.some(isTrimmed);
 $("projectTitle").textContent=project.name+(dirty?" *":"");
 renderMediaGroups();const visible=visibleClips(),visibleEntries=new Set(visible.map(({c})=>c));
 batchSelection=new Set([...batchSelection].filter(p=>visibleEntries.has(p)));if(selectionAnchor&&!visibleEntries.has(selectionAnchor))selectionAnchor=null;
 $("boardCount").textContent=boardFilter.trim()?`${visible.length}/${project.clips.length} clips`:`${project.clips.length} clips`;
 $("selectionCount").textContent=`${batchSelection.size} selected`;
 $("removeSelected").toggleAttribute("disabled",!batchSelection.size);$("repeatGroups").toggleAttribute("disabled",!findLoopGroups(project.clips).length);$("resetLoops").toggleAttribute("disabled",!project.clips.some(c=>c.repeats>1||c.groupRepeatCopy));
 $<HTMLButtonElement>("applyRepeat").disabled=batchSelection.size===0;$<HTMLButtonElement>("clearSelection").disabled=batchSelection.size===0;$<HTMLButtonElement>("selectVisible").disabled=visible.length===0;
 const total=duration();$("summary").textContent=`${project.clips.length} clips · ${timelineTime(total)}`;
 $("totalTime").textContent=timelineTime(total);const head=$<HTMLInputElement>("playhead");head.max=String(Math.max(total,1));head.disabled=!total;position(Number(head.value));renderChapterTrack();syncMute();syncPreviewSubtitles();
 $("playTimeline").textContent=timelinePlaying?"⏸ Pause timeline":"▶ Play timeline";
 const tl=$("timeline"),list=$("list"),scroll=tl.scrollLeft,boardScroll=list.scrollTop;
 observer?.disconnect();tl.replaceChildren();list.replaceChildren();list.classList.toggle("gridView",gridView);$("orderView").textContent=gridView?"List view":"Grid view";
 observer=new IntersectionObserver(entries=>{for(const e of entries){if(e.isIntersecting){const img=e.target as HTMLImageElement;observer?.unobserve(img);const c=project.clips[Number(img.dataset.index)];if(c)thumbnail(c,img)}}},{rootMargin:"120px"});
 project.clips.forEach((c,i)=>{
  const block=button("",()=>{if(wasMoved())return;timelinePlaying=false;choose(i)});const wasMoved=reorderPointer(block,i,".block");block.className="block"+(selected===i?" selected":"");block.style.width=`${Math.max(90,Math.min(280,clipDuration(c)*c.repeats/1000*3))}px`;block.title=timelineTime(clipDuration(c)*c.repeats);block.dataset.index=String(i);
  const img=document.createElement("img");img.alt="";img.className="thumb";img.dataset.index=String(i);img.loading="lazy";img.draggable=false;
  const name=text("span",c.label),info=text("small",`${clipTime(c)} ×${c.repeats}${isTrimmed(c)?" · trimmed":""}${c.chapter?" · chapter":""}${c.groupRepeatCopy?" · group repeat":""}`);
  block.append(img,name,info);
  block.oncontextmenu=e=>showClipMenu(e,i);
  tl.append(block);observer?.observe(img);
  if(!visibleEntries.has(c))return;
  const row=document.createElement("div");row.className="clipRow"+(selected===i?" selected":"")+(batchSelection.has(c)?" batchSelected":"");row.dataset.index=String(i);
  const rowMoved=reorderPointer(row,i,".clipRow",e=>!e.ctrlKey&&!e.metaKey&&!e.shiftKey&&!(e.target as HTMLElement).closest("button,input,.clipName"));
  row.onclick=e=>{if((e.target as HTMLElement).closest("button,input")||rowMoved())return;if((e.target as HTMLElement).closest(".clipName")&&!e.shiftKey&&!e.ctrlKey&&!e.metaKey)return;selectBoard(i,e)};
  row.oncontextmenu=e=>showClipMenu(e,i);
  const thumb=document.createElement("img");thumb.alt="";thumb.className="orderThumb";thumb.draggable=false;thumb.dataset.index=String(i);
  const nameCell=text("span",c.label);nameCell.className="clipName";nameCell.title=c.label+" · Double-click to rename";nameCell.ondblclick=e=>{e.stopPropagation();if(!e.ctrlKey&&!e.shiftKey&&!e.metaKey)renameClip(i)};
  const label=document.createElement("div");label.className="clipText";label.append(nameCell,text("small",`${clipTime(c)} ×${c.repeats}${isTrimmed(c)?" · trimmed":""}${c.chapter?" · chapter":""}${c.groupRepeatCopy?" · group repeat":""} · ${c.subtitles.map(s=>s.language).join(", ")||"no subtitles"}`));
  const index=button(String(i+1),()=>editPosition(index,i));index.className="clipIndex";index.title="Move clip to position "+(i+1)+" · click to edit";
  row.append(index,thumb,label);
  if(!gridView){const controls=document.createElement("div");controls.className="row orderControls";const top=button("⇈",()=>move(i,0));top.title="Move to top";top.disabled=i===0;controls.append(top,button("↑",()=>move(i,i-1)),button("↓",()=>move(i,i+1)));row.append(controls)}
  list.append(row);observer?.observe(thumb);
 });if(!visible.length)list.append(text("p",project.clips.length?"No clips match this filter.":"Import or drop video files to start."));tl.scrollLeft=scroll;list.scrollTop=boardScroll;
 $<HTMLButtonElement>("clipDetails").disabled=selected<0;
 const pane=$("clipPanel");pane.replaceChildren();const c=project.clips[selected];
 if(!c){pane.textContent="No clip selected.";return}
 pane.append(text("p",c.path));
 const identity=document.createElement("details");identity.append(text("summary","Media identity"),text("p",c.sha256?"SHA-256: "+c.sha256:"SHA-256 will be calculated on first save."));pane.append(identity);
 const v=c.streams.find(s=>s.codecType==="video");if(v)pane.append(text("small",videoDescription(c)));
 pane.prepend(text("h3",c.label));
 renderTrimSettings(c,pane);
 const count=document.createElement("input");count.type="number";count.min="1";count.max="100";count.value=String(c.repeats);count.onchange=()=>{c.repeats=Math.min(100,Math.max(1,Math.floor(Number(count.value)||1)));repetition=Math.min(repetition,c.repeats-1);change()};pane.append(field("Repeat count",count));
 const chapter=document.createElement("input");chapter.type="checkbox";chapter.checked=c.chapter;chapter.onchange=()=>{c.chapter=chapter.checked;change()};pane.append(field("Create chapter",chapter));
 c.warnings.forEach(w=>pane.append(text("p",w)));
 pane.append(text("h3","Soft subtitles"));
 c.subtitles.forEach((s,i)=>{const row=document.createElement("div");row.className="row";const lang=document.createElement("input");lang.value=s.language;lang.maxLength=3;lang.className="language";lang.onchange=()=>{s.language=lang.value.toLowerCase();change()};row.append(lang,text("small",s.path.split(/[\\/]/).at(-1)??s.path),button("Remove",()=>{c.subtitles.splice(i,1);change()}));pane.append(row)});
 pane.append(button("Add subtitle…",()=>void run(async()=>{const p=await open({filters:[{name:"SubRip",extensions:["srt"]}]});if(typeof p==="string"){const match=p.match(/\.(eng|en|chn|chi|zho|zh|jpn|ja)\.srt$/i);const code=match?.[1].toLowerCase()??"und";c.subtitles.push({path:p,language:({en:"eng",chn:"zho",chi:"zho",zh:"zho",ja:"jpn"} as Record<string,string>)[code]??code});change()}})));
}
async function run(fn:()=>Promise<void>){try{await fn()}catch(e){status(e)}}
function recent(){try{return JSON.parse(localStorage.getItem("recent")??"[]") as string[]}catch{return []}}
function refreshRecent(){
 const select=$<HTMLSelectElement>("recent");select.replaceChildren(new Option("Choose…",""));
 for(const path of [...new Set([...savedProjects,...recent()])]){const name=(path.split(/[\\/]/).at(-1)??path).replace(/\.shipwright\.json$/i,"");const option=new Option(name,path);option.title=path;select.append(option)}
}
async function refreshSavedProjects(){savedProjects=await invoke<string[]>("list_projects");refreshRecent()}
function remember(path:string){localStorage.setItem("recent",JSON.stringify([path,...recent().filter(p=>p!==path)].slice(0,15)));refreshRecent();}
function syncFields(){project.encoder??=freshEncoder();project.tracks={...freshTracks(),...project.tracks,burnIn:{...freshBurnIn(),...project.tracks?.burnIn}};project.previewMuted=project.previewMuted!==false;syncMute();$<HTMLInputElement>("name").value=project.name;renderEncoderSettings();setCropFields(project.crop);}
function setCropFields(c:Crop|null){for(const [id,key] of [["cw","width"],["ch","height"],["cx","x"],["cy","y"]] as const)$<HTMLInputElement>(id).value=c?String(c[key]):key==="width"||key==="height"?"":"0"}
async function saveProject(saveAs=false){let path=saveAs?null:projectPath;
 if(!path){const safe=project.name.replace(/[<>:"/\\|?*]/g,"_")||"project";const sep=projectsDir.includes("\\")?"\\":"/";const p=await save({defaultPath:(projectsDir?projectsDir+sep:"")+safe+".shipwright.json",filters:[{name:"Shipwright project",extensions:["json"]}]});if(!p)return false;path=p.endsWith(".shipwright.json")?p:p+".shipwright.json"}
 if(saving)return false;
 saving=true;const modal=$<HTMLDialogElement>("saveProgress");$<HTMLButtonElement>("cancelSave").disabled=false;$<HTMLProgressElement>("saveFileProgress").value=0;$("saveProgressText").textContent="Preparing…";modal.showModal();
 try {const previous=project.clips;project=await invoke<Project>("save_project",{path,project});batchSelection=new Set(project.clips.filter((_,i)=>batchSelection.has(previous[i])));selectionAnchor=selectionAnchor?project.clips[previous.indexOf(selectionAnchor)]??null:null;projectPath=path;dirty=false;remember(path);void refreshSavedProjects().catch(()=>{});render();status("Project saved with SHA-256 media references: "+path);return true;}
 finally{saving=false;modal.close();}

}
async function canDiscard(){
 if(!dirty)return true;
 const modal=$<HTMLDialogElement>("unsavedDialog");
 if(modal.open)return false;
 modal.returnValue="cancel";modal.showModal();
 const decision=await new Promise<string>(resolve=>modal.addEventListener("close",()=>resolve(modal.returnValue),{once:true}));
 return decision==="discard"||decision==="save"&&await saveProject();
}
async function load(path:string){if(!await canDiscard())return;const p=await invoke<Project>("load_project",{path});projectRevision++;invalidatePrepared();project=p;resetBoard();projectPath=path;dirty=false;resetPreview();thumbnails.clear();syncFields();remember(path);render();status("Project opened.")}
$("new").onclick=()=>void run(async()=>{if(!await canDiscard())return;projectRevision++;invalidatePrepared();project=fresh();resetBoard();projectPath=null;dirty=false;resetPreview();thumbnails.clear();syncFields();render();status("New project.")});
let encoderKey="", encoderResults:EncoderCapability[]|null=null, encoderProbeError="", encoderGeneration=0;
let encoderPending:{key:string;promise:Promise<EncoderCapability[]>}|null=null;
const mediaKey=()=>JSON.stringify([ffmpeg(),ffprobe()]);
function renderEncoderSettings(){
 const selected=project.encoder.selected,spec=encoderControls[selected],current=encoderKey===mediaKey()?encoderResults:null;
 const available=current?.filter(r=>r.available)??[],valid=available.some(r=>r.encoder===selected),checking=current===null&&!encoderProbeError;
 const select=$<HTMLSelectElement>("encoderKind");select.replaceChildren();
 for(const r of available)select.append(new Option(encoderControls[r.encoder].label,r.encoder));
 if(!valid){const saved=new Option(spec.label+(checking?" — checking…":" — unavailable (saved)"),selected);saved.disabled=true;select.prepend(saved)}
 select.value=selected;select.disabled=available.length===0;
 const selectedStatus=current?.find(r=>r.encoder===selected);
 const hint=$("encoderStatus");
 hint.textContent=checking?"Testing small synthetic Main10 encodes locally. No project media is used."
  :valid?"Encoder initialized and verified HEVC Main10, 10-bit, 60 fps on this FFmpeg."
  :spec.label+" is unavailable. "+(selectedStatus?.reason??encoderProbeError??"")+" Recheck or explicitly choose an available encoder.";
 hint.classList.toggle("error",!checking&&!valid);
 $<HTMLButtonElement>("retryEncoders").disabled=activeJob||updating||(checking&&encoderPending?.key===mediaKey());
 const quality=$<HTMLInputElement>("crf"),preset=$<HTMLSelectElement>("preset");
 $("qualityLabel").textContent=spec.quality;quality.min=String(spec.min);
 quality.value=String(selected==="cpu"?project.crf:project.encoder[selected].quality);
 preset.replaceChildren(...spec.presets.map(p=>new Option(encoderPresetLabel(selected,p),p)));
 preset.value=selected==="cpu"?project.preset:project.encoder[selected].preset;
 quality.disabled=!valid;preset.disabled=!valid;
}
function resetEncoderProbe(){encoderGeneration++;encoderKey="";encoderResults=null;encoderProbeError="";encoderPending=null;invalidatePrepared();renderEncoderSettings()}
function refreshEncoders(force=false):Promise<EncoderCapability[]>{
 const key=mediaKey();
 if(encoderPending?.key===key)return encoderPending.promise;
 if(force)invalidatePrepared();
 if(!force&&encoderKey===key&&encoderResults!==null)return Promise.resolve(encoderResults);
 const generation=++encoderGeneration;encoderKey=key;encoderResults=null;encoderProbeError="";
 const promise=invoke<EncoderCapability[]>("detect_encoders",{ffmpeg:ffmpeg(),ffprobe:ffprobe(),force}).then(results=>{
  if(generation===encoderGeneration&&key===mediaKey()){encoderResults=results;encoderProbeError="";renderEncoderSettings()}
  return results;
 }).catch(e=>{
  if(generation===encoderGeneration&&key===mediaKey()){encoderResults=[];encoderProbeError=String(e);renderEncoderSettings()}
  return [];
 }).finally(()=>{if(generation===encoderGeneration){encoderPending=null;renderEncoderSettings()}});
 encoderPending={key,promise};renderEncoderSettings();return promise;
}
$("retryEncoders").onclick=()=>{if(!activeJob&&!updating)void refreshEncoders(true)};
$<HTMLSelectElement>("encoderKind").onchange=e=>{
 const next=(e.target as HTMLSelectElement).value as EncoderKind;
 if(!encoderResults?.some(r=>r.encoder===next&&r.available)||encoderKey!==mediaKey()){renderEncoderSettings();return}
 project.encoder.selected=next;change();renderEncoderSettings();
};
let importing=false;
function importMessage(message:string,error=false){const el=$("importStatus");el.textContent=message;el.classList.toggle("error",error)}
async function checkTools(forceEncoders=false):Promise<ToolStatus>{
 const before={ffmpeg:ffmpeg(),ffprobe:ffprobe()};
 const result=await invoke<ToolStatus>("check_tools",before);
 if(before.ffmpeg!==ffmpeg()||before.ffprobe!==ffprobe())return result;
 for(const id of ["ffmpeg","ffprobe"] as const){const f=$<HTMLInputElement>(id);if(f.value===before[id]&&result[id==="ffmpeg"?"ffmpegOk":"ffprobeOk"]){f.value=result[id];localStorage.setItem(id,f.value)}}
 const changed=before.ffmpeg!==ffmpeg()||before.ffprobe!==ffprobe();
 if(changed)resetEncoderProbe();
 if(result.ffmpegOk&&result.ffprobeOk){void refreshEncoders(forceEncoders||changed)}
 else{encoderGeneration++;encoderPending=null;encoderKey=mediaKey();encoderResults=[];encoderProbeError="FFmpeg and FFprobe must be available.";renderEncoderSettings()}

 const missing=[!result.ffprobeOk?"FFprobe":null,!result.ffmpegOk?"FFmpeg":null].filter(Boolean);
 const message=missing.length?"Media tools: missing "+missing.join(" and "):"Media tools: ready";
 $("toolState").textContent=message;$("settingsToolState").textContent=message;
 $("toolState").classList.toggle("error",missing.length>0);
 $("configureTools").hidden=missing.length===0;
 $("settingsToolState").classList.toggle("error",missing.length>0);
 $("downloadTools").hidden=!result.canDownload||missing.length===0;
 return result;
}
async function importPaths(paths:string[]){
 if(!paths.length||importing)return;
 importing=true;for(const id of ["import","importFiles"])$<HTMLButtonElement>(id).disabled=true;
 importMessage("Checking media tools…");
 try{
  if(!(await checkTools()).ffprobeOk)throw Error("FFprobe was not found. Select its executable in Media tools, then retry import.");
  importMessage("Inspecting media and matching subtitles…");
  const report=await invoke<ImportReport>("import_clips",{paths,ffprobe:ffprobe()});
  const collator=new Intl.Collator(undefined,{numeric:true,sensitivity:"base"});const order=(c:Clip)=>/^op(?:_|$)/i.test(c.label)?-1:/^end\d*/i.test(c.label)?1:0;
  const clips=report.clips.filter(c=>!project.clips.some(existing=>existing.path===c.path)).sort((a,b)=>order(a)-order(b)||collator.compare(a.label,b.label));
  project.clips.push(...clips);if(project.name==="Untitled project")project.name=report.sourceDirectory.split(/[\\/]/).at(-1)??project.name;
  if(clips.length){syncFields();change();if(selected<0)choose(0);}
  const details=[report.errors?.length?"Skipped files:\n"+report.errors.join("\n"):"",report.unmatchedSubtitles.length?"Unmatched subtitles (review or attach manually):\n"+report.unmatchedSubtitles.map(p=>p.split(/[\\/]/).at(-1)).join("\n"):""].filter(Boolean);
  importMessage(`Imported ${clips.length} clips · ${report.clips.length-clips.length} already in timeline. Review order before export.`+(details.length?"\n"+details.join("\n"):""),!!report.errors?.length);
 }catch(e){importMessage(String(e),true)}
 finally{importing=false;for(const id of ["import","importFiles"])$<HTMLButtonElement>(id).disabled=false}
}
$("import").onclick=()=>void run(async()=>{const p=await open({directory:true});if(typeof p==="string")await importPaths([p])});
$("importFiles").onclick=()=>void run(async()=>{const p=await open({multiple:true,filters:[{name:"Video files",extensions:["mp4","mkv","mov","avi","wmv","mpg","mpeg","m4v","webm"]}]});if(p)await importPaths(Array.isArray(p)?p:[p])});
void getCurrentWebview().onDragDropEvent(({payload})=>{
 if(payload.type==="enter"||payload.type==="over")$("importStatus").classList.add("dropActive");
 else{$("importStatus").classList.remove("dropActive");if(payload.type==="drop")void importPaths(payload.paths)}
}).catch(e=>importMessage("File dropping unavailable: "+e,true));
for(const [fieldId,buttonId] of [["ffprobe","chooseProbe"],["ffmpeg","chooseFfmpeg"]] as const){
 const f=$<HTMLInputElement>(fieldId);f.value=localStorage.getItem(fieldId)??"";f.onchange=()=>{localStorage.setItem(fieldId,f.value);resetEncoderProbe();void checkTools(true).catch(e=>importMessage(String(e),true))};
 $(buttonId).onclick=()=>void run(async()=>{const p=await open();if(typeof p==="string"){f.value=p;localStorage.setItem(fieldId,p);
  const otherId=fieldId==="ffprobe"?"ffmpeg":"ffprobe",other=$<HTMLInputElement>(otherId);
  if(!other.value){const target=p.replace(new RegExp(fieldId+"(\\.exe)?$","i"),otherId+"$1");if(target!==p){other.value=target;localStorage.setItem(otherId,target)}}
  resetEncoderProbe();await checkTools(true);
 }});
}
$("downloadTools").onclick=()=>void run(async()=>{
 if(downloadingTools)return;downloadingTools=true;const b=$<HTMLButtonElement>("downloadTools");b.disabled=true;
 $("downloadStatus").textContent="Downloading verified FFmpeg package (114 MiB)…";
 try{const r=await invoke<ToolStatus>("download_media_tools");
  for(const id of ["ffmpeg","ffprobe"] as const){$<HTMLInputElement>(id).value=r[id];localStorage.setItem(id,r[id])}
  resetEncoderProbe();await checkTools(true);$("downloadStatus").textContent="FFmpeg and FFprobe are ready. Retry import.";
 }catch(e){$("downloadStatus").textContent=String(e)}
 finally{b.disabled=false;downloadingTools=false}
});
void listen<string>("media-tools-progress",({payload})=>{$("downloadStatus").textContent=payload});
function openSettings(){const dialog=$<HTMLDialogElement>("settingsDialog");if(!dialog.open)dialog.showModal()}
$("settings").onclick=openSettings;$("configureTools").onclick=openSettings;
$("closeSettings").onclick=()=>$<HTMLDialogElement>("settingsDialog").close();
$("checkTools").onclick=()=>void checkTools(true).catch(e=>importMessage(String(e),true));
void checkTools().catch(e=>importMessage("Could not check media tools: "+e,true));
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
$("open").onclick=()=>void run(async()=>{const p=await open({defaultPath:projectsDir||undefined,filters:[{name:"Shipwright project",extensions:["json"]}]});if(typeof p==="string")await load(p)});
$<HTMLSelectElement>("recent").onchange=e=>{const path=(e.target as HTMLSelectElement).value;if(path)void run(()=>load(path))};
$<HTMLInputElement>("clipFilter").oninput=e=>{boardFilter=(e.target as HTMLInputElement).value;render();$("list").scrollTop=0};
$("selectVisible").onclick=()=>{batchSelection=new Set(visibleClips().map(({c})=>c));selectionAnchor=visibleClips()[0]?.c??null;render()};
$("clearSelection").onclick=()=>{batchSelection.clear();selectionAnchor=null;render()};
$("applyRepeat").onclick=()=>{const n=Number($<HTMLInputElement>("bulkRepeat").value);if(!Number.isInteger(n)||n<1||n>100){importMessage("Repeat count must be a whole number from 1 to 100.",true);return}
 const targets=visibleClips().filter(({c})=>batchSelection.has(c));if(!targets.length)return;
 for(const {c} of targets)c.repeats=n;
 if(selected>=0)repetition=Math.min(repetition,project.clips[selected].repeats-1);
 change();importMessage(`Set ${targets.length} selected clips to ${n} repeats.`);
};
document.addEventListener("keydown",e=>{if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==="f"&&!document.querySelector("dialog[open]")){e.preventDefault();const field=$<HTMLInputElement>("clipFilter");field.focus();field.select()}});
$("orderView").onclick=()=>{gridView=!gridView;localStorage.setItem("orderView",gridView?"grid":"list");render()};
function replaceTimeline(clips:Clip[]){
 const current=project.clips[selected],prior=selected;project.clips=clips;batchSelection.clear();selectionAnchor=null;
 resetPreview();change();if(!current||!clips.length)return;
 let next=clips.indexOf(current);if(next<0)next=clips.findIndex(c=>c.path===current.path&&!c.groupRepeatCopy);
 choose(next>=0?next:Math.min(prior,clips.length-1));
}
$("repeatGroups").onclick=()=>void run(async()=>{
 const groups=findLoopGroups(project.clips);if(!groups.length)return;
 const revision=projectRevision, count=groups.reduce((n,g)=>n+g.end-g.start,0);
 if(!await ask(`Repeat ${groups.length} detected camera-angle group(s) (${count} entries) as two ordered passes? This replaces individual repeat counts in the matched groups and adds editable timeline entries, e.g. A, B, C, A, B, C. Source files stay untouched.`)||revision!==projectRevision)return;
 replaceTimeline(repeatLoopGroups(project.clips,groups));status(`Repeated ${groups.length} camera-angle group(s) in order.`);
});
$("resetLoops").onclick=()=>void run(async()=>{
 const revision=projectRevision;
 if(!await ask("Reset every individual repeat to one and remove generated camera-angle copies? If a source's original entry was removed, one remaining copy is retained. Source files stay untouched.")||revision!==projectRevision)return;
 replaceTimeline(resetLoops(project.clips));status("Reset timeline loops.");
});
$("removeSelected").onclick=()=>void run(async()=>{
 const targets=new Set(batchSelection),revision=projectRevision;if(!targets.size)return;
 if(!await ask(`Remove ${targets.size} selected entries from the timeline? Source media will not be deleted.`)||revision!==projectRevision)return;
 replaceTimeline(project.clips.filter(c=>!targets.has(c)));status(`Removed ${targets.size} timeline entries.`);
});
$("repeatLoops").onclick=()=>void run(async()=>{const loops=project.clips.filter(c=>/loop/i.test(c.label));if(!loops.length){status("No named loop clips found.");return}if(await ask(`Set ${loops.length} clips with 'loop' in their filename to two repetitions?`)){for(const c of loops)c.repeats=2;if(selected>=0)repetition=Math.min(repetition,project.clips[selected].repeats-1);change()}});
$("export").onclick=()=>void run(async()=>{
 if(activeJob||updating||preparing)throw Error("An encode, update or preparation is running");
 const b=$<HTMLButtonElement>("export");b.disabled=true;preparing=true;
 try{
  const capabilities=await refreshEncoders();
  if(encoderKey!==mediaKey()||!capabilities.some(r=>r.encoder===project.encoder.selected&&r.available)){
   const dialog=$<HTMLDialogElement>("encodeDialog");renderEncoderSettings();renderTrackSettings();if(!dialog.open)dialog.showModal();
   throw Error("Selected encoder is unavailable. Recheck encoders or explicitly choose another encoder in Encode settings.")
  }
  const directory=await open({directory:true});if(typeof directory!=="string")return;
  status("Validating clip metadata and preparing the job…");
  const revision=projectRevision,key=mediaKey(),snapshot=structuredClone(project);
  const job=await invoke<ExportJob>("export_job",{project:snapshot,directory,ffmpeg:ffmpeg(),ffprobe:ffprobe()});
  if(revision!==projectRevision||key!==mediaKey()){invalidatePrepared();status("A job was prepared using earlier settings. Prepare a new job before starting.");return}
  exported=true;$<HTMLButtonElement>("encode").disabled=false;
  status(`Prepared ${job.directory}\nEncoder: ${encoderControls[project.encoder.selected].label}\nDuration: ${timelineTime(job.durationMs)}\nSubtitles: ${job.languages.join(", ")||"none"}\nStart here or run run.ps1 independently. No source modified.`);
 }finally{b.disabled=false;preparing=false}
});
$("encode").onclick=()=>void run(async()=>{if(!exported||activeJob||updating)return;if(!await ask(`Start the HEVC encode with ${encoderControls[project.encoder.selected].label}? FFmpeg may use substantial CPU, GPU and disk resources.`))return;if(!exported||activeJob||updating)return;await invoke("start_encode",{ffmpeg:ffmpeg(),ffprobe:ffprobe()});exported=false;activeJob=true;$<HTMLButtonElement>("encode").disabled=true;$("cancel").hidden=false;$("encodeProgress").hidden=false;pollJob()});
$("cancel").onclick=()=>void run(async()=>{if(await ask("Cancel this encode? The partial output will be kept for review."))await invoke("cancel_encode")});
function encodeSize(bytes:number|null){
 if(bytes==null)return "—";
 const units=["B","KiB","MiB","GiB","TiB"],unit=Math.min(units.length-1,Math.floor(Math.log(Math.max(1,bytes))/Math.log(1024)));
 return `${(bytes/1024**unit).toFixed(unit?1:0)} ${units[unit]}`;
}
function encodeEta(ms:number){const step=ms>=600_000?60_000:ms>=60_000?10_000:1_000;return "~"+fmt(Math.ceil(ms/step)*step)}
async function pollJob(){try{
 const s=await invoke<JobStatus>("encode_status");
 $<HTMLProgressElement>("encodeProgress").value=s.totalMs?Math.round(s.encodedMs*100/s.totalMs):0;
 const running=s.state==="running",time=`Elapsed ${fmt(s.elapsedMs)}`+(running?` · ETA ${s.encodedMs>=s.totalMs?"Finalizing…":s.etaMs==null?"Calculating…":encodeEta(s.etaMs)}`:"");
 const size=`${s.state==="complete"?"Final output":s.state==="failed"||s.state==="cancelled"?"Output kept":s.state==="verifying"?"Output size":"Written"}: ${encodeSize(s.outputBytes)}`+(running?` · Estimated final size: ${s.projectedBytes==null?"Calculating…":"~"+encodeSize(s.projectedBytes)}`:"");
 status(`${s.state} · Timeline ${fmt(s.encodedMs)}/${fmt(s.totalMs)}\n${time}\n${size}\n${s.message}\n${s.directory}`);
 activeJob=["running","cancelling","verifying"].includes(s.state);$("cancel").hidden=s.state!=="running";if(activeJob)setTimeout(pollJob,750)
}catch(e){status(e);setTimeout(pollJob,2000)}}
$<HTMLInputElement>("name").onchange=e=>{project.name=(e.target as HTMLInputElement).value;change()};
$<HTMLInputElement>("crf").onchange=e=>{const selected=project.encoder.selected,value=Math.min(51,Math.max(encoderControls[selected].min,Math.floor(Number((e.target as HTMLInputElement).value)||0)));if(selected==="cpu")project.crf=value;else project.encoder[selected].quality=value;change();renderEncoderSettings()};
$<HTMLSelectElement>("preset").onchange=e=>{const selected=project.encoder.selected,preset=(e.target as HTMLSelectElement).value;if(selected==="cpu")project.preset=preset;else project.encoder[selected].preset=preset;change();renderEncoderSettings()};
$("cropDetect").onclick=()=>void run(async()=>{const b=$<HTMLButtonElement>("cropDetect");b.disabled=true;$("cropHint").textContent="Checking two samples per clip…";try{const r=await invoke<{crop:Crop|null;samples:number;message:string}>("detect_crop",{project,ffmpeg:ffmpeg()});$("cropHint").textContent=`${r.message} (${r.samples} samples)`;if(r.crop)setCropFields(r.crop)}finally{b.disabled=false}});
$("cropApply").onclick=()=>{const n=(id:string)=>Number($<HTMLInputElement>(id).value);project.crop={width:n("cw"),height:n("ch"),x:n("cx"),y:n("cy")};change();$("cropHint").textContent="Crop selected; export validates it against every source frame."};
$("cropClear").onclick=()=>{project.crop=null;setCropFields(null);change()};
function menuAction(action:(index:number)=>void){if(menuIndex>=0)action(menuIndex);menuIndex=-1;$("menu").hidden=true}
$("loop").onclick=()=>menuAction(i=>{const c=project.clips[i];c.repeats=Math.min(100,c.repeats+1);change()});
$("unloop").onclick=()=>menuAction(i=>{const c=project.clips[i];c.repeats=Math.max(1,c.repeats-1);change()});
$("top").onclick=()=>menuAction(i=>move(i,0));
$("rename").onclick=()=>menuAction(renameClip);
$("clipMenuDetails").onclick=()=>menuAction(showClipDetails);
$("trimClip").onclick=()=>menuAction(i=>{showClipDetails(i);$("clipPanel").querySelector<HTMLInputElement>('.trimSettings input')?.focus()});
$("toggleChapter").onclick=()=>menuAction(i=>{project.clips[i].chapter=!project.clips[i].chapter;change()});
$("clipDetails").onclick=()=>showClipDetails();
$("closeClip").onclick=()=>$<HTMLDialogElement>("clipDialog").close();
function renderTrackSettings(){
 const panel=$("trackSettings"),t=project.tracks;panel.replaceChildren();
 function language(label:string,value:string,set:(code:string)=>void,placeholder="Auto / preserve"){
  const input=document.createElement("input");input.value=value;input.placeholder=placeholder;input.maxLength=3;input.setAttribute("list","trackLanguages");input.setAttribute("aria-label",label);
  input.onchange=()=>{const code=input.value.trim().toLowerCase();if(code&&!/^[a-z]{3}$/.test(code)){input.setCustomValidity("Use a three-letter lowercase language code.");input.reportValidity();input.value=value;input.setCustomValidity("");return}input.value=code;set(code);value=code;change()};
  panel.append(field(label,input));
 }
 language("Video language",t.videoLanguage,code=>{t.videoLanguage=code});
 const title=document.createElement("input");title.value=t.videoTitle;title.maxLength=256;title.placeholder="Optional track title";title.setAttribute("aria-label","Video track title");title.onchange=()=>{t.videoTitle=title.value.trim();change()};panel.append(field("Video track title",title));
 language("Hardcoded subtitle language",t.hardSubtitleLanguage,code=>{t.hardSubtitleLanguage=code},"None / not specified");
 const hasAudio=project.clips.some(c=>c.streams.some(s=>s.codecType==="audio"));
 if(hasAudio)language("Audio language",t.audioLanguage,code=>{t.audioLanguage=code});
 else panel.append(text("p","No audio track in the currently imported media."));
 const subLanguages=[...new Set(project.clips.flatMap(c=>c.subtitles.map(s=>s.language)))].sort();
 if(!subLanguages.length)panel.append(text("p","No soft subtitle tracks attached."));
 for(const source of subLanguages)language("Soft subtitle · "+source,t.subtitleLanguages[source]??"",code=>{if(code)t.subtitleLanguages[source]=code;else delete t.subtitleLanguages[source]},"Preserve "+source);
 panel.append(text("h3","Burn subtitles into video"));
 const burn=t.burnIn,selectedLanguage=document.createElement("select");
 selectedLanguage.replaceChildren(new Option("Off (keep soft subtitles)",""),...subLanguages.map(code=>new Option(subtitleLabel(code),code)));
 if(burn.language&&!subLanguages.includes(burn.language))selectedLanguage.append(new Option("Missing language ("+burn.language+")",burn.language));
 selectedLanguage.value=burn.language;selectedLanguage.setAttribute("aria-label","Burn-in subtitle language");
 selectedLanguage.onchange=()=>{burn.language=selectedLanguage.value;if(burn.language)previewLanguage=burn.language;change();renderTrackSettings()};
 panel.append(field("Burn-in language",selectedLanguage));
 const font=document.createElement("input");font.type="text";font.value=burn.fontFamily;font.maxLength=80;font.setAttribute("aria-label","Subtitle font family");font.disabled=!burn.language;
 const families=document.createElement("datalist");families.id="subtitleFonts";for(const name of ["Arial","Verdana","Tahoma","Calibri","DejaVu Sans","Liberation Sans","Noto Sans","Noto Sans CJK JP","Segoe UI"])families.append(new Option(name));
 font.setAttribute("list",families.id);panel.append(families);
 font.onchange=()=>{const v=font.value.trim();if(!/^[A-Za-z0-9 ._-]{1,80}$/.test(v)){font.setCustomValidity("Use a simple font family name.");font.reportValidity();font.value=burn.fontFamily;font.setCustomValidity("");return}burn.fontFamily=v;font.value=v;change()};
 panel.append(field("Font family",font));
 const size=document.createElement("input");size.type="number";size.min="10";size.max="64";size.step="1";size.value=String(burn.fontSize);size.disabled=!burn.language;
 size.setAttribute("aria-label","Subtitle font size");size.onchange=()=>{if(!size.checkValidity()||!Number.isInteger(size.valueAsNumber)||size.valueAsNumber<10||size.valueAsNumber>64){size.reportValidity();size.value=String(burn.fontSize);return}burn.fontSize=size.valueAsNumber;change()};
 panel.append(field("Font size (relative)",size));
 const color=document.createElement("input");color.type="color";color.value=burn.color;color.disabled=!burn.language;color.setAttribute("aria-label","Subtitle text color");color.onchange=()=>{burn.color=color.value;change()};
 panel.append(field("Text color",color));
 panel.append(text("p","The selected language is permanently rendered with a black outline and omitted from soft tracks; other languages remain selectable. Preview uses approximate browser styling; installed fonts, libass layout, source cropping and renderer metrics may differ."));

}
$("encodeSettings").onclick=()=>{renderEncoderSettings();renderTrackSettings();$<HTMLDialogElement>("encodeDialog").showModal();void refreshEncoders()};
$("closeEncode").onclick=()=>$<HTMLDialogElement>("encodeDialog").close();
$("omit").onclick=()=>menuAction(i=>{project.clips.splice(i,1);resetPreview();change()});
document.addEventListener("pointerdown",e=>{if(!$("menu").contains(e.target as Node))$("menu").hidden=true});document.addEventListener("keydown",e=>{if(e.key==="Escape")$("menu").hidden=true});
// Only ordinary information/settings dialogs dismiss on the backdrop.
for(const id of ["clipDialog","encodeDialog","settingsDialog","changelogDialog"]){
 const dialog=$<HTMLDialogElement>(id);let outsideDown=false;
 const outside=(e:MouseEvent)=>{const r=dialog.getBoundingClientRect();return e.target===dialog&&(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)};
 dialog.addEventListener("pointerdown",e=>{outsideDown=e.button===0&&outside(e)});
 dialog.addEventListener("pointercancel",()=>{outsideDown=false});
 dialog.addEventListener("click",e=>{if(outsideDown&&outside(e)){e.preventDefault();e.stopPropagation();dialog.close()}outsideDown=false});
 dialog.addEventListener("close",()=>{outsideDown=false});
}
document.addEventListener("scroll",()=>{$("menu").hidden=true},true);
window.addEventListener("resize",()=>{$("menu").hidden=true});
$("playTimeline").onclick=toggleTimeline;
$("mutePreview").onclick=()=>{project.previewMuted=!project.previewMuted;dirty=true;syncMute();render()};
$<HTMLSelectElement>("previewSubtitle").onchange=e=>{previewLanguage=(e.target as HTMLSelectElement).value;clearPreviewSubtitles();syncPreviewSubtitles()};
$("fullscreenPreview").onclick=()=>void run(async()=>{if(document.fullscreenElement)await document.exitFullscreen();else await $("previewStage").requestFullscreen()});
$("exitFullscreen").onclick=()=>void run(async()=>{if(document.fullscreenElement)await document.exitFullscreen()});
document.addEventListener("fullscreenchange",()=>{const full=document.fullscreenElement===$("previewStage");$("fullscreenPreview").textContent=full?"Exit fullscreen":"Fullscreen";$("exitFullscreen").hidden=!full});
video().onclick=toggleTimeline;
$<HTMLInputElement>("playhead").oninput=e=>{if(!scrubbing){scrubbing=true;delete video().dataset.autoPlay;video().pause();renderPreviewCue()}position(Number((e.target as HTMLInputElement).value))};
$<HTMLInputElement>("playhead").onchange=e=>{scrubbing=false;seekTo(Number((e.target as HTMLInputElement).value),timelinePlaying)};
$<HTMLInputElement>("playhead").onpointercancel=()=>{scrubbing=false;seekTo(Number($<HTMLInputElement>("playhead").value),timelinePlaying)};
$<HTMLInputElement>("playhead").onkeydown=e=>{const step=({"ArrowRight":1000,"ArrowUp":1000,"ArrowLeft":-1000,"ArrowDown":-1000,"PageUp":10000,"PageDown":-10000} as Record<string,number>)[e.key];if(step!==undefined){e.preventDefault();seekTo(Number($<HTMLInputElement>("playhead").value)+step,timelinePlaying)}};
video().onloadedmetadata=()=>{const v=video();v.currentTime=Math.min(pendingSeek,v.duration);if(v.dataset.autoPlay){delete v.dataset.autoPlay;void v.play().catch(()=>{})}};
function advancePreview(){
 if(scrubbing||!timelinePlaying||selected<0)return;const c=project.clips[selected];if(!c)return;
 if(repetition+1<c.repeats)choose(selected,repetition+1,0,true);
 else if(selected+1<project.clips.length)choose(selected+1,0,0,true);
 else{timelinePlaying=false;video().pause();video().currentTime=Math.min(trimEnd(c)/1000,video().duration);position(duration());render()}
}
function updatePreviewPosition(){
 const v=video();renderPreviewCue();if(scrubbing||selected<0||!v.readyState||v.seeking)return;
 const c=project.clips[selected];if(!c)return;
 if(timelinePlaying&&v.currentTime*1000>=trimEnd(c)){advancePreview();return}
 position(previewPosition(c,v.currentTime));
}
let previewFrame:number|null=null;
function stopPreviewFrames(){if(previewFrame!==null){cancelAnimationFrame(previewFrame);previewFrame=null}}
function previewTick(){previewFrame=null;updatePreviewPosition();if(timelinePlaying&&!video().paused)previewFrame=requestAnimationFrame(previewTick)}
video().onplay=()=>{stopPreviewFrames();previewFrame=requestAnimationFrame(previewTick)};
video().onpause=()=>{if(video().paused){stopPreviewFrames();renderPreviewCue()}};
video().ontimeupdate=video().onseeked=updatePreviewPosition;
video().onseeking=renderPreviewCue;video().onloadeddata=()=>{syncBurnPreviewStyle();renderPreviewCue()};
new ResizeObserver(syncBurnPreviewStyle).observe($("previewStage"));
video().onended=()=>{if(video().ended)advancePreview()};
video().onerror=()=>{renderPreviewCue();if(selected<0)return;timelinePlaying=false;$("previewHint").textContent="Original decoder unavailable. Create a local low-resolution preview; source kept intact.";$("proxy").hidden=false;$("playTimeline").textContent="▶ Play timeline"};
$("proxy").onclick=()=>void run(async()=>{const i=selected,c=project.clips[i];if(!c)return;const b=$<HTMLButtonElement>("proxy");b.disabled=true;$("previewHint").textContent="Preparing a temporary local preview…";try{const proxy=await invoke<string>("clip_proxy",{path:c.path,durationMs:c.durationMs,ffmpeg:ffmpeg()});if(selected===i&&project.clips[i]===c){pendingSeek=Math.max(trimStart(c)/1000,Math.min(trimEnd(c)/1000,pendingSeek));video().src=convertFileSrc(proxy);video().load();$("previewHint").textContent="Local preview (720p maximum). Final render uses the original.";b.hidden=true}}finally{b.disabled=false}});
void getCurrentWindow().onCloseRequested(async e=>{
 if(saving||importing||downloadingTools||preparing||updating||activeJob||closing){
  e.preventDefault();if(!closing){const message="Finish the current save, import, tool setup or encode before closing.";status(message);importMessage(message,true)}return
 }
 if(dirty){e.preventDefault();closing=true;
  try{if(await canDiscard()){await getCurrentWindow().destroy();dirty=false}}
  catch(err){importMessage(String(err),true)}finally{closing=false}
 }
}).catch(e=>importMessage("Window close handler: "+e,true));
function compareVersion(a:string,b:string){const aa=a.split(".").map(Number),bb=b.split(".").map(Number);for(let i=0;i<3;i++){const n=(aa[i]||0)-(bb[i]||0);if(n)return n}return 0}
function renderUpdateStatus(message:string){
 const available=!!update,manual=portable&&!portableUpdater;
 $("buildBadge").textContent=`v${installedVersion} · ${installedChannel}${available?" → v"+update!.version:""}`;
 $("buildBadge").classList.toggle("available",available);
 $("buildBadge").title="Installed v"+installedVersion+(available?" · v"+update!.version+" available":"")+" · Left-click: changelog · Right-click: check";
 $("updateOffer").textContent=message;
 $("changes").textContent=message+(available&&update?.body?"\n"+update.body:"");
 $("installedVersion").textContent="Installed: v"+installedVersion;
 for(const id of ["install","changelogInstall"]){const b=$<HTMLButtonElement>(id);b.hidden=!available||manual||!signedBuild;b.disabled=checking||updating}
 for(const id of ["check","changelogCheck"])$<HTMLButtonElement>(id).disabled=!signedBuild||checking||updating;
}
async function checkUpdates(){
 if(checking||updating||!signedBuild)return;
 checking=true;renderUpdateStatus("Checking for updates…");
 try{if(update){await update.close().catch(()=>{});update=null}update=await check();
  renderUpdateStatus(update?`v${update.version} available${portable&&!portableUpdater?" · manual portable ZIP":""}`:"You’re up to date.");
 }catch(e){renderUpdateStatus("Update check unavailable: "+String(e))}
 finally{checking=false;for(const id of ["check","changelogCheck"])$<HTMLButtonElement>(id).disabled=!signedBuild||updating;for(const id of ["install","changelogInstall"])$<HTMLButtonElement>(id).disabled=updating}
 renderChangelog();
}
function renderChangelog(){
 const container=$("changelogList");container.replaceChildren();
 const onlyNew=$<HTMLInputElement>("onlyNew").checked;
 const list=releases.filter(r=>(installedChannel!=="stable"||!r.prerelease||r.version===installedVersion)&&(!onlyNew||compareVersion(r.version,installedVersion)>=0)).sort((a,b)=>compareVersion(b.version,a.version));
 for(const r of list){
  const comparison=compareVersion(r.version,installedVersion),entry=document.createElement("article");entry.className="releaseEntry"+(comparison===0?" current":comparison>0?" newer":"");
  const header=document.createElement("div");header.className="row wrap releaseHead";header.append(text("strong","v"+r.version),text("small",r.prerelease?"nightly":"stable"));
  if(comparison===0)header.append(text("span","Installed"));else if(comparison>0)header.append(text("span","Not installed"));
  header.append(text("small",r.date.slice(0,10)),button("GitHub ↗",()=>void run(async()=>{await invoke("open_release",{version:r.version})})));entry.append(header,text("h3",r.title||"Release notes"),text("pre",r.body||"No notes"));container.append(entry);
 }
 $("olderReleases").hidden=!historyMore;$<HTMLButtonElement>("olderReleases").disabled=historyLoading;
}
async function loadChangelog(reset=false){
 if(historyLoading)return;
 if(reset){historyPage=0;historyMore=false}
 historyLoading=true;$("historyStatus").textContent="Loading release notes from GitHub…";renderChangelog();
 try{const data=await invoke<{releases:ReleaseNote[];hasMore:boolean}>("release_history",{page:historyPage+1});
  const byVersion=new Map(releases.map(r=>[r.version,r]));for(const r of data.releases)byVersion.set(r.version,r);releases=[...byVersion.values()];historyPage++;historyMore=data.hasMore;$("historyStatus").textContent="";
 }catch(e){$("historyStatus").textContent="Using cached release history. "+String(e)}
 finally{historyLoading=false;renderChangelog()}
}
function openChangelog(){
 const dialog=$<HTMLDialogElement>("changelogDialog");if(!dialog.open)dialog.showModal();renderChangelog();
 if(!historyPage)void loadChangelog();void checkUpdates();
}
async function installUpdate(){
 if(!update||updating||checking||activeJob||preparing||saving||importing||downloadingTools)return;
 if(portable&&!portableUpdater)return;
 const offer=update;
 if(!await ask(`Install signed version ${offer.version} and restart?${dirty?" Your project will be saved first.":""}`))return;
 if(dirty&&!await saveProject())return;
 updating=true;const modal=$<HTMLDialogElement>("updateProgress");
 modal.showModal();$("updateProgressText").textContent="Downloading verified update…";const bar=$<HTMLProgressElement>("updateProgressBar");bar.removeAttribute("value");
 try{
  if(portable)await invoke("install_portable_update",{version:offer.version});
  else{let downloaded=0,total:number|undefined;await offer.downloadAndInstall(e=>{
   if(e.event==="Started"){total=e.data.contentLength;downloaded=0;$("updateProgressText").textContent="Downloading update…"}
   if(e.event==="Progress"){downloaded+=e.data.chunkLength;if(total)bar.value=downloaded/total*100}
   if(e.event==="Finished"){$("updateProgressText").textContent="Verified download; installing…";bar.value=100}
  });await relaunch()}
 }catch(e){updating=false;modal.close();renderUpdateStatus("Update failed: "+String(e));status(e)}
}
void listen<{message:string;downloaded:number;total:number|null}>("portable-update-progress",({payload})=>{
 $("updateProgressText").textContent=payload.message;const p=$<HTMLProgressElement>("updateProgressBar");
 if(payload.total)p.value=payload.downloaded/payload.total*100;else p.removeAttribute("value");
});
$<HTMLDialogElement>("updateProgress").oncancel=e=>e.preventDefault();
$("buildBadge").onclick=openChangelog;$("buildBadge").oncontextmenu=e=>{e.preventDefault();void checkUpdates()};
$("closeChangelog").onclick=()=>$<HTMLDialogElement>("changelogDialog").close();
$<HTMLInputElement>("onlyNew").onchange=renderChangelog;$("olderReleases").onclick=()=>void loadChangelog();
$("check").onclick=$("changelogCheck").onclick=()=>void checkUpdates();
$("install").onclick=$("changelogInstall").onclick=()=>void run(installUpdate);
void run(async()=>{
 installedVersion=await getVersion();installedChannel=await invoke<string>("release_channel");signedBuild=await invoke<boolean>("signing_enabled");portable=await invoke<boolean>("portable_mode");portableUpdater=await invoke<boolean>("portable_update_supported");projectsDir=await invoke<string>("project_directory");void refreshSavedProjects().catch(e=>status("Could not list saved projects: "+e));
 $("version").textContent=`${installedVersion} · ${installedChannel}${portable?" · portable":""} · ${signedBuild?"signed release":"unsigned development"}`;
 renderUpdateStatus(signedBuild?"Ready to check for updates.":"Unsigned development build. Updates are disabled.");
 const outcome=await invoke<string|null>("portable_update_result");if(outcome)status(outcome);
 if(signedBuild)void checkUpdates();
});
syncFields();refreshRecent();render();
