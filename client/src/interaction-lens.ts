const SIZE = 160, ZOOM = 3, GAP = 18;

/** Prefer the right of the pointer. Use vertical clearance on narrow screens.
 * Hide on tiny viewports where no placement can keep the pointer clear. */
export function lensPosition(x: number, y: number, width: number, height: number) {
  if (width < SIZE || height < SIZE) return;
  const clamp = (p: number, max: number) => Math.min(max - SIZE, Math.max(0,p));
  const top = clamp(y - SIZE/2,height);
  if (width - x >= SIZE + GAP) return {left:x + GAP,top};
  if (x >= SIZE + GAP) return {left:x - SIZE - GAP,top};
  const left = clamp(x - SIZE/2,width);
  if (height - y >= SIZE + GAP) return {left,top:y + GAP};
  if (y >= SIZE + GAP) return {left,top:y - SIZE - GAP};
}

export type LensPayload = {active:boolean; cursor_x:number; cursor_y:number; zoom:number; size_px:number};

export class InteractionLens {
  private box: HTMLElement;
  private badge: HTMLElement;
  private canvas?: HTMLCanvasElement;
  private point?: {x:number; y:number; mapX:number; mapY:number};
  private enabled = false;
  private nativeActive = false;
  dirty = false;

  constructor(private doc: Document, private forward?: (payload: LensPayload) => void) {
    this.box = doc.createElement('div');
    this.box.id = 'interaction-lens';
    this.box.setAttribute('aria-hidden','true');
    this.box.style.cssText = 'pointer-events:none;position:fixed;z-index:30;width:160px;height:160px';
    this.box.hidden = true;
    this.badge = doc.createElement('span');
    this.badge.style.cssText = 'position:absolute;bottom:5px;left:5px;right:5px;padding:3px 6px;border-radius:4px;background:#07131aeb;color:#e5faff;font:600 12px/16px system-ui;text-align:center;white-space:nowrap;overflow:hidden;text-overflow:ellipsis';
    this.badge.hidden = true;
    this.box.append(this.badge);
  }

  get active() { return this.enabled; }

  setActive(enabled: boolean) {
    if (enabled === this.enabled) return;
    this.enabled = enabled;
    this.refresh();
  }

  move(x: number, y: number, mapX = x, mapY = y) {
    this.point = {x,y,mapX,mapY};
    if (this.enabled) this.refresh();
  }

  leave() {
    this.point = undefined;
    this.setName('');
    this.refresh();
  }

  setName(name: string) {
    this.badge.textContent = name;
    this.badge.hidden = !name;
  }

  refresh() {
    const p = this.point, win = this.doc.defaultView!;
    const pos = this.enabled && p && lensPosition(p.x,p.y,win.innerWidth,win.innerHeight);
    this.dirty = !!pos && !this.forward;
    this.box.hidden = !pos;
    if (pos) {
      if (!this.box.isConnected) this.doc.body.append(this.box);
      this.box.style.left = pos.left + 'px';
      this.box.style.top = pos.top + 'px';
    }
    if (this.forward && (pos || this.nativeActive)) {
      this.nativeActive = !!pos;
      this.forward({active:!!pos,cursor_x:p?.mapX ?? 0,cursor_y:p?.mapY ?? 0,zoom:ZOOM,size_px:SIZE});
    }
  }

  /** Called synchronously after presentation, before GPU canvas contents expire. */
  draw(source: HTMLCanvasElement) {
    if (!this.enabled || !this.point || this.box.hidden || this.forward) return;
    this.dirty = false;
    if (!this.canvas) {
      const canvas = this.canvas = this.doc.createElement('canvas');
      canvas.width = canvas.height = SIZE;
      canvas.style.cssText = 'display:block;image-rendering:pixelated;background:black;outline:1px solid #96eaff;border-radius:8px;box-shadow:0 5px 18px #0009';
      this.box.prepend(canvas);
    }
    const ctx = this.canvas.getContext('2d');
    const rect = source.getBoundingClientRect();
    if (!ctx || !rect.width || !rect.height) return;
    const half = SIZE/2;
    const sx = source.width / rect.width, sy = source.height / rect.height;
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0,0,SIZE,SIZE);
    ctx.drawImage(source,(this.point.x-rect.left-half/ZOOM)*sx,(this.point.y-rect.top-half/ZOOM)*sy,
      SIZE/ZOOM*sx,SIZE/ZOOM*sy,0,0,SIZE,SIZE);
    ctx.fillStyle = '#9ff7ff';
    for (const offset of [-8,3]) {
      ctx.fillRect(half+offset,half,5,1);
      ctx.fillRect(half,half+offset,1,5);
    }
  }

  dispose() { this.leave(); this.box.remove(); }
}
