import { icons, invalidateSpriteFrame } from './sprites.js';
import type { ReplayAssets } from './replay-format.js';

/** No requests at export. Use the already decoded sheets and the encoded
 * sound bytes tapped before decodeAudioData detaches the original. */
export class ClipAssets {
  private audio = new Map<string,Uint8Array>();
  private used=0;
  constructor(readonly limit:number) {}
  receive=(name:string,data:ArrayBuffer)=>{
    if (data.byteLength>this.limit) return;
    this.used-=this.audio.get(name)?.length ?? 0;
    this.audio.delete(name);
    this.audio.set(name,new Uint8Array(data.slice(0)));
    this.used+=data.byteLength;
    while (this.used>this.limit) {
      const key=this.audio.keys().next().value!;
      this.used-=this.audio.get(key)!.length;
      this.audio.delete(key);
    }
  };
  collect=(paths:Set<string>, sounds:Set<string>)=>{
    const assets:ReplayAssets={icons:[],audio:[]};
    const canvas=document.createElement('canvas');
    let remaining=48<<20;
    for (const path of paths) {
      const loaded=icons.get(path);
      if (!loaded) continue;
      try {
        const {img,meta}=loaded;
        if (!img.naturalWidth || !img.naturalHeight || img.naturalWidth*img.naturalHeight>16<<20) continue;
        canvas.width=img.naturalWidth;
        canvas.height=img.naturalHeight;
        canvas.getContext('2d')!.drawImage(img,0,0);
        const png=canvas.toDataURL();
        if (png.length>remaining) continue;
        remaining-=png.length;
        assets.icons.push([path,meta,png]);
      } catch { /* A cross-origin or expired atlas may be unavailable. */ }
    }
    for (const path of sounds) {
      const bytes=this.audio.get(path);
      if (!bytes) continue;
      let encoded='';
      for (let i=0;i<bytes.length;i+=0x6000) encoded+=btoa(String.fromCharCode(...bytes.subarray(i,i+0x6000)));
      assets.audio.push([path,encoded]);
    }
    return assets;
  };
}

export async function restoreClip(assets:ReplayAssets, audio:Map<string,string>) {
  let pixels=0;
  for (const [path,meta,png] of assets.icons) {
    if (!png.startsWith('data:image/png;base64,iVBORw0KGgo')) continue;
    const prefix=atob(png.slice(22,54));
    const view=new DataView(Uint8Array.from(prefix,c=>c.charCodeAt(0)).buffer);
    pixels+=view.getUint32(16)*view.getUint32(20);
    if (pixels>64<<20) break;
    const img=new Image();
    img.src=png;
    await img.decode();
    icons.set(path,{img,meta});
    invalidateSpriteFrame(path);
  }
  for (const [path,encoded] of assets.audio) {
    const bytes=Uint8Array.from(atob(encoded),c=>c.charCodeAt(0));
    audio.set(path,URL.createObjectURL(new Blob([bytes])));
  }
}
