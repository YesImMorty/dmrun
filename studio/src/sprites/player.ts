import { bestFrame, duration, frameAt, type Pixels, type SpriteState } from "./states";

interface Picture {
  state: SpriteState;
  dir: number;
  /** A number holds the picture on one frame */
  play: "list" | "preview" | number;
  scale: number;
  drawn?: Pixels;
}

const SMALL = 64 * 64;
const STEP = 33;

/** Moves all pictures of a page with one timer, and only those that are on the screen */
export class Player {
  playing: boolean;
  /** The frame the paused preview stands on */
  held = 0;
  onFrame: (frame: number | undefined) => void = () => {};
  onStop: () => void = () => {};

  private readonly width: number;
  private readonly height: number;
  private readonly pictures = new Map<HTMLCanvasElement, Picture>();
  private readonly shown = new Set<HTMLCanvasElement>();
  private readonly watch: IntersectionObserver;
  private readonly still = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly scratch = document.createElement("canvas");
  private readonly ended: () => boolean;
  private subject?: SpriteState;
  private started = 0;
  private timer = 0;

  constructor(width: number, height: number, signal: AbortSignal) {
    this.width = this.scratch.width = width;
    this.height = this.scratch.height = height;
    this.playing = !this.still.matches;
    this.ended = () => signal.aborted;
    this.watch = new IntersectionObserver((entries) => {
      for (const { target, isIntersecting } of entries) {
        if (isIntersecting) this.shown.add(target as HTMLCanvasElement);
        else this.shown.delete(target as HTMLCanvasElement);
      }
      this.tick();
    });
    document.addEventListener("visibilitychange", () => this.tick(), { signal });
    this.still.addEventListener("change", () => this.tick(), { signal });
    signal.addEventListener("abort", () => {
      clearTimeout(this.timer);
      this.watch.disconnect();
    }, { once: true });
  }

  show(canvas: HTMLCanvasElement, state: SpriteState, dir: number, play: Picture["play"], scale: number) {
    const old = this.pictures.get(canvas);
    if (old?.state === state && old.dir === dir && old.play === play && old.scale === scale) return;
    const next: Picture = { state, dir, play, scale, drawn: old?.scale === scale ? old.drawn : undefined };
    this.pictures.set(canvas, next);
    if (old?.scale !== scale) this.size(canvas, scale);
    if (!old) this.watch.observe(canvas);
    if (this.shown.has(canvas) || this.width * this.height <= SMALL) this.draw(canvas, next, performance.now());
    this.soon();
  }

  forget(root: ParentNode) {
    for (const canvas of root.querySelectorAll("canvas")) {
      this.watch.unobserve(canvas);
      this.pictures.delete(canvas);
      this.shown.delete(canvas);
    }
  }

  /** The pixels of a frame are changed in place while a stroke lasts */
  repaint(cell: Pixels) {
    for (const canvas of this.shown) {
      const picture = this.pictures.get(canvas);
      if (picture?.drawn === cell) this.paint(canvas, picture, cell);
    }
  }

  preview(state: SpriteState) {
    if (this.subject?.id !== state.id) {
      this.started = performance.now();
      this.playing = !this.still.matches;
    }
    this.subject = state;
    this.soon();
  }

  play(on: boolean) {
    this.playing = on;
    this.started = performance.now();
    this.tick();
  }

  /** Lets everything of one action land before the next look at the clock */
  private soon() {
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => this.tick());
  }

  private tick() {
    clearTimeout(this.timer);
    if (this.ended() || document.hidden) return;
    const now = performance.now(), { subject } = this;
    let left = Infinity;
    if (subject && this.playing && subject.frames > 1 && subject.loop_count > 0 && now - this.started >= duration(subject) * subject.loop_count) {
      this.playing = false;
      this.onStop();
    }
    for (const canvas of this.shown) {
      const picture = this.pictures.get(canvas);
      if (picture) left = Math.min(left, this.draw(canvas, picture, now));
    }
    if (subject && subject.frames > 1 && this.playing) {
      const at = frameAt(subject, now - this.started);
      this.onFrame(at.frame);
      left = Math.min(left, at.left);
    } else this.onFrame(undefined);
    if (left < Infinity) this.timer = window.setTimeout(() => this.tick(), Math.max(STEP, left));
  }

  private draw(canvas: HTMLCanvasElement, picture: Picture, now: number): number {
    const { state, dir, play } = picture;
    let frame = 0, left = Infinity;
    if (typeof play === "number") frame = play;
    else if (state.frames > 1) {
      if (play === "preview" && !this.playing) frame = Math.min(this.held, state.frames - 1);
      else if (play === "list" && this.still.matches) frame = bestFrame(state);
      else ({ frame, left } = frameAt(state, play === "preview" ? now - this.started : now));
    }
    const cell = state.cells[frame * state.dirs + Math.min(dir, state.dirs - 1)];
    if (cell && picture.drawn !== cell) this.paint(canvas, picture, cell);
    return left;
  }

  private size(canvas: HTMLCanvasElement, scale: number) {
    const css = [this.width * scale, this.height * scale].map((side) => Math.max(1, Math.round(side)));
    const soft = scale < 1;
    [canvas.width, canvas.height] = soft ? css.map((side) => Math.round(side * devicePixelRatio)) : [this.width, this.height];
    canvas.style.width = `${css[0]}px`;
    canvas.style.height = `${css[1]}px`;
    canvas.classList.toggle("dk-soft", soft);
  }

  private paint(canvas: HTMLCanvasElement, picture: Picture, cell: Pixels) {
    const ctx = canvas.getContext("2d")!, image = new ImageData(cell, this.width, this.height);
    picture.drawn = cell;
    if (picture.scale >= 1) {
      ctx.putImageData(image, 0, 0);
      return;
    }
    this.scratch.getContext("2d")!.putImageData(image, 0, 0);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(this.scratch, 0, 0, canvas.width, canvas.height);
  }
}
