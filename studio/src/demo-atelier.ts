import type { Query } from "./api.ts";
import type { Hit, Sheet, State, Tile } from "./types.ts";
import { t } from "./i18n.ts";
type DemoSheet = Sheet & { png_base64: string };
const library = new Map<string, DemoSheet>();
const sample = "icons/objects/maintenance_drone.dmi",
  config = "greyscale/configs/maintenance_drone.json",
  map = "_maps/station/orbital.dmm";
export function blankState(name: string, dirs = 1, frames = 1): State {
  return {
    name,
    dirs,
    frames,
    delays: Array(frames).fill(2),
    rewind: false,
    loop_count: 0,
    movement: false,
    hotspot: null,
    first_slot: 0,
  };
}
function surface(w: number, h: number) {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  return c;
}
function drone(
  ctx: CanvasRenderingContext2D,
  ox: number,
  oy: number,
  dir: number,
  frame: number,
  colors: string[],
) {
  const y = oy + (frame % 3 === 1 ? 1 : 0);
  const rect = (x: number, dy: number, w: number, h: number, color: string) => {
    ctx.fillStyle = color;
    ctx.fillRect(ox + x, y + dy, w, h);
  };
  rect(6, 9, 20, 14, "#192735");
  rect(4, 12, 24, 8, colors[0]);
  rect(8, 7, 16, 16, colors[0]);
  rect(7, 10, 18, 8, colors[1]);
  rect(9, 11, 14, 5, "#153144");
  rect(10 + (dir % 3), 12, 4, 2, colors[2]);
  rect(19, 12, 2, 2, colors[2]);
  rect(5, 21, 6, 4, "#52657b");
  rect(21, 21, 6, 4, "#52657b");
  rect(7, 25, 2, 1 + frame % 3, colors[2]);
  rect(23, 25, 2, 1 + frame % 3, colors[2]);
  rect(13, 18, 6, 2, "#334155");
  rect(18, 4, 2, 4, "#8795a4");
  rect(17, 3, 3, 2, colors[2]);
}
function make(path: string, w: number, h: number, state: State, draw = false) {
  const c = surface(w * state.dirs, h * state.frames), ctx = c.getContext("2d")!;
  if (draw) {
    for (let f = 0; f < state.frames; f++) {
      for (let d = 0; d < state.dirs; d++) {
        drone(ctx, d * w, f * h, d, f, ["#c17825", "#efd395", "#5eead4"]);
      }
    }
  }
  const sheet = {
    path,
    width: w,
    height: h,
    cols: state.dirs,
    rows: state.frames,
    sheet_width: c.width,
    sheet_height: c.height,
    states: [state],
    png_base64: c.toDataURL().split(",")[1],
  };
  library.set(path, sheet);
  return sheet;
}
export function demoImage(path: string) {
  return "data:image/png;base64," + library.get(path)!.png_base64;
}
const rooms = [["space", "#131e30"], ["hallway", "#527385"], ["engineering", "#ce9340"], [
  "medical",
  "#66afa7",
], ["bridge", "#7589ab"]];
const mw = 64, mh = 40;
function room(x: number, y: number, z: number) {
  if (x < 4 || x > 60 || y < 5 || y > 35) return 0;
  if (y >= 18 && y <= 21 || x >= 30 && x <= 33) return 1;
  if (y < 8 || y > 32 || x % 14 < 2) return 0;
  return 2 + (Math.floor(x / 14) + Math.floor(y / 20) + z) % 3;
}
function tile(x: number, y: number, z: number): Tile {
  const n = room(x, y, z),
    prefabs = [{ path: "/area/" + rooms[n][0], kind: "area", vars: [] }, {
      path: n ? "/turf/open/floor/plating" : "/turf/open/space",
      kind: "turf",
      vars: [],
    }] as Tile["prefabs"];
  if (n && x % 7 === 0 && y % 5 === 0) {
    prefabs.push({ path: "/obj/machinery/light", kind: "obj", vars: [{ key: "dir", value: "2" }] });
  }
  if (n && x % 19 === 0 && y % 11 === 0) {
    prefabs.push({ path: "/mob/living/silicon/robot", kind: "mob", vars: [] });
  }
  return { x, y, z, key: "a" + n, prefabs };
}
export function demoAtelier(route: string, q: Query, b: Record<string, unknown>) {
  if (!library.size && route.startsWith("dmi/")) {
    make(sample, 32, 32, blankState("hover", 4, 4), true);
  }
  const path = String(q.path ?? b.path ?? ""),
    z = Number(q.z ?? 1),
    needle = String(q.q ?? "").toLowerCase();
  const files = (paths: string[]) =>
    paths.filter((p) => p.toLowerCase().includes(needle)).map((path) => ({
      path,
      name: path.split("/").pop(),
      size: library.get(path)?.png_base64.length ?? 2048,
    }));
  switch (route) {
    case "dmi/tree":
      return { files: files([...library.keys()]), total: library.size };
    case "dmi/meta":
      return structuredClone(library.get(path));
    case "dmi/create":
      if (library.has(path)) throw Error(t("duplicate"));
      return make(
        path,
        Number(b.width),
        Number(b.height),
        blankState(String(b.initial_state), Number(b.dirs), Number(b.frames)),
      );
    case "dmi/save": {
      const old = library.get(path)!,
        states = structuredClone(b.states as State[]),
        count = states.reduce((n, s) => n + s.frames * s.dirs, 0);
      // PNG IHDR stores the full sheet size, including padding in its final row.
      const header = atob(String(b.png_base64).slice(0, 32));
      const uint = (at: number) =>
        [0, 1, 2, 3].reduce((n, i) => n * 256 + header.charCodeAt(at + i), 0);
      const sheet_width = uint(16), sheet_height = uint(20);
      library.set(path, {
        ...old,
        states,
        cols: sheet_width / old.width,
        rows: sheet_height / old.height,
        sheet_width,
        sheet_height,
        png_base64: String(b.png_base64),
      });
      return { path, state_count: states.length, slots: count };
    }
    case "gags/list":
      return { configs: files([config]), total: 1 };
    case "gags/config":
      return {
        path: config,
        name: "maintenance_drone",
        states: ["hover", "alert"],
        color_slots: 3,
        color_ids: [1, 2, 3],
        inferred_icon_path: sample,
        raw_config: {},
      };
    case "gags/render": {
      const c = surface(32, 32), colors = b.colors as string[];
      drone(c.getContext("2d")!, 0, 0, Number(b.dir), b.icon_state === "alert" ? 1 : 0, colors);
      return {
        width: 32,
        height: 32,
        png_base64: c.toDataURL().split(",")[1],
        layers: colors.map((color, i) => ({
          layer_type: "icon_state",
          icon_state: ["body", "shell", "visor"][i],
          applied_color: color,
          blend_mode: "multiply",
          found: true,
        })),
      };
    }
    case "dmm/list":
      return { files: files([map]), total: 1 };
    case "dmm/summary": {
      const c = surface(mw, mh), ctx = c.getContext("2d")!, counts = rooms.map(() => 0);
      let objs = 0, mobs = 0;
      for (let y = 1; y <= mh; y++) {
        for (let x = 1; x <= mw; x++) {
          const n = room(x, y, z);
          counts[n]++;
          ctx.fillStyle = rooms[n][1];
          ctx.fillRect(x - 1, mh - y, 1, 1);
          if (n && x % 7 === 0 && y % 5 === 0) objs++;
          if (n && x % 19 === 0 && y % 11 === 0) mobs++;
        }
      }
      return {
        width: mw,
        height: mh,
        z_levels: [1, 2],
        z_level: z,
        areas: mw * mh,
        unique_areas: 5,
        total_keys: 5,
        turfs: mw * mh,
        objs,
        mobs,
        minimap_width: mw,
        minimap_height: mh,
        scale: 1,
        minimap_png_base64: c.toDataURL().split(",")[1],
        legend: rooms.map(([id, color], i) => ({
          id,
          label: "/area/" + id,
          color,
          count: counts[i],
        })),
      };
    }
    case "dmm/tile":
      return tile(Number(q.x), Number(q.y), z);
    case "dmm/search": {
      const matches: Hit[] = [];
      for (const level of [1, 2]) {
        for (let y = 1; y <= mh; y++) {
          for (let x = 1; x <= mw; x++) {
            const item = tile(x, y, level);
            for (const pf of item.prefabs) {
              if (pf.path.includes(needle)) {
                matches.push({ x, y, z: level, path: pf.path, kind: pf.kind, key: item.key });
              }
            }
          }
        }
      }
      return {
        matches: matches.slice(0, 200),
        total_matches: matches.length,
        truncated: matches.length > 200,
      };
    }
    default:
      throw Error(t("missing"));
  }
}
