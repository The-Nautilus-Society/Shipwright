import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
const [directory, metadata]=process.argv.slice(2);
const assets=JSON.parse(fs.readFileSync(metadata,"utf8"));
const files=fs.readdirSync(directory).sort();
if(assets.length!==files.length)throw Error("Published asset count differs from the verified release");
for(const name of files){
  const bytes=fs.readFileSync(path.join(directory,name));
  const expected="sha256:"+crypto.createHash("sha256").update(bytes).digest("hex");
  const asset=assets.find(a=>a.name===name);
  if(!asset||asset.digest!==expected||asset.size!==bytes.length||asset.state!=="uploaded")throw Error("Remote asset mismatch: "+name);
}
console.log("All "+files.length+" uploaded assets match their verified local bytes.");
