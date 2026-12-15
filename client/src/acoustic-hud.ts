export type AcousticMode = 'off' | 'minimal' | 'accessibility';
export interface AcousticPulse {
  sector: number;
  intensity: number;
  diffusion: number;
  category: 'sfx' | 'alarm' | 'impact' | 'footstep';
  duration_ms: number;
}

/** BYOND horizontal offsets are x east, z north. Discard coordinates here. */
export function acousticSector(x: number, z: number): number | undefined {
  if (!Number.isFinite(x) || !Number.isFinite(z) || (!x && !z)) return;
  return (Math.round(Math.atan2(x,z) * 4 / Math.PI) + 8) % 8;
}

const svgNS = 'http://www.w3.org/2000/svg';
interface Arc {
  path: SVGPathElement;
  start: number;
  duration: number;
  intensity: number;
  diffusion: number;
}

export class AcousticHud {
  private ring?: SVGSVGElement;
  private arcs = new Map<number, Arc>();
  private frame?: number;
  private mode: AcousticMode = 'off';
  private win: Window;
  constructor(private stage: HTMLElement) {
    this.win = stage.ownerDocument.defaultView!;
  }

  setMode(mode: AcousticMode) {
    if (mode !== this.mode) this.clear();
    this.mode = mode;
  }

  pulse(p: AcousticPulse) {
    if (this.mode === 'off' || !Number.isInteger(p.sector) || p.sector < 0 || p.sector > 7 ||
        !Number.isFinite(p.intensity) || p.intensity < .03 || !Number.isFinite(p.diffusion) ||
        !['sfx','alarm','impact','footstep'].includes(p.category)) return;
    const doc = this.stage.ownerDocument;
    if (!this.ring) {
      const ring = this.ring = doc.createElementNS(svgNS, 'svg');
      ring.setAttribute('aria-hidden','true');
      ring.setAttribute('viewBox','-100 -100 200 200');
      ring.style.cssText = 'position:absolute;inset:0;margin:auto;width:min(92%,480px);height:min(92%,480px);pointer-events:none;z-index:5;fill:none;stroke-linecap:round';
      this.stage.append(ring);
    }
    const now = this.win.performance.now();
    const prev = this.arcs.get(p.sector);
    const merge = prev && now - prev.start < 100;
    const intensity = Math.min(1, Math.max(p.intensity,merge ? prev.intensity : 0));
    const diffusion = Math.min(1, Math.max(0,p.diffusion,merge ? prev.diffusion : 0));
    const path = prev?.path ?? doc.createElementNS(svgNS, 'path');
    const a = (.16 + .21 * diffusion);
    const x = 92 * Math.sin(a), y = -92 * Math.cos(a);
    path.setAttribute('d',`M ${-x} ${y} A 92 92 0 0 1 ${x} ${y}`);
    path.setAttribute('transform',`rotate(${45*p.sector})`);
    const bold = this.mode === 'accessibility';
    path.setAttribute('stroke', bold && p.category === 'alarm' ? '#ffb654' : '#8beaff');
    path.setAttribute('stroke-width',String((bold ? 3 : 1.5) + diffusion));
    path.setAttribute('stroke-dasharray',diffusion >= .5 ? '4 3' : 'none');
    path.style.filter = diffusion >= .5 ? 'blur(0.7px)' : 'none';
    if (!prev) this.ring.append(path);
    const duration = Math.min(900, Math.max(350, Number.isFinite(p.duration_ms) ? p.duration_ms : 600));
    this.arcs.set(p.sector,{path, intensity, diffusion, start:merge ? prev.start : now,
      duration:merge ? Math.max(prev.duration,duration) : duration});
    if (this.frame === undefined) this.paint(now);
  }

  private paint = (now: number) => {
    this.frame = undefined;
    const reduced = this.win.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    for (const [sector, arc] of this.arcs) {
      const remaining = 1 - (now - arc.start) / arc.duration;
      if (remaining <= 0) {
        arc.path.remove();
        this.arcs.delete(sector);
        continue;
      }
      const strength = this.mode === 'accessibility' ? .75 + .25*arc.intensity : .35 + .5*arc.intensity;
      arc.path.style.opacity = String(strength * (reduced ? 1 : remaining * remaining * (3 - 2*remaining)));
    }
    if (this.arcs.size) this.frame = this.win.requestAnimationFrame(this.paint);
  };

  clear() {
    if (this.frame !== undefined) this.win.cancelAnimationFrame(this.frame);
    this.frame = undefined;
    this.arcs.clear();
    this.ring?.remove();
    this.ring = undefined;
  }
}
