// A group is a consecutive A, B, C… run with a common source filename stem.
// The user explicitly expands it into ordinary editable timeline entries.
type RepeatClip = {path:string;repeats:number;groupRepeatCopy?:boolean};
export type LoopGroup = {start:number;end:number}; // end is exclusive
function angleVariant(path:string){
 const slash=Math.max(path.lastIndexOf("/"),path.lastIndexOf("\\")),name=path.slice(slash+1),dot=name.lastIndexOf(".");
 const stem=dot>0?name.slice(0,dot):name;
 // Accept both separated names and numbered scene prefixes, e.g. X02loop_a,
 // X04bloop_a. Do not match the word "loop" embedded in ordinary words.
 const match=stem.match(/^(.*?)loop[\s_.-]*([a-z])([\s_.-].*)?$/i);
 if(!match||(match[1]&&!/[\s_.-]$|\d[a-z]?$/i.test(match[1])))return null;
 const normalize=(part:string)=>part.toLowerCase().replace(/[\s_.-]+/g," ").trim();
 return {key:JSON.stringify([path.slice(0,slash+1),normalize(match[1]),normalize(match[3]??""),dot>0?name.slice(dot).toLowerCase():""]),angle:match[2].toLowerCase().charCodeAt(0)-97};
}
export function findLoopGroups(clips:readonly RepeatClip[]):LoopGroup[]{
 const counts=new Map<string,number>();for(const c of clips)counts.set(c.path,(counts.get(c.path)??0)+1);
 const variants=clips.map(c=>angleVariant(c.path)),groups:LoopGroup[]=[];
 for(let start=0;start<clips.length;){
  const first=variants[start];if(!first){start++;continue}
  let end=start+1;while(end<clips.length&&variants[end]?.key===first.key)end++;
  if(end-start>=2&&clips.slice(start,end).every((c,i)=>variants[start+i]?.angle===i&&!c.groupRepeatCopy&&counts.get(c.path)===1))groups.push({start,end});
  start=end;
 }
 return groups;
}
export function repeatLoopGroups<T extends RepeatClip>(clips:readonly T[],groups=findLoopGroups(clips)):T[]{
 const result:T[]=[];let cursor=0;
 for(const {start,end} of groups){
  result.push(...clips.slice(cursor,start));
  const group=clips.slice(start,end);
  result.push(...group.map(c=>({...c,repeats:1})),...group.map(c=>({...structuredClone(c),repeats:1,groupRepeatCopy:true})));
  cursor=end;
 }
 result.push(...clips.slice(cursor));return result;
}
export function resetLoops<T extends RepeatClip>(clips:readonly T[]):T[]{
 // A generated copy may be the only remaining reference after an edit.
 // Keep one in that case rather than silently removing that source entirely.
 const retained=new Set(clips.filter(c=>!c.groupRepeatCopy).map(c=>c.path));
 const result:T[]=[];
 for(const c of clips){
  if(c.groupRepeatCopy&&retained.has(c.path))continue;
  retained.add(c.path);const reset={...c,repeats:1};delete reset.groupRepeatCopy;result.push(reset);
 }
 return result;
}
