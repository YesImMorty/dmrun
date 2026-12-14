// A self-contained *projection* of the visible region. The only executable
// source is below. Map paths, prefab values and imported DM are never copied.
import { strToU8, zipSync, zlibSync } from "../../../client/node_modules/fflate/esm/browser.js";
import { type Cell, grounds, props } from "./scene";
import { tr } from "./copy";
import { ownPath, type Plan, pos } from "./model";
import { makeSprite, type Sprite } from "./tiles";
import { startPoint, validateScene } from "./play";
import { variation } from "./renderer";

type IconState = [string, Sprite, boolean, number?];
const base: IconState[] = [
  ...[...grounds, ...props, "player" as const].map((k): [string, Sprite, boolean] => [k, k, k === "lamp"]),
  ["lit", "console", true],
  ["dark", "lamp", false],
  ["open", "door", true],
];
function atlas(states: IconState[]) {
  const canvas = document.createElement("canvas");
  canvas.width = 32 * 4;
  canvas.height = states.length * 32;
  const ctx = canvas.getContext("2d")!;
  let desc = "# BEGIN DMI\nversion = 4.0\n\twidth = 32\n\theight = 32\n";
  states.forEach(([name, kind, enabled, variant], i) => {
    desc += 'state = "' + name + '"\n\tdirs = 4\n\tframes = 1\n';
    ([2, 1, 4, 8] as const).forEach((dir, x) => {
      const v = variant ?? (kind === "space" ? 1 : 0);
      ctx.drawImage(makeSprite(document, kind, v, dir, enabled), x * 32, i * 32);
    });
  });
  const png = Uint8Array.from(atob(canvas.toDataURL("image/png").split(",")[1]), (c) => c.charCodeAt(0));
  // PNG Description follows IHDR. Length excludes the type and checksum.
  const payload = Uint8Array.from([
    ...strToU8("zTXtDescription\0\0"),
    ...zlibSync(strToU8(desc + "# END DMI\n")),
  ]);
  let crc = 0xffffffff;
  for (const b of payload) {
    crc ^= b;
    for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ ((crc & 1) ? 0xedb88320 : 0);
  }
  const bytes = new Uint8Array(png.length + payload.length + 8);
  const data = new DataView(bytes.buffer);
  bytes.set(png.subarray(0, 33));
  data.setUint32(33, payload.length - 4);
  bytes.set(payload, 37);
  data.setUint32(37 + payload.length, crc ^ 0xffffffff);
  bytes.set(png.subarray(33), 41 + payload.length);
  return bytes;
}

function encodeMap(w: number, h: number, layer: (i: number) => string) {
  const letters = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
  const defs = new Map<string, string>();
  const lines: string[] = [];
  for (let y = h - 1; y >= 0; y--) {
    let row = "";
    for (let x = 0; x < w; x++) {
      const value = layer(y * w + x);
      let k = defs.get(value);
      if (!k) {
        let n = defs.size;
        k = "";
        for (let i = 0; i < 3; i++) {
          k += letters[n % 52];
          n = Math.floor(n / 52);
        }
        defs.set(value, k);
      }
      row += k;
    }
    lines.push(row);
  }
  return [...defs].map(([v, k]) => '"' + k + '" = (' + v + ")").join("\n") + '\n\n(1,1,1) = {"\n' +
    lines.join("\n") + '\n"}\n';
}
function projected(cell: Cell, variant: number) {
  return [
    ...cell.props.map((p) => ownPath(p.kind) + "{dir = " + p.dir + "}"),
    ownPath(cell.ground) + (variant ? '{icon_state = "' + cell.ground + "_" + variant + '"}' : ""),
    "/area/atelier",
  ].join(",");
}

// Only used for newly created maps when viewing the static demo.
export function standaloneMap(plan: Plan) {
  if (plan.source) throw Error("requires_studio");
  return encodeMap(plan.width, plan.height, (i) => {
    const t = plan.tiles[i]!;
    return [
      ...plan.objects(t).map((o) => {
        const p = plan.object(t, o);
        // A legacy draft may rely on the project type’s inherited direction.
        return o.dir === undefined ? p.path : p.path + "{dir = " + o.dir + "}";
      }),
      plan.path(t, "turf"),
      plan.path(t, "area"),
    ].join(",");
  });
}

// Only fixed localization keys are allowed in the generated DM. Never use
// names, variables or other strings supplied by the map or its author.
function label(key: typeof grounds[number] | typeof props[number] | "gameWelcome" | "gameBuilder" | "gameWorld" | "nothing") {
  const text = tr(key);
  if (/["\\\[\x00-\x1f]/.test(text)) throw Error("invalid_game_label");
  return text;
}

export function projectFiles(plan: Plan) {
  validateScene(plan.cells);
  const player = startPoint(plan.cells, plan.width);
  // Share the renderer’s neighbour masks. Vertical walls, corners, shoreline
  // and floor details keep their orientation in the standalone game.
  const states = new Map(base.map((state) => [state[0], state]));
  const map = encodeMap(plan.width, plan.height, (i) => {
    const cell = plan.cells[i], { x, y } = pos(i, plan.width);
    const variant = variation(plan, cell.ground, x, y);
    if (variant) {
      const name = cell.ground + "_" + variant;
      states.set(name, [name, cell.ground, false, variant]);
    }
    return projected(cell, variant);
  });
  let source =
    '/world\n    name = "' + label("gameWorld") + '"\n    mob = /mob/builder\n    view = 8\n    fps = 10\n/area/atelier\n    name = "Station"\n';
  for (const k of [...grounds, ...props]) {
    source += "\n" + ownPath(k) + '\n    name = "' + label(k) +
      "\"\n    icon = 'station.dmi'\n    icon_state = \"" + k + '"\n';
    if (["space", "wall", "window", "door", "crate", "table", "console"].includes(k)) {
      source += "    density = 1\n";
    }
    if (["wall", "door"].includes(k)) source += "    opacity = 1\n";
  }
  source +=
    '\n/mob/builder\n    name = "' + label("gameBuilder") + '"\n    icon = \'station.dmi\'\n    icon_state = "player"\n    density = 1\n';
  source += "/mob/builder/Login()\n    ..()\n    loc = locate(" + player.x + "," + player.y +
    ",1)\n    dir = " + player.dir + "\n";
  source += `    src << "${label("gameWelcome")}"
/mob/builder/Logout()
    del(src)

/mob/builder/verb/use()
    var/turf/T = get_step(src, dir)
    var/obj/at_front
    if(T)
        for(var/obj/O in T)
            if(istype(O, /obj/atelier/door) || istype(O, /obj/atelier/console) || istype(O, /obj/atelier/lamp))
                at_front = O
    if(at_front)
        at_front.Click()
    else
        src << "${label("nothing")}"

/obj/atelier/door/Click()
    if(get_dist(src, usr) > 1)
        return
    if(!density)
        for(var/mob/M in loc)
            return
    density = !density
    opacity = density
    icon_state = density ? "door" : "open"

/obj/atelier/lamp
    var/lit = 1
    proc/power(on)
        lit = on
        icon_state = on ? "lamp" : "dark"
    Click()
        if(get_dist(src, usr) <= 1)
            power(!lit)

/obj/atelier/console
    var/powered = 0
    Click()
        if(get_dist(src, usr) > 1)
            return
        powered = !powered
        icon_state = powered ? "lit" : "console"
        for(var/obj/atelier/lamp/light in range(3, src))
            light.power(powered)

#include "station.dmm"
`;
  return {
    "station.dme": strToU8(source),
    "station.dmm": strToU8(map),
    "station.dmi": atlas([...states.values()]),
  };
}
export function projectArchive(plan: Plan) {
  return new Blob([zipSync(projectFiles(plan), { level: 6 })], { type: "application/zip" });
}
