import fs from "node:fs";
import { pathToFileURL } from "node:url";

function version(value){
  if(!/^\d+\.\d+\.\d+$/.test(value??""))throw Error("Invalid release version");
  return value.split(".").map(Number);
}
function compare(a,b){
  const x=version(a),y=version(b);
  return x[0]-y[0]||x[1]-y[1]||x[2]-y[2];
}
export function chooseNightlyFeed(candidate,previous,releases){
  const keys=Object.keys(candidate.platforms??{});
  version(candidate.version);
  if(![7,11].includes(keys.length))throw Error("Invalid candidate platform count");
  if(releases.some(r=>!r.draft&&r.prerelease&&/^v\d+\.\d+\.\d+$/.test(r.tag_name)&&compare(r.tag_name.slice(1),candidate.version)>0))return false;
  if(!previous)return true;
  const order=compare(candidate.version,previous.version);
  if(order<0)return false;
  if(order>0)return true;
  const previousKeys=Object.keys(previous.platforms??{});
  if(![7,11].includes(previousKeys.length))throw Error("Invalid existing feed platform count");
  for(const target of previousKeys){
    if(!candidate.platforms[target])return false;
    if(candidate.platforms[target].url!==previous.platforms[target].url||candidate.platforms[target].signature!==previous.platforms[target].signature)throw Error("Conflicting same-version feed asset");
  }
  return true;
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  const [candidate,previous,releases]=process.argv.slice(2);
  const read=p=>JSON.parse(fs.readFileSync(p,"utf8"));
  console.log(chooseNightlyFeed(read(candidate),previous==="-"?null:read(previous),read(releases))?"advance":"keep");
}
