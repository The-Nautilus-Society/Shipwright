export type EncoderKind = "cpu" | "nvenc" | "amf" | "qsv";
export type HardwareQuality = {quality:number;preset:string};
export type EncoderSettings = {
  selected:EncoderKind; nvenc:HardwareQuality; amf:HardwareQuality; qsv:HardwareQuality;
};
export type EncoderCapability = {encoder:EncoderKind;available:boolean;reason?:string|null};
export const freshEncoder=():EncoderSettings=>({
  selected:"cpu",nvenc:{quality:20,preset:"p5"},amf:{quality:20,preset:"quality"},qsv:{quality:20,preset:"slow"}
});
export const encoderControls:Record<EncoderKind,{label:string;quality:string;min:number;presets:readonly string[]}>={
  cpu:{label:"CPU (libx265)",quality:"Quality (CRF)",min:0,presets:["fast","medium","slow","slower"]},
  nvenc:{label:"NVIDIA NVENC",quality:"Quality (CQ / VBR)",min:1,presets:["p1","p2","p3","p4","p5","p6","p7"]},
  amf:{label:"AMD AMF",quality:"Quality (CQP)",min:0,presets:["speed","balanced","quality"]},
  qsv:{label:"Intel Quick Sync",quality:"Quality (ICQ)",min:1,presets:["veryfast","faster","fast","medium","slow","slower","veryslow"]}
};

// Descriptions from FFmpeg's hevc_nvenc preset help; retain the exact stored p1–p7 values.
const nvencPresetLabels:Record<string,string>={
  p1:"P1 – Fastest (lowest quality)",p2:"P2 – Faster (lower quality)",p3:"P3 – Fast (low quality)",
  p4:"P4 – Medium / balanced",p5:"P5 – Slow (good quality)",p6:"P6 – Slower (better quality)",
  p7:"P7 – Slowest (best quality)"
};
export function encoderPresetLabel(encoder:EncoderKind,preset:string):string{
  return encoder==="nvenc"?nvencPresetLabels[preset]??preset:preset;
}
