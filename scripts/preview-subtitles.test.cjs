// Browser regression of the actual built UI, with a synthetic Tauri IPC fixture.
const { chromium }=require('playwright');
const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path'),http=require('node:http');
const {execFileSync}=require('node:child_process');
const root=fs.mkdtempSync(path.join(os.tmpdir(),'shipwright-subtitle-preview-'));
const dist=path.resolve(__dirname,'../dist');
const mime={'.html':'text/html','.js':'text/javascript','.css':'text/css','.webm':'video/webm','.png':'image/png'};
let browser,server,page;
(async()=>{
 for(const [n,color] of [[1,'blue'],[2,'darkgreen']])execFileSync('ffmpeg',['-v','error','-f','lavfi','-i',`color=c=${color}:s=640x360:r=30:d=3`,'-c:v','libvpx-vp9','-an',path.join(root,'clip'+n+'.webm')]);
 execFileSync('ffmpeg',['-v','error','-f','lavfi','-i','color=c=orange:s=128x96','-frames:v','1','-threads','1',path.join(root,'art.png')]);
 for(const [n,color] of [[1,'blue'],[2,'darkgreen']])execFileSync('ffmpeg',['-v','error','-f','lavfi','-i',`color=c=${color}:s=640x360`,'-frames:v','1','-threads','1',path.join(root,'clip'+n+'.png')]);
 server=http.createServer((req,res)=>{
  const url=new URL(req.url,'http://127.0.0.1').pathname;
  const file=/^\/(?:clip[12]\.(?:webm|png)|art\.png)$/.test(url)?path.join(root,path.basename(url)):path.resolve(dist,'.'+(url==='/'?'/index.html':url));
  if(!(file.startsWith(dist+path.sep)||file.startsWith(root+path.sep))||!fs.existsSync(file)||!fs.statSync(file).isFile()){res.writeHead(404).end();return}
  const size=fs.statSync(file).size,type=mime[path.extname(file)]??'application/octet-stream';
  const range=/^bytes=(\d+)-(\d*)$/.exec(req.headers.range??'');
  if(range){const start=Number(range[1]),end=Math.min(size-1,range[2]?Number(range[2]):size-1);if(start>end){res.writeHead(416,{'Content-Range':'bytes */'+size}).end();return}res.writeHead(206,{'Content-Type':type,'Content-Length':end-start+1,'Content-Range':`bytes ${start}-${end}/${size}`,'Accept-Ranges':'bytes'});fs.createReadStream(file,{start,end}).pipe(res);return}
  res.writeHead(200,{'Content-Type':type,'Content-Length':size,'Accept-Ranges':'bytes'});fs.createReadStream(file).pipe(res);
 });
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 browser=await chromium.launch({executablePath:process.env.CHROME_PATH||undefined,headless:true,args:['--no-sandbox']});
 page=await browser.newPage({viewport:{width:1360,height:920}});const errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.addInitScript(()=>{
  const mk=(n,langs)=>({path:'/scene_loop'+(n===1?'A':'B')+'.webm',label:'Synthetic '+n,durationMs:3000,trimStartMs:500,trimEndMs:2500,repeats:2,chapter:true,streams:[{codecType:'video',codecName:'vp9',width:640,height:360,rFrameRate:'30/1',pixFmt:'yuv420p'}],subtitles:langs.map(l=>({path:'/clip'+n+'.'+l+'.srt',language:l})),warnings:[]});
  const clips=[mk(1,['zho','eng']),mk(2,['zho'])];let seq=0,jobPoll=0,samplePoll=-1,sampleCount=0,firstSample=null;
  window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>++seq,unregisterCallback:()=>{},convertFileSrc:p=>p.replace('/scene_loopA.webm','/clip1.webm').replace('/scene_loopB.webm','/clip2.webm'),
  invoke:async(cmd,args)=>{
    if(cmd.includes('plugin:dialog|open'))return args?.options?.directory?'/synthetic-job':args?.options?.filters?.some(f=>f.extensions?.includes('png'))?'/art.png':['/clip1.webm','/clip2.webm'];
    if(cmd==='select_cover_art'){if(args.path!=='/art.png')throw Error('Unexpected cover path');return {path:args.path}}
    if(cmd.includes('plugin:dialog|message'))return 'Yes';
    if(cmd==='check_tools')return {ffmpeg:'ffmpeg',ffprobe:'ffprobe',ffmpegOk:true,ffprobeOk:true,canDownload:false};
    if(cmd==='import_clips')return {clips,sourceDirectory:'/synthetic',unmatchedSubtitles:[],errors:[]};
    if(cmd==='preview_subtitles'){
      await new Promise(r=>setTimeout(r,args.language==='eng'?75:10));
      const out=[];let cursor=0;
      const full=args.project.clips.reduce((n,c)=>n+((c.trimEndMs??c.durationMs)-(c.trimStartMs??0))*c.repeats,0);
      for(const c of args.project.clips){
        const start=c.trimStartMs??0,end=c.trimEndMs??c.durationMs;
        for(let i=0;i<c.repeats;i++){
          if(c.subtitles.some(s=>s.language===args.language)){
            for(const [a,b,t] of [[500,1500,args.language==='eng'?'English synthetic cue':'Chinese synthetic cue'],[2000,3466,'End caption']]){
              const x=cursor+Math.max(a,start)-start,y=Math.min(full,cursor+Math.min(b,end<c.durationMs?end:Infinity)-start);
              if(x<y)out.push([x,y,t]);
            }
          }
          cursor+=end-start;
        }
      }
      return out.sort((a,b)=>a[0]-b[0]);
    }
    if(cmd==='clip_proxy'||cmd==='clip_thumbnail')return '/clip1.webm';
    if(cmd==='detect_encoders'){window.lastProbeFps=args.outputFps;return [{encoder:'cpu',available:true}]};if(cmd==='list_projects')return [];
    if(cmd==='export_job'){if(args.project.tracks.coverArt!==null)throw Error('Cleared cover remained in export');return {directory:'/synthetic-job',args:[],durationMs:4000,languages:['eng','zho']}};
    if(cmd==='start_sample'){
      const key=JSON.stringify([args.startMs,args.lengthMs,args.selectedClip,args.project.clips,args.project.crop,args.project.tracks]);
      if(firstSample!==null&&firstSample!==key)throw Error("Sample interval/settings drift");
      firstSample=key;
      if(args.project.crf!==[20,24,24][sampleCount])throw Error("Unexpected sample quality");
      if(args.project.outputFps!==['60/1','30/1','60/1'][sampleCount])throw Error('Unexpected sample output frame rate');
      if(args.project.denoise!==['off','light','medium'][sampleCount])throw Error('Unexpected denoise setting');
      sampleCount++;samplePoll=0;
      return {directory:'/sample-job-'+sampleCount,startMs:0,durationMs:2000,fullDurationMs:4000,sourceBytes:16*1024**2}
    }
    if(cmd==='sample_result'){samplePoll=-1;return {video:'/clip1.webm',frame:sampleCount===1?'/clip1.png':'/clip2.png',durationMs:2000}}
    if(cmd==='clear_samples'){firstSample=null;return null}
    if(cmd==='encode_status'&&samplePoll>=0)return {state:samplePoll++<1?'running':'complete',encodedMs:2000,totalMs:2000,directory:'/sample-job-'+sampleCount,message:'Sample complete',elapsedMs:1250,etaMs:null,outputBytes:(sampleCount===1?2:1)*1024**2,projectedBytes:null};
    if(cmd==='start_encode'){jobPoll=0;return null}
    if(cmd==='encode_status')return jobPoll++<2?{state:'running',encodedMs:1000,totalMs:4000,directory:'/synthetic-job',message:'Encoding synthetic fixture',elapsedMs:4000,etaMs:12000,outputBytes:2*1024**2,projectedBytes:8*1024**2}:{state:'complete',encodedMs:4000,totalMs:4000,directory:'/synthetic-job',message:'Complete',elapsedMs:15000,etaMs:null,outputBytes:7*1024**2,projectedBytes:null};
    if(cmd==='release_channel')return 'nightly';if(cmd.includes('plugin:app|version'))return '0.1.12';
    if(cmd==='project_directory')return '/synthetic';if(cmd==='portable_update_result')return null;
    if(cmd==='signing_enabled'||cmd==='portable_mode'||cmd==='portable_update_supported')return false;
    if(cmd.startsWith('plugin:event|'))return ++seq;return null;
  }};
  window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
 });
 await page.goto('http://127.0.0.1:'+server.address().port);await page.locator('#importFiles').click();await page.waitForFunction(()=>document.querySelector('#previewSubtitle').value==='eng'&&document.querySelector('#video').readyState>=1);
 const video=page.locator('#video'),caption=page.locator('#previewCaption');const seek=async t=>{await video.evaluate((v,t)=>{v.currentTime=t},t);await page.waitForFunction(t=>{const v=document.querySelector('#video');return v.readyState>=2&&!v.seeking&&Math.abs(v.currentTime-t)<.06},t)};
 const waitCaption=async text=>{await page.waitForFunction(t=>!document.querySelector('#previewCaption').hidden&&document.querySelector('#previewCaption').textContent===t,text);assert.equal(await caption.textContent(),text)};
 await seek(.7);await waitCaption('English synthetic cue');
 await page.locator('#encodeSettings').click();
 assert.equal(await page.locator('#coverArtPreview').isVisible(),false);
 await page.locator('#chooseCoverArt').click();
 await page.waitForFunction(()=>{const i=document.querySelector('#coverArtPreview');return !i.hidden&&i.complete&&i.naturalWidth===128});
 assert.match(await page.locator('#coverArtStatus').textContent(),/art\.png/);
 await page.locator('#clearCoverArt').click();
 assert.equal(await page.locator('#coverArtPreview').isVisible(),false);
 assert.match(await page.locator('#coverArtStatus').textContent(),/No cover art/);
 console.log('PASS: optional cover picker, local preview and clear');
 const fps=page.getByRole('combobox',{name:'Output frame rate'});
 assert.equal(await fps.inputValue(),'original');
 await page.waitForFunction(()=>window.lastProbeFps==='30/1'&&document.querySelector('#outputFpsHint').textContent.includes('30 fps (source nominal)'));
 await fps.selectOption('60000/1001');
 await page.waitForFunction(()=>window.lastProbeFps==='60000/1001'&&document.querySelector('#encoderStatus').textContent.includes('59.94'));
 await fps.selectOption('120/1');
 await page.waitForFunction(()=>window.lastProbeFps==='120/1'&&document.querySelector('#encoderStatus').textContent.includes('120 fps'));
 await fps.selectOption('60/1');
 const burnLanguage=page.getByRole('combobox',{name:'Burn-in subtitle language'});
 assert.equal(await burnLanguage.inputValue(),'');
 await burnLanguage.selectOption('eng');
 const font=page.locator('input[aria-label="Subtitle font family"]');
 await font.fill('DejaVu Sans');await font.press('Tab');
 const size=page.getByRole('spinbutton',{name:'Subtitle font size'});
 await size.fill('32');await size.press('Tab');
 await page.locator('input[aria-label="Subtitle text color"]').evaluate(el=>{el.value='#ffcc33';el.dispatchEvent(new Event('change',{bubbles:true}))});
 await page.locator('#closeEncode').click();
 await waitCaption('English synthetic cue');
 assert.equal(await caption.evaluate(el=>getComputedStyle(el).color),'rgb(255, 204, 51)');
 assert.match(await caption.evaluate(el=>getComputedStyle(el).fontFamily),/DejaVu Sans/);
 assert.equal(await caption.evaluate(el=>el.classList.contains('burnedPreview')),true);
 await page.locator('#encodeSettings').click();await burnLanguage.selectOption('');await page.locator('#closeEncode').click();
 assert.equal(await caption.evaluate(el=>el.classList.contains('burnedPreview')),false);
 console.log('PASS: optional burn-in language, style controls, matching preview and disabled state');

 const windowedFont=await caption.evaluate(el=>parseFloat(getComputedStyle(el).fontSize));
 await page.locator('#fullscreenPreview').click();await page.waitForFunction(()=>document.fullscreenElement?.id==='previewStage');await waitCaption('English synthetic cue');
 await page.waitForFunction(previous=>parseFloat(getComputedStyle(document.querySelector('#previewCaption')).fontSize)>previous*1.2,windowedFont);
 await page.locator('#exitFullscreen').click();await page.waitForFunction(()=>!document.fullscreenElement);
 await page.waitForFunction(previous=>Math.abs(parseFloat(getComputedStyle(document.querySelector('#previewCaption')).fontSize)-previous)<1,windowedFont);
 if(process.env.SHIPWRIGHT_PREVIEW_SCREENSHOT)await page.screenshot({path:process.env.SHIPWRIGHT_PREVIEW_SCREENSHOT});
 await page.selectOption('#previewSubtitle','zho');await waitCaption('Chinese synthetic cue');
 await page.selectOption('#previewSubtitle','off');assert.equal(await caption.isVisible(),false);
 await page.selectOption('#previewSubtitle','eng');await waitCaption('English synthetic cue');
 await page.locator('.clipRow[data-index="1"] .orderThumb').click();await page.waitForFunction(()=>document.querySelector('#previewSubtitleStatus').textContent.includes('No English'));
 assert.equal(await caption.isVisible(),false);
 await page.selectOption('#previewSubtitle','zho');await page.waitForFunction(()=>document.querySelector('#video').readyState>=2);await seek(.7);await waitCaption('Chinese synthetic cue');
 // Seek into repeat 2 of the first clip. Its source clock must again show the correct cue.
 await page.locator('#playhead').evaluate(el=>{el.value='2300';el.dispatchEvent(new Event('input'));el.dispatchEvent(new Event('change'))});
 await page.waitForFunction(()=>document.querySelector('#video').src.endsWith('clip1.webm')&&document.querySelector('#video').readyState>=2&&Math.abs(document.querySelector('#video').currentTime-.8)<.08&&!document.querySelector('#video').seeking);
 await waitCaption('Chinese synthetic cue');
 await seek(1.7);await page.waitForFunction(()=>document.querySelector('#previewCaption').hidden);
 const names=()=>page.locator('.clipRow .clipName').allTextContents();
 await page.locator('#repeatGroups').click();await page.waitForFunction(()=>document.querySelectorAll('.clipRow').length===4);
 assert.deepEqual(await names(),['Synthetic 1','Synthetic 2','Synthetic 1','Synthetic 2']);
 assert.equal(await page.locator('#repeatGroups').isDisabled(),true);
 await page.locator('.clipRow[data-index="2"] .orderThumb').click({modifiers:['Control']});
 assert.equal(await page.locator('#selectionCount').textContent(),'1 selected');
 await page.locator('#removeSelected').click();await page.waitForFunction(()=>document.querySelectorAll('.clipRow').length===3);
 assert.deepEqual(await names(),['Synthetic 1','Synthetic 2','Synthetic 2']);
 await page.locator('#resetLoops').click();await page.waitForFunction(()=>document.querySelectorAll('.clipRow').length===2);
 assert.deepEqual(await names(),['Synthetic 1','Synthetic 2']);assert.equal(await page.locator('#resetLoops').isDisabled(),true);
 await page.locator('#encodeSettings').click();
 await page.locator('#sampleComparison > summary').click();
 await page.locator('#sampleSource').selectOption('timeline');
 assert.equal(await page.locator('#denoise').inputValue(),'off');
 await page.locator('#startSample').click();
 await page.waitForFunction(()=>document.querySelectorAll('.sampleCard').length===1);
 assert.match(await page.locator('.sampleCard').first().textContent(),/Estimated full size: ~4.0 MiB.*75% smaller/s);
 assert.equal(await page.locator('#sampleSource').isDisabled(),true);
 await page.locator('#crf').fill('24');await page.locator('#crf').press('Tab');
 await page.locator('#denoise').selectOption('light');
 await fps.selectOption('30/1');await page.waitForFunction(()=>window.lastProbeFps==='30/1'&&document.querySelector('#encoderStatus').textContent.includes('30 fps'));
 await page.locator('#startSample').click();
 await page.waitForFunction(()=>document.querySelectorAll('.sampleCard').length===2);
 assert.match(await page.locator('.sampleCard').nth(1).textContent(),/Estimated full size: ~2.0 MiB.*88% smaller/s);
 assert.match(await page.locator('.sampleCard').nth(1).textContent(),/30 fps/);
 await page.waitForFunction(()=>Array.from(document.querySelectorAll('.sampleCard video')).every(v=>v.readyState>=1));
 await page.locator('#sampleSeek').evaluate(el=>{el.value='400';el.dispatchEvent(new Event('input'))});
 await page.waitForFunction(()=>Array.from(document.querySelectorAll('.sampleCard video')).every(v=>Math.abs(v.currentTime-.4)<.08));
 assert.match(await page.locator('.sampleCard').nth(1).textContent(),/Denoise light/);
 await page.locator('#showDifference').click();
 await page.waitForFunction(()=>document.querySelector('#differenceStatus').textContent.includes('Different nominal frame rates'));
 await page.locator('#denoise').selectOption('medium');
 await fps.selectOption('60/1');await page.waitForFunction(()=>window.lastProbeFps==='60/1'&&document.querySelector('#encoderStatus').textContent.includes('60 fps'));
 await page.locator('#startSample').click();
 await page.waitForFunction(()=>document.querySelectorAll('.sampleCard').length===3);
 assert.match(await page.locator('.sampleCard').nth(2).textContent(),/Denoise medium/);
 await page.locator('#differenceB').selectOption('2');await page.locator('#showDifference').click();
 await page.waitForFunction(()=>document.querySelectorAll('#differenceView img').length===2);
 assert.equal(await page.locator('#differenceView img').nth(1).evaluate(el=>getComputedStyle(el).mixBlendMode),'difference');
 assert.match(await page.locator('#differenceStatus').textContent(),/640×360/);
 assert.deepEqual(await names(),['Synthetic 1','Synthetic 2']);
 await page.locator('#clearSamples').click();await page.waitForFunction(()=>document.querySelectorAll('.sampleCard').length===0);
 assert.equal(await page.locator('#sampleSource').isDisabled(),false);
 assert.equal(await page.locator('#sampleDifference').isVisible(),false);
 await page.locator('#closeEncode').click();
 console.log('PASS: same interval and baseline settings across two independent sample encodes, measured size comparison, clear without timeline edits.');
 await page.locator('#export').click();await page.waitForFunction(()=>!document.querySelector('#encode').disabled);
 await page.locator('#encode').click();await page.waitForFunction(()=>document.querySelector('#status').textContent.includes('Estimated final size: ~8.0 MiB'));
 assert.match(await page.locator('#status').textContent(),/Elapsed 00:00:04 · ETA ~00:00:12/);
 assert.match(await page.locator('#status').textContent(),/Written: 2.0 MiB/);
 await page.waitForFunction(()=>document.querySelector('#status').textContent.includes('Final output: 7.0 MiB'));
 assert.doesNotMatch(await page.locator('#status').textContent(),/Estimated final size/);
 console.log('PASS: live encode elapsed/ETA, written/projected size and final measured size UI.');
 // A cue extends past the natural (not trimmed) boundary and survives seeking into the next clip.
 await page.locator('.clipRow[data-index="0"] .orderThumb').click();
 await page.locator('#clipDetails').click();await page.getByRole('button',{name:'Reset trim'}).click();await page.locator('#closeClip').click();
 await page.selectOption('#previewSubtitle','eng');await page.waitForFunction(()=>document.querySelector('#video').readyState>=2);await seek(2.8);await waitCaption('End caption');
 await page.locator('.clipRow[data-index="1"] .orderThumb').click();
 await page.waitForFunction(()=>document.querySelector('#video').src.endsWith('clip2.webm')&&document.querySelector('#video').readyState>=2);
 await seek(.7);await waitCaption('End caption');
 await seek(1.1);await page.waitForFunction(()=>document.querySelector('#previewCaption').hidden);
 console.log('PASS: a cue survives a natural boundary, including seek into the following clip.');
 await page.locator('#selectVisible').click();assert.equal(await page.locator('#selectionCount').textContent(),'2 selected');
 await page.locator('#removeSelected').click();await page.waitForFunction(()=>document.querySelectorAll('.clipRow').length===0);
 assert.deepEqual(errors,[]);console.log('PASS: built UI subtitle rendering, English default, language switch, Off, missing clip, trimmed repeat seek, inactive cues cleared.');
 console.log('PASS: explicit angle groups A,B,A,B; unique selection, bulk remove, reset loops, remove all without source deletion.');
})().catch(async e=>{console.error(e);if(page){console.error('Synthetic preview state',await page.evaluate(()=>{const v=document.querySelector('#video');return {src:v?.src,time:v?.currentTime,ready:v?.readyState,error:v?.error?.message,seeking:v?.seeking,language:document.querySelector('#previewSubtitle')?.value,caption:document.querySelector('#previewCaption')?.textContent,captionHidden:document.querySelector('#previewCaption')?.hidden,subtitleStatus:document.querySelector('#previewSubtitleStatus')?.textContent,importStatus:document.querySelector('#importStatus')?.textContent,rows:document.querySelectorAll('.clipRow').length}}).catch(()=>null));if(process.env.SHIPWRIGHT_PREVIEW_SCREENSHOT)await page.screenshot({path:process.env.SHIPWRIGHT_PREVIEW_SCREENSHOT}).catch(()=>{})}process.exitCode=1}).finally(async()=>{if(browser)await browser.close();if(server)await new Promise(resolve=>server.close(resolve));fs.rmSync(root,{recursive:true,force:true})});

