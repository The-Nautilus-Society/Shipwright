import assert from "node:assert/strict";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { chooseNightlyFeed } from "./choose-nightly-feed.mjs";
import {stagePlatform} from "./stage-platform-artifacts.mjs";

const version="0.1.9", exe=`Shipwright_${version}_x64-portable.exe`;
const coreNames=[`Shipwright_${version}_x64-setup.exe`,`Shipwright_${version}_x64_en-US.msi`,exe,`Shipwright_${version}_x64-portable.zip`,`Shipwright_${version}_amd64.AppImage`,`Shipwright_${version}_amd64.deb`,`Shipwright-${version}-1.x86_64.rpm`];
const macName="Shipwright.app.tar.gz", dmg=`Shipwright_${version}_universal.dmg`;

test("core release, later Mac attachment, authenticated version and remote asset digests",()=>{
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),"shipwright-publisher-"));
  try{
    const key=crypto.generateKeyPairSync("ed25519"), id=crypto.randomBytes(8);
    const raw=Buffer.concat([Buffer.from("Ed"),id,key.publicKey.export({type:"spki",format:"der"}).subarray(-32)]);
    const pub=Buffer.from("untrusted comment: test fixture only\n"+raw.toString("base64")+"\n").toString("base64");
    const src=path.join(dir,"input");fs.mkdirSync(src);
    const signed=(name,boundVersion=version)=>{
      const data=Buffer.from("test payload "+name);
      fs.writeFileSync(path.join(src,name),data);
      const s=crypto.sign(null,crypto.createHash("blake2b512").update(data).digest(),key.privateKey);
      const comment="timestamp:1\tfile:"+name+"\tversion:"+boundVersion;
      const trusted=crypto.sign(null,Buffer.concat([s,Buffer.from(comment)]),key.privateKey);
      const text=["untrusted comment: fixture signature",Buffer.concat([Buffer.from("ED"),id,s]).toString("base64"),"trusted comment: "+comment,trusted.toString("base64"),""].join("\n");
      fs.writeFileSync(path.join(src,name+".sig"),Buffer.from(text).toString("base64"));
    };
    const run=(out,mode,manifest)=>spawnSync(process.execPath,["scripts/assemble-release.mjs",src,path.join(dir,out),version,mode,...(manifest?[manifest]:[])],{env:{...process.env,SHIPWRIGHT_UPDATE_PUBKEY:pub},encoding:"utf8"});
    for(const name of coreNames)signed(name);
    assert.equal(run("missing-mac","full").status,1);
    assert.equal(run("core","core").status,0);
    const corePath=path.join(dir,"core","latest.json"), core=JSON.parse(fs.readFileSync(corePath));
    assert.equal(Object.keys(core.platforms).length,7);
    assert.equal(core.version,version);
    assert.equal(fs.readdirSync(path.join(dir,"core")).length,16); // 7 payloads, 7 sigs, manifest and notes
    signed(macName);fs.writeFileSync(path.join(src,dmg),"test DMG");
    assert.equal(run("complete","full",corePath).status,0);
    const full=JSON.parse(fs.readFileSync(path.join(dir,"complete","latest.json")));
    assert.equal(Object.keys(full.platforms).length,11);
    assert.equal(full.pub_date,core.pub_date);
    for(const [target,entry] of Object.entries(core.platforms))assert.deepEqual(full.platforms[target],entry);
    assert.match(full.platforms["darwin-aarch64"].url,/Shipwright_universal[.]app[.]tar[.]gz$/);
    // A Mac feed may only add to the validated core identities.
    const tampered=structuredClone(core);tampered.platforms["linux-x86_64"].signature="bad";const bad=path.join(dir,"bad.json");fs.writeFileSync(bad,JSON.stringify(tampered));
    assert.notEqual(run("tampered-feed","full",bad).status,0);
    fs.writeFileSync(path.join(src,exe),"modified payload");
    assert.notEqual(run("tampered-payload","core").status,0);
    signed(exe,"0.1.8");assert.notEqual(run("wrong-version","core").status,0);
    signed(exe);fs.mkdirSync(path.join(src,"duplicate"));fs.copyFileSync(path.join(src,exe),path.join(src,"duplicate",exe));
    assert.notEqual(run("duplicate","core").status,0);
    const out=path.join(dir,"complete");fs.unlinkSync(path.join(out,"notes.md"));
    const assets=fs.readdirSync(out).map(name=>{const bytes=fs.readFileSync(path.join(out,name));return {name,digest:"sha256:"+crypto.createHash("sha256").update(bytes).digest("hex"),size:bytes.length,state:"uploaded"}});
    const metadata=path.join(dir,"assets.json");fs.writeFileSync(metadata,JSON.stringify(assets));
    const verify=()=>spawnSync(process.execPath,["scripts/verify-release-assets.mjs",out,metadata],{encoding:"utf8"});
    assert.equal(verify().status,0);
    assets[0].digest="sha256:bad";fs.writeFileSync(metadata,JSON.stringify(assets));assert.notEqual(verify().status,0);
    const newer={version:"0.1.10",platforms:structuredClone(core.platforms)};
    assert.equal(chooseNightlyFeed(core,null,[]),true);
    assert.equal(chooseNightlyFeed(full,core,[]),true);
    assert.equal(chooseNightlyFeed(core,full,[]),false);
    assert.equal(chooseNightlyFeed(full,newer,[]),false);
    assert.equal(chooseNightlyFeed(full,null,[{tag_name:"v0.1.10",draft:false,prerelease:true}]),false);
    assert.equal(chooseNightlyFeed(full,null,[{tag_name:"v0.1.10",draft:true,prerelease:true}]),true);
    assert.throws(()=>chooseNightlyFeed(full,tampered,[]),/Conflicting same-version/);
    // Exercise the actual publisher against a local GitHub test double, with
    // independent fresh job working directories as in GitHub Actions.
    fs.rmSync(path.join(src,"duplicate"),{recursive:true});
    const remote=path.join(dir,"remote"),bin=path.join(dir,"bin");
    fs.mkdirSync(remote);fs.mkdirSync(bin);
    fs.writeFileSync(path.join(remote,"db.json"),JSON.stringify({releases:[],tags:{},nextId:1,uploads:0}));
    fs.copyFileSync("scripts/mock-gh-fixture.mjs",path.join(bin,"gh"));fs.chmodSync(path.join(bin,"gh"),0o700);
    const readDb=()=>JSON.parse(fs.readFileSync(path.join(remote,"db.json")));
    const sha="1234567890123456789012345678901234567890";
    const publish=(job,mode,buildNames,head=sha)=>{
      const cwd=path.join(dir,job);fs.mkdirSync(cwd);
      fs.cpSync("scripts",path.join(cwd,"scripts"),{recursive:true});
      fs.copyFileSync("CHANGELOG.md",path.join(cwd,"CHANGELOG.md"));
      const artifacts=path.join(cwd,"platform-artifacts");fs.mkdirSync(artifacts);
      for(const name of buildNames)fs.copyFileSync(path.join(src,name),path.join(artifacts,name));
      return spawnSync("bash",["scripts/publish-release.sh",mode],{cwd,encoding:"utf8",env:{...process.env,PATH:bin+path.delimiter+process.env.PATH,SHIPWRIGHT_RELEASE_TEST_ROOT:remote,SHIPWRIGHT_UPDATE_PUBKEY:pub,TAG:"v"+version,CHANNEL:"nightly",GITHUB_SHA:head,GITHUB_REPOSITORY:"The-Nautilus-Society/Shipwright"}});
    };
    const coreFiles=coreNames.flatMap(n=>[n,n+".sig"]);
    const macFiles=[macName,macName+".sig",dmg];
    const first=publish("publish-core","core",coreFiles);assert.equal(first.status,0,first.stderr+first.stdout);
    let db=readDb();assert.equal(db.releases.length,2);
    const coreRelease=db.releases.find(r=>r.tag_name==="v"+version),aliasRelease=db.releases.find(r=>r.tag_name==="nightly");
    assert.equal(coreRelease.draft,false);assert.equal(coreRelease.target_commitish,sha);
    const remoteFeed=r=>path.join(remote,"assets",String(r.id),"latest.json");
    assert.equal(Object.keys(JSON.parse(fs.readFileSync(remoteFeed(aliasRelease))).platforms).length,7);
    assert.deepEqual(fs.readFileSync(remoteFeed(coreRelease)),fs.readFileSync(remoteFeed(aliasRelease)));
    const initialUploads=db.uploads;
    const retry=publish("publish-core-retry","core",[]);assert.equal(retry.status,0,retry.stderr+retry.stdout);
    assert.equal(readDb().uploads,initialUploads);
    // Recover a partial Mac upload without republishing core or advertising an
    // unauthenticated platform before the final manifest.
    fs.copyFileSync(path.join(src,macName),path.join(remote,"assets",String(coreRelease.id),"Shipwright_universal.app.tar.gz"));
    const attach=publish("attach-mac","attach",macFiles);assert.equal(attach.status,0,attach.stderr+attach.stdout);
    const attached=JSON.parse(fs.readFileSync(remoteFeed(aliasRelease)));assert.equal(Object.keys(attached.platforms).length,11);
    assert.deepEqual(fs.readFileSync(remoteFeed(coreRelease)),fs.readFileSync(remoteFeed(aliasRelease)));
    const after=readDb().uploads;
    const attachRetry=publish("attach-retry","attach",[]);assert.equal(attachRetry.status,0,attachRetry.stderr+attachRetry.stdout);
    assert.equal(readDb().uploads,after);
    assert.notEqual(publish("wrong-commit","core",[],"badsha").status,0);
    db=readDb();db.releases.push({id:db.nextId++,tag_name:"v0.1.10",target_commitish:"newer",draft:false,prerelease:true});
    fs.writeFileSync(path.join(remote,"db.json"),JSON.stringify(db));fs.writeFileSync(remoteFeed(aliasRelease),JSON.stringify(newer));
    const old=publish("old-mac-after-newer","attach",[]);assert.equal(old.status,0,old.stderr+old.stdout);
    assert.equal(JSON.parse(fs.readFileSync(remoteFeed(aliasRelease))).version,"0.1.10");
    assert.equal(readDb().uploads,after);

  } finally { fs.rmSync(dir,{recursive:true,force:true}); }
});

test("only exact final payloads and signatures are staged, not duplicate build trees",()=>{
  const root=fs.mkdtempSync(path.join(os.tmpdir(),"shipwright-stage-"));
  try{
    const bundle="src-tauri/target/release/bundle",macBundle="src-tauri/target/universal-apple-darwin/release/bundle";
    const locations=[
      [bundle+"/nsis",coreNames[0]],[bundle+"/msi",coreNames[1]],["portable-output",coreNames[2]],["portable-output",coreNames[3]],
      [bundle+"/appimage",coreNames[4]],[bundle+"/deb",coreNames[5]],[bundle+"/rpm",coreNames[6]],
      [macBundle+"/macos",macName],[macBundle+"/dmg",dmg,false]
    ];
    for(const [dir,name,signed=true] of locations){
      fs.mkdirSync(path.join(root,dir),{recursive:true});
      fs.writeFileSync(path.join(root,dir,name),"final package bytes");
      if(signed)fs.writeFileSync(path.join(root,dir,name+".sig"),"signature bytes");
    }
    const appDir=path.join(root,bundle,"appimage","Shipwright.AppDir","usr","share","icons");
    fs.mkdirSync(appDir,{recursive:true});
    fs.writeFileSync(path.join(appDir,"shipwright.png"),"duplicate icon");
    fs.writeFileSync(path.join(appDir,"Shipwright.png"),"case collision");
    fs.writeFileSync(path.join(appDir,coreNames[4]),"fake duplicate payload");
    for(const [platform,names] of [["windows",coreNames.slice(0,4)],["linux",coreNames.slice(4)]]){
      const out=path.join(root,platform);
      const expected=names.flatMap(n=>[n,n+".sig"]).sort();
      assert.deepEqual(stagePlatform(root,out,platform,version,true),expected);
      assert.deepEqual(fs.readdirSync(out).sort(),expected);
      assert.equal(fs.readFileSync(path.join(out,names.at(-1)),"utf8"),"final package bytes");
    }
    const macOut=path.join(root,"mac");assert.deepEqual(stagePlatform(root,macOut,"macos",version,true),[macName,macName+".sig",dmg].sort());
    const devOut=path.join(root,"dev");assert.deepEqual(stagePlatform(root,devOut,"linux",version,false),coreNames.slice(4).sort());
    fs.unlinkSync(path.join(root,bundle,"rpm",coreNames[6]+".sig"));
    assert.throws(()=>stagePlatform(root,path.join(root,"missing"),"linux",version,true),/Missing final release artifact/);
    assert.equal(fs.existsSync(path.join(root,"missing")),false);
  }finally{fs.rmSync(root,{recursive:true,force:true})}
});
