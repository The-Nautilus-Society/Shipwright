// Browser regression of the actual built UI, with a synthetic Tauri IPC fixture.
const { chromium }=require('playwright');
const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path'),http=require('node:http');
const {execFileSync}=require('node:child_process');
const root=fs.mkdtempSync(path.join(os.tmpdir(),'shipwright-subtitle-preview-'));
const dist=path.resolve(__dirname,'../dist');
const mime={'.html':'text/html','.js':'text/javascript','.css':'text/css','.webm':'video/webm'};
let browser,server;
(async()=>{
 for(const [n,color] of [[1,'blue'],[2,'darkgreen']])execFileSync('ffmpeg',['-v','error','-f','lavfi','-i',`color=c=${color}:s=640x360:r=30:d=3`,'-c:v','libvpx-vp9','-an',path.join(root,'clip'+n+'.webm')]);
 server=http.createServer((req,res)=>{
  const url=new URL(req.url,'http://127.0.0.1').pathname;
  const file=/^\/clip[12]\.webm$/.test(url)?path.join(root,path.basename(url)):path.resolve(dist,'.'+(url==='/'?'/index.html':url));
  if(!(file.startsWith(dist+path.sep)||file.startsWith(root+path.sep))||!fs.existsSync(file)||!fs.statSync(file).isFile()){res.writeHead(404).end();return}
  res.writeHead(200,{'Content-Type':mime[path.extname(file)]??'application/octet-stream','Content-Length':fs.statSync(file).size});fs.createReadStream(file).pipe(res);
 });
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 browser=await chromium.launch({executablePath:process.env.CHROME_PATH||undefined,headless:true,args:['--no-sandbox']});
 const page=await browser.newPage({viewport:{width:1360,height:920}});const errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.addInitScript(()=>{
  const mk=(n,langs)=>({path:'/clip'+n+'.webm',label:'Synthetic '+n,durationMs:3000,trimStartMs:500,trimEndMs:2500,repeats:2,chapter:true,streams:[{codecType:'video',codecName:'vp9',width:640,height:360,rFrameRate:'30/1',pixFmt:'yuv420p'}],subtitles:langs.map(l=>({path:'/clip'+n+'.'+l+'.srt',language:l})),warnings:[]});
  const clips=[mk(1,['zho','eng']),mk(2,['zho'])];let seq=0;
  window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>++seq,unregisterCallback:()=>{},convertFileSrc:p=>p,
  invoke:async(cmd,args)=>{
    if(cmd.includes('plugin:dialog|open'))return ['/clip1.webm','/clip2.webm'];
    if(cmd==='check_tools')return {ffmpeg:'ffmpeg',ffprobe:'ffprobe',ffmpegOk:true,ffprobeOk:true,canDownload:false};
    if(cmd==='import_clips')return {clips,sourceDirectory:'/synthetic',unmatchedSubtitles:[],errors:[]};
    if(cmd==='preview_subtitles'){await new Promise(r=>setTimeout(r,args.path.includes('eng')?75:10));if(args.durationMs!==3000||args.trimStartMs!==500||args.trimEndMs!==2500)throw Error('wrong source trim range');return [[500,1500,args.path.includes('.eng.')?'English synthetic cue':'Chinese synthetic cue'],[2000,2500,'End caption']]}
    if(cmd==='clip_proxy'||cmd==='clip_thumbnail')return '/clip1.webm';
    if(cmd==='detect_encoders'||cmd==='list_projects')return [];
    if(cmd==='release_channel')return 'nightly';if(cmd.includes('plugin:app|version'))return '0.1.12';
    if(cmd==='project_directory')return '/synthetic';if(cmd==='portable_update_result')return null;
    if(cmd==='signing_enabled'||cmd==='portable_mode'||cmd==='portable_update_supported')return false;
    if(cmd.startsWith('plugin:event|'))return ++seq;return null;
  }};
  window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
 });
 await page.goto('http://127.0.0.1:'+server.address().port);await page.locator('#importFiles').click();await page.waitForFunction(()=>document.querySelector('#previewSubtitle').value==='eng'&&document.querySelector('#video').textTracks.length===1&&document.querySelector('#video').textTracks[0].mode==='showing');
 const video=page.locator('#video');const seek=async t=>{await video.evaluate((v,t)=>{v.currentTime=t},t);await page.waitForFunction(t=>{const v=document.querySelector('#video');return !v.seeking&&Math.abs(v.currentTime-t)<.06},t)};
 const cue=()=>video.evaluate(v=>Array.from(v.textTracks[0]?.activeCues??[]).map(c=>c.text));
 await seek(.7);await page.waitForFunction(()=>Array.from(document.querySelector('#video').textTracks[0].activeCues??[]).some(c=>c.text==='English synthetic cue'));
 assert.deepEqual(await cue(),['English synthetic cue']);
 if(process.env.SHIPWRIGHT_PREVIEW_SCREENSHOT)await page.screenshot({path:process.env.SHIPWRIGHT_PREVIEW_SCREENSHOT});
 await page.selectOption('#previewSubtitle','zho');await page.waitForFunction(()=>Array.from(document.querySelector('#video').textTracks[0].activeCues??[]).some(c=>c.text==='Chinese synthetic cue'));assert.deepEqual(await cue(),['Chinese synthetic cue']);
 await page.selectOption('#previewSubtitle','off');assert.equal(await video.evaluate(v=>v.textTracks[0].mode),'disabled');
 await page.selectOption('#previewSubtitle','eng');await page.waitForFunction(()=>document.querySelector('#video').textTracks[0].mode==='showing');
 await page.locator('.clipRow[data-index="1"] .clipText').click();await page.waitForFunction(()=>document.querySelector('#previewSubtitleStatus').textContent.includes('No English'));
 assert.equal(await video.evaluate(v=>v.textTracks[0].mode),'disabled');
 await page.selectOption('#previewSubtitle','zho');await page.waitForFunction(()=>document.querySelector('#video').readyState>0);await seek(.7);await page.waitForFunction(()=>Array.from(document.querySelector('#video').textTracks[0].activeCues??[]).some(c=>c.text==='Chinese synthetic cue'));
 // Seek into repeat 2 of the first clip. Its source clock must again show the correct cue.
 await page.locator('#playhead').evaluate(el=>{el.value='2300';el.dispatchEvent(new Event('input'));el.dispatchEvent(new Event('change'))});
 await page.waitForFunction(()=>document.querySelector('#video').src.endsWith('clip1.webm')&&Math.abs(document.querySelector('#video').currentTime-.8)<.08&&!document.querySelector('#video').seeking);
 await page.waitForFunction(()=>Array.from(document.querySelector('#video').textTracks[0].activeCues??[]).some(c=>c.text==='Chinese synthetic cue'));
 await seek(1.7);await page.waitForFunction(()=>document.querySelector('#video').textTracks[0].activeCues.length===0);
 assert.deepEqual(errors,[]);console.log('PASS: built UI native subtitle cues, English default, language switch, Off, missing clip, trimmed repeat seek, inactive cues cleared.');
})().catch(e=>{console.error(e);process.exitCode=1}).finally(async()=>{if(browser)await browser.close();if(server)await new Promise(resolve=>server.close(resolve));fs.rmSync(root,{recursive:true,force:true})});

