import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import {releaseFiles} from "./release-files.mjs";

const [artifactDir, out, version, mode="full", existingManifest] = process.argv.slice(2);
if(!["core","full"].includes(mode))throw Error("Invalid release platform set");
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) throw Error("Invalid release version");
const repo = "The-Nautilus-Society/Shipwright";
const {dmg,...files}=releaseFiles(version);
const mapping = {
  "darwin-aarch64":files.mac, "darwin-x86_64":files.mac,
  "darwin-aarch64-app":files.mac, "darwin-x86_64-app":files.mac,
  "linux-x86_64":files.appimage, "linux-x86_64-appimage":files.appimage,
  "linux-x86_64-deb":files.deb, "linux-x86_64-rpm":files.rpm,
  "windows-x86_64":files.nsis, "windows-x86_64-nsis":files.nsis, "windows-x86_64-msi":files.msi,
};
const payloads=Object.values(files).filter(name=>mode==="full"||name!==files.mac);
const needed = new Set(payloads.flatMap(name=>[name,name+".sig"]));
if(mode==="full")needed.add(dmg);
const found = new Map();
function scan(dir) {
  for (const entry of fs.readdirSync(dir,{withFileTypes:true})) {
    const p=path.join(dir,entry.name);
    if(entry.isDirectory())scan(p);
    else if(entry.isFile()){
      // Tauri's native macOS build signs Shipwright.app.tar.gz; the old
      // action published it as Shipwright_universal.app.tar.gz.
      const name=entry.name==="Shipwright.app.tar.gz"?files.mac:entry.name==="Shipwright.app.tar.gz.sig"?files.mac+".sig":entry.name;
      if(!needed.has(name))continue;
      if(found.has(name))throw Error("Ambiguous artifact: "+name);
      found.set(name,p);
    }
  }
}
scan(artifactDir);
for(const name of needed)if(!found.has(name))throw Error("Missing artifact: "+name);
const publicKeyText=Buffer.from(process.env.SHIPWRIGHT_UPDATE_PUBKEY??"","base64").toString("utf8");
const rawKey=Buffer.from(publicKeyText.split(/\r?\n/)[1]??"","base64");
if(rawKey.length!==42)throw Error("Invalid release public key");
const key=crypto.createPublicKey({key:Buffer.concat([Buffer.from("302a300506032b6570032100","hex"),rawKey.subarray(10)]),format:"der",type:"spki"});
const signatures={};
for(const name of payloads){
  const data=fs.readFileSync(found.get(name));
  const signature=fs.readFileSync(found.get(name+".sig"),"utf8").trim();
  const lines=Buffer.from(signature,"base64").toString("utf8").split(/\r?\n/);
  const sig=Buffer.from(lines[1]??"","base64");
  const comment=(lines[2]??"").replace(/^trusted comment: /,"");
  if(sig.length!==74||!sig.subarray(2,10).equals(rawKey.subarray(2,10)))throw Error("Wrong signature key: "+name);
  const algo=sig.subarray(0,2).toString();
  if(!["ED","Ed"].includes(algo))throw Error("Unrecognized signature algorithm: "+name);
  const payload=algo==="ED"?crypto.createHash("blake2b512").update(data).digest():data;
  if(!crypto.verify(null,payload,key,sig.subarray(10))||
     !crypto.verify(null,Buffer.concat([sig.subarray(10),Buffer.from(comment)]),key,Buffer.from(lines[3]??"","base64")))throw Error("Invalid signature: "+name);
  const signedName=name===files.mac?"Shipwright.app.tar.gz":name;
  if(!comment.split("\t").includes("file:"+signedName)||!comment.split("\t").includes("version:"+version))throw Error("Signature filename/version mismatch: "+name);
  signatures[name]=signature;
}
const changelog=fs.readFileSync("CHANGELOG.md","utf8");
const lines=changelog.split(/\r?\n/), first=lines.findIndex(l=>l.startsWith("## "));
if(first<0)throw Error("No release notes");
const next=lines.findIndex((l,i)=>i>first&&l.startsWith("## "));
const body=lines.slice(first,next<0?undefined:next).join("\n").trim();
if(!body)throw Error("No current release notes");
fs.mkdirSync(out,{recursive:true});
for(const name of needed)fs.copyFileSync(found.get(name),path.join(out,name),fs.constants.COPYFILE_EXCL);
const platforms=Object.fromEntries(Object.entries(mapping).filter(([,name])=>payloads.includes(name)).map(([target,name])=>[target,{
  url:`https://github.com/${repo}/releases/download/v${version}/${name}`,signature:signatures[name],
}]));
let manifest={version,notes:body,pub_date:new Date().toISOString(),platforms};
if(existingManifest){
  const previous=JSON.parse(fs.readFileSync(existingManifest,"utf8"));
  const core=Object.keys(platforms).filter(target=>!target.startsWith("darwin-"));
  const keys=Object.keys(previous.platforms??{});
  if(mode==="core"&&keys.some(target=>target.startsWith("darwin-")))throw Error("Existing manifest includes Mac; verify as full");
  const expectedKeys=keys.some(target=>target.startsWith("darwin-"))?Object.keys(platforms):core;
  if(previous.version!==version||previous.notes!==body||!Number.isFinite(Date.parse(previous.pub_date))||
     keys.length!==expectedKeys.length||!expectedKeys.every(target=>keys.includes(target)&&previous.platforms[target].url===platforms[target].url&&previous.platforms[target].signature===platforms[target].signature))throw Error("Existing manifest does not match signed exact-version assets");
  manifest.pub_date=previous.pub_date;
}
fs.writeFileSync(path.join(out,"latest.json"),JSON.stringify(manifest,null,2)+"\n",{flag:"wx"});
fs.writeFileSync(path.join(out,"notes.md"),body+"\n",{flag:"wx"});
console.log("Verified all "+Object.keys(signatures).length+" signed artifacts; generated "+Object.keys(platforms).length+" platform entries.");
