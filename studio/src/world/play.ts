import { type Actor, type Cell, type Facing, type Pos } from "./scene";
import { index, type Plan, pos, type Tile } from "./model";

export type Edit = Pos & { cell: Cell };
type Command =
  | { op: "move"; dir: Facing }
  | ({ op: "place" | "use" } & Pos)
  | { op: "look" }
  | { op: "patch"; edits: Edit[] };
// The forward interaction is a local intent. Resolve it only after earlier moves.
export type Action = Command | { op: "useAhead" };
export type Reply = { event: string; player: Actor; changes: Edit[] };
type Packet = Reply & { session: string; seq: number };
type Transport = (request: object) => Promise<Packet>;
export const offsets = { 1: [0, 1], 2: [0, -1], 4: [1, 0], 8: [-1, 0] } as const;
export const walkable = (cell: Cell) =>
  !["space", "wall", "window"].includes(cell.ground) &&
  !cell.props.some((p) => ["crate", "table", "console"].includes(p.kind) || p.kind === "door" && !p.open);

export const MAX_CELL_OBJECTS = 16, MAX_SCENE_OBJECTS = 65536;
export function validateScene(cells: readonly Cell[]) {
  if (
    cells.some((c) => c.props.length > MAX_CELL_OBJECTS) ||
    cells.reduce((n, c) => n + c.props.length, 0) > MAX_SCENE_OBJECTS
  ) throw Error("too_many_objects");
}
export function startPoint(cells: readonly Cell[], w: number): Actor {
  let i = cells.findIndex((c) => walkable(c) && c.props.some((p) => p.kind === "spawn"));
  if (i < 0) i = cells.findIndex(walkable);
  if (i < 0) throw Error("no_walkable_tile");
  return { ...pos(i, w), dir: cells[i].props.find((p) => p.kind === "spawn")?.dir ?? 2 };
}

// The offline demonstration has no API access. It can never be selected as a
// transparent fallback for a disconnected server or a rejected operation.
function offline(cells: Cell[], w: number, player: Actor, action: Command): Reply {
  const changes: Edit[] = [];
  const result = (event: string): Reply => ({ event, player, changes });
  const valid = (p: Pos) => p.x >= 1 && p.y >= 1 && p.x <= w && p.y <= cells.length / w;
  const dist = (a: Pos, b: Pos) => Math.max(Math.abs(a.x - b.x), Math.abs(a.y - b.y));
  if (action.op === "look") return result("look");
  if (action.op === "patch") {
    const draft = cells.slice();
    for (const e of action.edits) draft[index(e, w)] = e.cell;
    validateScene(draft);
    if (walkable(draft[index(player, w)])) return result("patched");
    player = startPoint(draft, w);
    return result("relocated");
  }
  if (action.op === "move" || action.op === "place") {
    const dir = action.op === "move" ? action.dir : player.dir;
    const [dx, dy] = offsets[dir];
    const x = action.op === "move" ? player.x + dx : action.x;
    const y = action.op === "move" ? player.y + dy : action.y;
    player = { ...player, dir };
    if (!valid({ x, y }) || !walkable(cells[index({ x, y }, w)])) return result("blocked");
    player = { x, y, dir };
    return result(action.op === "move" ? "moved" : "placed");
  }
  if (!valid(action) || dist(player, action) > 1) return result("out_of_reach");
  const i = index(action, w), cell = cells[i];
  const item = [...cell.props].reverse().find((p) => ["door", "lamp", "console"].includes(p.kind));
  if (!item) return result("nothing");
  if (item.kind === "door" && !dist(player, action)) return result("occupied");
  const door = item.kind === "door";
  const on = door ? !item.open : item.kind === "lamp" ? item.lit === false : !item.lit;
  const controlled = item.kind === "console";
  for (let k = controlled ? 0 : i; k < (controlled ? cells.length : i + 1); k++) {
    const p = pos(k, w);
    if (dist(p, action) > 3) continue;
    let change = false;
    const props = cells[k].props.map((el) => {
      if (!(k === i && el === item) && !(controlled && el.kind === "lamp")) return el;
      change = true;
      return door ? { ...el, open: on } : { ...el, lit: on };
    });
    if (change) changes.push({ ...p, cell: { ground: cells[k].ground, props } });
  }
  return result(door ? (on ? "door_opened" : "door_closed") : item.kind + (on ? "_on" : "_off"));
}

// One ordered pipe per test. Gameplay changes never leak back into the author's
// blueprint. Stop, failed RPC, new map and navigation discard the runtime layer.
export class Playtest {
  readonly cells: Cell[];
  player?: Actor;
  private baseline: Cell[];
  private tiles: (Tile | null)[];
  private session?: string;
  private seq = 0;
  private stopped = false;
  private tail = Promise.resolve();
  private queued = 0;
  private waitingSteps = 0;
  constructor(private plan: Plan, private transport?: Transport) {
    this.cells = plan.cells.slice();
    this.baseline = plan.cells.slice();
    this.tiles = plan.tiles.slice();
  }
  get busy() {
    return this.queued > 0;
  }
  // Preserve short taps behind an in-flight look or edit, without letting
  // a stalled connection turn a long press into a backlog of movement.
  get acceptsTap() {
    return this.waitingSteps < 2;
  }
  private async exchange(payload: object) {
    const reply = await this.transport!({
      ...payload,
      session: this.session,
      seq: this.session ? this.seq : undefined,
    });
    if (!reply.session || (this.session && this.session !== reply.session) || reply.seq !== this.seq + 1) {
      throw Error("stale_revision");
    }
    this.session = reply.session;
    this.seq = reply.seq;
    return reply;
  }
  async start() {
    const { width, height } = this.plan;
    const player = startPoint(this.cells, width);
    validateScene(this.cells);
    if (this.transport) {
      const reply = await this.exchange({ op: "load", width, height, cells: this.cells, player });
      if (this.stopped) {
        this.release();
        return;
      }
      this.player = reply.player;
    } else this.player = player;
  }
  // Resolve on the queue, after any preceding door or console interaction.
  // A metadata-only change cannot reset a live door underneath the player.
  private project(edits: Edit[], tiles: (Tile | null)[]) {
    const patch: Edit[] = [];
    for (const [k, { x, y, cell }] of edits.entries()) {
      const i = index({ x, y }, this.plan.width), old = this.baseline[i];
      const prior = this.plan.identities(this.tiles[i]), current = this.plan.identities(tiles[k]);
      this.baseline[i] = cell;
      this.tiles[i] = tiles[k];
      const sameStack = prior.length === current.length && prior.every((item, n) => item === current[n]);
      if (sameStack && (old === cell || JSON.stringify(old) === JSON.stringify(cell))) continue;
      const props = cell.props.map((p, n) => {
        const at = sameStack ? n : prior.indexOf(current[n]);
        const before = old.props[at], live = this.cells[i].props[at];
        if (!before || !live || p.kind !== before.kind || p.kind !== live.kind) return p;
        if (p.kind === "door" && before.open === p.open && live.open !== undefined) {
          return { ...p, open: live.open };
        }
        if ((p.kind === "lamp" || p.kind === "console") && before.lit === p.lit && live.lit !== undefined) {
          return { ...p, lit: live.lit };
        }
        return p;
      });
      patch.push({ x, y, cell: { ground: cell.ground, props } });
    }
    return patch;
  }
  send(action: Action): Promise<string> {
    if (this.stopped || !this.player) return Promise.resolve("");
    // The plan can change again while the previous request is on the wire.
    // Keep identities local. Only the simplified cells cross the DM boundary.
    const tiles = action.op === "patch"
      ? action.edits.map((e) => this.plan.tiles[index(e, this.plan.width)])
      : [];
    if (action.op === "move") this.waitingSteps++;
    this.queued++;
    const next = this.tail.then(async () => {
      if (action.op === "move") this.waitingSteps--;
      if (this.stopped) return "";
      if (action.op === "useAhead") {
        const player = this.player!, [dx, dy] = offsets[player.dir];
        const target = { x: player.x + dx, y: player.y + dy };
        if (!this.plan.contains(target)) return "out_of_reach";
        action = { op: "use", ...target };
      }
      if (action.op === "patch") {
        const edits = this.project(action.edits, tiles);
        if (!edits.length) return "patched";
        action = { op: "patch", edits };
      }
      const reply = this.transport
        ? await this.exchange(action)
        : offline(this.cells, this.plan.width, this.player!, action);
      if (this.stopped) return "";
      if (action.op === "patch") {
        for (const edit of action.edits) this.cells[index(edit, this.plan.width)] = edit.cell;
      }
      for (const edit of reply.changes) this.cells[index(edit, this.plan.width)] = edit.cell;
      this.player = reply.player;
      return reply.event;
    });
    this.tail = next.then(() => {}, () => {
      this.stopped = true;
      this.release();
    }).finally(() => {
      this.queued--;
    });
    return next;
  }
  private release() {
    if (this.session) {
      void this.transport!({ op: "close", session: this.session, seq: this.seq }).catch(() => {});
      this.session = undefined;
    }
  }
  stop() {
    this.stopped = true;
    void this.tail.then(() => this.release());
  }
}
