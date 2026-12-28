#!/usr/bin/env node
// Local release test double. Never used by the actual release workflow.
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
const root=process.env.SHIPWRIGHT_RELEASE_TEST_ROOT;
if(!root)throw Error("Fixture root required");
const dbPath=path.join(root,"db.json");
const db=JSON.parse(fs.readFileSync(dbPath,"utf8"));
const [group,verb,...args]=process.argv.slice(2);
const value=flag=>args[args.indexOf(flag)+1];
const fail=()=>process.exit(1);
const out=x=>console.log(JSON.stringify(x));
const save=()=>fs.writeFileSync(dbPath,JSON.stringify(db));
const folder=r=>path.join(root,"assets",String(r.id));
const lookup=tag=>db.releases.find(r=>r.tag_name===tag);
if(group==="api"){
  const endpoint=verb==="--paginate"?args[0]:verb;
  if(endpoint.includes("/git/ref/tags/")){
    const tag=endpoint.split("/").at(-1),sha=db.tags[tag];
    if(!sha)fail();
    if(args.includes("--jq"))console.log(sha);else out({object:{type:"commit",sha}});
  }else if(/\/releases\/\d+\/assets/.test(endpoint)){
    const id=Number(endpoint.match(/\/releases\/(\d+)\/assets/)[1]);
    const r=db.releases.find(x=>x.id===id);
    if(!r)fail();
    out(fs.readdirSync(folder(r)).map(name=>{const b=fs.readFileSync(path.join(folder(r),name));return {name,state:"uploaded",size:b.length,digest:"sha256:"+crypto.createHash("sha256").update(b).digest("hex")}}));
  }else if(endpoint.includes("/releases?")){
    const visible=db.releases.map(r=>r.pendingDraft?{...r,tag_name:"untagged-fixture"}:r);
    for(const r of db.releases)delete r.pendingDraft;
    save();out(visible);
  }
  else fail();
}else if(group==="release"){
  const [tag,...rest]=args;
  if(verb==="create"){
    if(lookup(tag))fail();
    const r={id:db.nextId++,tag_name:tag,target_commitish:value("--target"),draft:args.includes("--draft"),prerelease:args.includes("--prerelease")};
    if(r.draft)r.pendingDraft=true;
    db.releases.push(r);fs.mkdirSync(folder(r),{recursive:true});
    if(!r.draft)db.tags[tag]??=r.target_commitish;
    save();
  }else{
    const r=lookup(tag);if(!r)fail();
    if(verb==="edit"){
      if(args.includes("--draft=false")){r.draft=false;db.tags[tag]??=r.target_commitish;}
      if(args.includes("--prerelease"))r.prerelease=true;
      save();
    }else if(verb==="upload"){
      const files=rest.filter((s,i)=>!s.startsWith("--")&&rest[i-1]!=="--repo");
      for(const file of files){
        const to=path.join(folder(r),path.basename(file));
        if(fs.existsSync(to)&&!args.includes("--clobber"))fail();
        fs.copyFileSync(file,to);
      }
      db.uploads+=files.length;save();
    }else if(verb==="download"){
      const dir=value("--dir"),pattern=args.includes("--pattern")?value("--pattern"):null;
      fs.mkdirSync(dir,{recursive:true});
      for(const name of fs.readdirSync(folder(r)).filter(n=>!pattern||n===pattern))fs.copyFileSync(path.join(folder(r),name),path.join(dir,name));
    }else fail();
  }
}else fail();
