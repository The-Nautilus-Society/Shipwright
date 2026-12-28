import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";

const [artifactDir, out, version] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) throw Error("Invalid release version");
const repo = "The-Nautilus-Society/Shipwright";
const files = {
  nsis: `Shipwright_${version}_x64-setup.exe`,
  msi: `Shipwright_${version}_x64_en-US.msi`,
  portable: `Shipwright_${version}_x64-portable.exe`,
  zip: `Shipwright_${version}_x64-portable.zip`,
  appimage: `Shipwright_${version}_amd64.AppImage`,
  deb: `Shipwright_${version}_amd64.deb`,
  rpm: `Shipwright-${version}-1.x86_64.rpm`,
  mac: "Shipwright_universal.app.tar.gz",
};
const mapping = {
  "darwin-aarch64":files.mac, "darwin-x86_64":files.mac,
  "darwin-aarch64-app":files.mac, "darwin-x86_64-app":files.mac,
  "linux-x86_64":files.appimage, "linux-x86_64-appimage":files.appimage,
  "linux-x86_64-deb":files.deb, "linux-x86_64-rpm":files.rpm,
  "windows-x86_64":files.nsis, "windows-x86_64-nsis":files.nsis, "windows-x86_64-msi":files.msi,
};
const needed = new Set([...Object.values(files).flatMap(name=>[name,name+".sig"]),`Shipwright_${version}_universal.dmg`]);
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
for(const name of Object.values(files)){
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
const platforms=Object.fromEntries(Object.entries(mapping).map(([target,name])=>[target,{
  url:`https://github.com/${repo}/releases/download/v${version}/${name}`,signature:signatures[name],
}]));
fs.writeFileSync(path.join(out,"latest.json"),JSON.stringify({version,notes:body,pub_date:new Date().toISOString(),platforms},null,2)+"\n",{flag:"wx"});
fs.writeFileSync(path.join(out,"notes.md"),body+"\n",{flag:"wx"});
console.log("Verified all "+Object.keys(signatures).length+" signed artifacts; generated "+Object.keys(platforms).length+" platform entries.");
