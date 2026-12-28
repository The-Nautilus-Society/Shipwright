// Built UI test: updater and release-history IPC fixtures, never installs.
const {chromium}=require('playwright'),assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),http=require('node:http');
const dist=path.resolve(__dirname,'../dist');
let server,browser,page;
(async()=>{
 server=http.createServer((req,res)=>{
  const file=path.resolve(dist,'.'+(req.url==='/'?'/index.html':new URL(req.url,'http://localhost').pathname));
  if(!file.startsWith(dist+path.sep)||!fs.existsSync(file)||!fs.statSync(file).isFile()){res.writeHead(404).end();return}
  res.setHeader('Content-Type',{'.html':'text/html','.js':'text/javascript','.css':'text/css'}[path.extname(file)]??'application/octet-stream');
  fs.createReadStream(file).pipe(res);
 });
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 browser=await chromium.launch({executablePath:process.env.CHROME_PATH||undefined,headless:true,args:['--no-sandbox']});
 page=await browser.newPage({viewport:{width:1360,height:920}});
 await page.addInitScript(()=>{
  window.fixture={historyCalls:0,checkCalls:0,phase:'first',installs:0};
  let seq=0;
  window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>++seq,unregisterCallback:()=>{},convertFileSrc:p=>p,invoke:async(cmd,args)=>{
   const f=window.fixture;
   if(cmd==='release_channel')return 'nightly';
   if(cmd.includes('plugin:app|version'))return '0.1.14';
   if(cmd==='signing_enabled'||cmd==='portable_mode'||cmd==='portable_update_supported')return true;
   if(cmd==='project_directory')return '/fixture';
   if(cmd==='list_projects')return [];
   if(cmd==='check_tools')return {ffmpeg:'ffmpeg',ffprobe:'ffprobe',ffmpegOk:true,ffprobeOk:true,canDownload:false};
   if(cmd==='detect_encoders')return [{encoder:'cpu',available:true}];
   if(cmd==='plugin:updater|check'){
    f.checkCalls++;
    if(f.phase==='error')throw Error('Simulated offline check');
    if(f.phase==='current')return null;
    return {rid:++seq,currentVersion:'0.1.14',version:'0.1.15',date:'2026-12-29T00:00:00Z',body:'Offer notes before API indexing',rawJson:{}};
   }
   if(cmd==='release_history'){
    f.historyCalls++;
    if(f.phase==='first')throw Error('Simulated GitHub API unavailable');
    assertPage(args.page);
    return {releases:[
     {version:'0.1.16',date:'2026-12-30',title:'Published later',body:'Published but not offered on this platform',prerelease:true},
     {version:'0.1.15',date:'2026-12-29',title:'Published offer',body:'Full published notes',prerelease:true},
     {version:'0.1.14',date:'2026-12-28',title:'Installed',body:'Installed notes',prerelease:true},
     {version:'0.1.13',date:'2026-12-28',title:'Older',body:'Older notes',prerelease:true}
    ],hasMore:false};
   }
   if(cmd.includes('install')||cmd.includes('download_and_install')){f.installs++;throw Error('Fixture forbids installation')}
   if(cmd.startsWith('plugin:event|'))return ++seq;
   return null;
  }};
  function assertPage(page){if(page!==1)throw Error('Expected refreshed first release-history page')}
  window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
 });
 await page.goto('http://127.0.0.1:'+server.address().port);
 await page.waitForFunction(()=>!document.querySelector('#updateAvailable').hidden);
 assert.match(await page.locator('#buildBadge').textContent(),/v0\.1\.14.*v0\.1\.15/);
 await page.locator('#updateAvailable').click();
 await page.waitForFunction(()=>document.querySelector('#historyStatus').textContent.includes('Using cached'));
 assert.match(await page.locator('#changelogList').textContent(),/Offer notes before API indexing/);
 assert.match(await page.locator('#changelogList').textContent(),/Update available · Not installed/);
 assert.equal(await page.locator('#changelogInstall').isVisible(),true);
 await page.locator('#closeChangelog').click();
 await page.evaluate(()=>{window.fixture.phase='published'});
 await page.locator('#whatsNew').click();
 await page.waitForFunction(()=>document.querySelector('#changelogList').textContent.includes('Full published notes'));
 assert.match(await page.locator('#changelogList').textContent(),/Published but not offered on this platform/);
 assert.doesNotMatch(await page.locator('#changelogList').textContent(),/Offer notes before API indexing/);
 await page.locator('#onlyNew').check();
 assert.match(await page.locator('#changelogList').textContent(),/v0\.1\.14/);
 assert.match(await page.locator('#changelogList').textContent(),/v0\.1\.15/);
 assert.match(await page.locator('#changelogList').textContent(),/v0\.1\.16/);
 assert.doesNotMatch(await page.locator('#changelogList').textContent(),/v0\.1\.13/);
 await page.evaluate(()=>{window.fixture.phase='error'});
 await page.locator('#changelogCheck').click();
 await page.waitForFunction(()=>document.querySelector('#updateOffer').textContent.includes('Last offered'));
 assert.match(await page.locator('#updateAvailable').textContent(),/v0\.1\.15/);
 assert.equal(await page.locator('#changelogInstall').isDisabled(),true);
 await page.locator('#closeChangelog').click();
 await page.evaluate(()=>{window.fixture.phase='current'});
 await page.locator('#buildBadge').click({button:'right'});
 await page.waitForFunction(()=>document.querySelector('#updateAvailable').hidden);
 await page.locator('#buildBadge').click();
 await page.waitForFunction(()=>document.querySelector('#changelogList').textContent.includes('Full published notes'));
 assert.equal(await page.locator('#whatsNew').isVisible(),true);
 assert.equal(await page.locator('#changelogInstall').isVisible(),false);
 const f=await page.evaluate(()=>window.fixture);
 assert(f.historyCalls>=3,'Latest history checked on reopen/check');
 assert.equal(f.installs,0);
 console.log('PASS: explicit update/What’s new buttons; offered release notes before install even when API unavailable; refresh history, installed cutoff, released-but-not-offered, offline fallback, right-click check and no install.');
})().catch(e=>{console.error(e);process.exitCode=1}).finally(async()=>{if(browser)await browser.close();if(server)await new Promise(resolve=>server.close(resolve))});
