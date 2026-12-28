import fs from "node:fs";
import path from "node:path";
import {pathToFileURL} from "node:url";
import {releaseFiles} from "./release-files.mjs";

// Only exact, final package files may leave the runner. Never upload Tauri
// bundle working trees (AppDir, packaging resources, installers' temp dirs).
export function stagePlatform(root,out,platform,version,signed){
  const f=releaseFiles(version);
  const bundle="src-tauri/target/release/bundle";
  const macBundle="src-tauri/target/universal-apple-darwin/release/bundle";
  const locations={
    windows:[
      [`${bundle}/nsis`,f.nsis],
      [`${bundle}/msi`,f.msi],
      ["portable-output",f.portable],
      ["portable-output",f.zip],
    ],
    linux:[
      [`${bundle}/appimage`,f.appimage],
      [`${bundle}/deb`,f.deb],
      [`${bundle}/rpm`,f.rpm],
    ],
    macos:[
      [`${macBundle}/macos`,"Shipwright.app.tar.gz"],
      [`${macBundle}/dmg`,f.dmg,false],
    ],
  }[platform];
  if(!locations)throw Error("Unknown release platform");
  const inputs=locations.flatMap(([dir,name,updatePayload=true])=>[[dir,name],...(signed&&updatePayload?[[dir,name+".sig"]]:[])]);
  for(const [dir,name] of inputs){
    const source=path.join(root,dir,name);
    if(!fs.existsSync(source)||!fs.lstatSync(source).isFile()||!fs.statSync(source).size)throw Error("Missing final release artifact: "+source);
  }
  fs.mkdirSync(out);
  for(const [dir,name] of inputs)fs.copyFileSync(path.join(root,dir,name),path.join(out,name),fs.constants.COPYFILE_EXCL);
  return inputs.map(([,name])=>name).sort();
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  const signed=process.env.SHIPWRIGHT_SIGNED;
  if(!["0","1"].includes(signed))throw Error("Invalid build signing mode");
  const names=stagePlatform(".","release-artifacts",process.env.SHIPWRIGHT_PLATFORM,process.env.SHIPWRIGHT_VERSION,signed==="1");
  console.log("Staged exact platform artifacts: "+names.join(", "));
}
