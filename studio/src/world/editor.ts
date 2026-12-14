import { action, api, el, host, input, mono, muted, run, select, t, toast } from "../tools-host";
import { display, type DisplayMode, modes, service } from "./display";
import type { WorldScript } from "../load-world";
import { type Facing, grounds, type Kind, type Pos, props } from "./scene";
import {
  type Brush,
  cardinal,
  type Crop,
  fixture,
  ground,
  index,
  type Layer,
  material,
  Plan,
  pos,
  station,
  type Tile,
  turn,
} from "./model";
import { paintIcon } from "./renderer";
import { currentTile, type Tool, toolHint, tools, Viewport } from "./viewport";
import { type Action, Playtest } from "./play";
import { button } from "./icons";
import { type Block, blocksFor, capture, copyTile, paste, remember, rotateBlock, rotateObject } from "./blocks";
import { baseline } from "./changes";
import { compare } from "./comparison";
import { checkPlan } from "./checks";
import { dialog, downloadDraft, files } from "./files";
import { tr } from "./copy";
import { ProjectIcons, showIconIndex } from "./project-icons";
import { catalog } from "./catalog";
import css from "./style.css";

document.head.append(el("style", "", css));
// Keep a draft within the current tab when switching Atelier tools or language.
// No source data, authentication or VM state is persisted in browser storage.
let workspace: Plan | undefined;
api.worldDraft = {
  confirmSwitch: () => !workspace?.dirty || confirm(tr("discard")),
  forget: () => {
    workspace = undefined;
    delete document.documentElement.dataset.worldDirty;
  },
  recovery: () =>
    workspace?.dirty
      ? action(tr("draft") + " · JSON", () => {
        if (workspace) downloadDraft(workspace);
      })
      : undefined,
};
// The plan outlives an individual Atelier tab. Closing that tab must not
// disarm the browser warning while another view is visible.
window.addEventListener("beforeunload", (e) => {
  if (workspace?.dirty) {
    e.preventDefault();
    e.returnValue = true;
  }
});
const group = (...children: HTMLElement[]) => el("div", "wb-group", ...children);
const pressed = (b: HTMLButtonElement, on: boolean) => b.setAttribute("aria-pressed", String(on));
const glyph: Record<number, string> = { 1: "↑", 2: "↓", 4: "→", 8: "←", 5: "↗", 6: "↘", 9: "↖", 10: "↙" };

function mount(root: HTMLElement, signal: AbortSignal, crop?: Crop) {
  let plan = workspace ?? station();
  let original = baseline(plan);
  let play: Playtest | undefined,
    selected: Pos | undefined,
    tool: Tool = "brush",
    kind: Kind = "wall",
    dir: Facing = 2;
  let layer: Layer = "turf", stamp: Tile | undefined;
  let block: Block | undefined = blocksFor(plan)[0];
  const live = () => !!play?.player;
  const frame = el("section", "wb"), canvas = el("canvas", "wb-map");
  canvas.tabIndex = 0;
  canvas.setAttribute("role", "application");
  const focus = () => canvas.focus({ preventScroll: true });
  const title = el("strong", "wb-title");
  const guide = el(
    "div",
    "wb-guide",
    [tr("firstBrush"), tr("play"), tr("export")].join(" → "),
    el("span", "wb-touch", tr("touchHint")),
  );
  const detail = mono(""), coord = mono(""), zoom = mono("");
  const status = el("span", "wb-status"), notice = el("span", "wb-event");
  notice.setAttribute("role", "status");
  const hint = el("span", "wb-hint"), controls = muted("");
  const layers = el("div", "wb-layers"), dirTag = mono(glyph[dir]);
  const path = input(), materials = new Map<string, HTMLButtonElement>();
  path.spellcheck = false;
  path.autocomplete = "off";
  path.setAttribute("aria-label", tr("pathHint"));
  // Limit DOM size even for a large imported dictionary. Keep the complete
  // set searchable. Appending a new path is always an explicit paint action.
  const choices = el("datalist");
  choices.id = "wb-imported-paths";
  path.setAttribute("list", choices.id);
  let paths: string[] = [];
  const local = new Set<string>(), recent: string[] = [];
  const library = button("catalog", () => {
    catalog(signal, paths, local, recent, icons, applyPath);
  }, true);
  let icons: ProjectIcons | undefined;
  const mode = select(modes.map((name) => [name, tr(name)] as const));
  mode.className = "wb-display";
  mode.setAttribute("aria-label", tr("displayMode"));
  let visible = display(plan, modes[0]);
  function setDisplay(next: DisplayMode) {
    mode.value = next;
    mode.title = tr("displayHelp");
    visible = display(plan, next);
    icons?.resetTiles();
    frame.dataset.display = next;
  }
  mode.onchange = () => {
    // A fixture eraser always removes the topmost object in the source.
    // Restore inspection when switching away from the full layer stack.
    setDisplay(mode.value as DisplayMode);
    if (tool === "erase" && layer === "obj" && mode.value !== "allView") chooseTool("inspect");
    else {
      view.cancel();
      update();
      focus();
    }
  };
  const iconStatus = el("small", "wb-icon-status");
  const project = button("projectIcons", () =>
    showIconIndex(signal, icons, (types) => {
      icons?.dispose();
      icons = types ? new ProjectIcons(types, () => view.draw()) : undefined;
      pressed(project, !!icons);
      reloadPaths();
      update();
      // Rebuild controls that captured the previous inherited direction.
      inspector();
    }), true);
  pressed(project, false);
  const filterPaths = (q = "") => {
    const need = q.toLowerCase();
    const matches = [];
    for (const value of paths) {
      if (!value.toLowerCase().includes(need)) continue;
      matches.push(new Option(value, value));
      if (matches.length >= 80) break;
    }
    choices.replaceChildren(...matches);
  };
  const reloadPaths = () => {
    local.clear();
    if (plan.source) {
      for (const parts of Object.values(plan.source.dictionary)) {
        for (const part of parts) {
          if (["area", "obj", "turf"].includes(part.kind)) local.add(part.path);
        }
      }
    }
    const seen = new Set(local);
    if (icons) { for (const key of icons.types.keys()) seen.add(key); }
    paths = [...local].sort().concat([...seen].filter((k) => !local.has(k)).sort());
    library.hidden = !paths.length;
    for (let i = recent.length - 1; i >= 0; i--) if (!seen.has(recent[i])) recent.splice(i, 1);
    filterPaths();
  };
  path.addEventListener("input", () => filterPaths(path.value.trim()));
  path.addEventListener("focus", () => {
    filterPaths();
    path.select();
  });
  const focusBtn = button("expand", () => {
    frame.classList.toggle("wb-focus");
    pressed(focusBtn, frame.classList.contains("wb-focus"));
    focus();
  });
  const undo = button("undo", () => history(false), false, "Ctrl+Z"),
    redo = button("redo", () => history(true), false, "Ctrl+Y");
  const chooseTool = (next: Tool) => {
    tool = next;
    if (tool === "erase" && layer === "obj" && mode.value !== "allView") setDisplay("allView");
    if ((tool === "pilot" || tool === "place") && ["terrainView", "serviceView"].includes(mode.value)) {
      setDisplay("structureView");
    }
    if (next === "pilot" || next === "place") {
      selected = undefined;
      view.select();
    }
    view.cancel();
    update();
    inspector();
    focus();
  };
  const pilot = button("pilot", () => chooseTool("pilot"), true),
    place = button("place", () => chooseTool("place"), true),
    center = button("follow", () => {
      if (play?.player) view.center(play.player);
      focus();
    }),
    grid = button(
      "grid",
      () => {
        view.grid = !view.grid;
        view.draw();
        focus();
      },
      false,
      "G",
    );
  const playBtn = button("play", () => run(start), true), stopBtn = button("stop", () => stop(), true);
  playBtn.classList.add("primary");
  stopBtn.classList.add("wb-stop");
  const groupTools = tools.map((key, i) =>
    button(key, () => chooseTool(key), false, key === "capture" ? "B" : String(i + 1))
  );
  const playTools = group(pilot, place, center);
  const rotate = () => {
    if (tool === "paste") {
      if (!block) return;
      block = rotateBlock(block);
      view.cancel();
      update();
      focus();
      return;
    }
    if (layer !== "obj" || stamp || tool === "capture") return;
    dir = turn(dir);
    dirTag.textContent = glyph[dir];
    const tile = materials.get(kind)?.querySelector("canvas");
    if (tile) paintIcon(tile, kind, dir);
    view.draw();
    focus();
  };
  const rotateBtn = button("rotate", rotate, false, "R");
  rotateBtn.append(dirTag);
  const pick = (p: Pos) => {
    const tile = plan.tiles[index(p, plan.width)];
    if (!tile) return;
    stamp = copyTile(tile);
    const cell = plan.view(tile);
    const item = cell.props.at(-1);
    kind = item?.kind ?? cell.ground;
    layer = item ? "obj" : "turf";
    dir = item?.dir ?? 2;
    path.value = tr("stamp") + " · " + format(p);
    chooseTool("brush");
  };
  const view = new Viewport(canvas, {
    plan: () => plan,
    display: () => visible,
    sprites: () => icons ? (i) => icons?.cell(plan, i, visible.at(i)) : undefined,
    brushIcon: () =>
      stamp || layer === "area" ? undefined : icons?.brush(path.value, layer === "obj" ? dir : undefined),
    play: () => play,
    tool: () => tool,
    preview: () => ({ kind, layer: stamp ? "tile" : layer, dir }),
    inspect: (p) => {
      selected = p;
      view.select(p);
      inspector();
    },
    position: (p, size) => {
      const label = p ? positionLabel(p) : plan.width + " × " + plan.height;
      if (coord.textContent !== label) coord.textContent = label;
      zoom.textContent = Math.round(size / 32 * 100) + "%";
      pressed(grid, view.grid);
      const info = icons?.info() ?? "";
      if (iconStatus.textContent !== info) iconStatus.textContent = info;
    },
    setTool: chooseTool,
    rotate,
    history,
    pick,
    block: () => block,
    capture: (a, b) => {
      try {
        block = capture(plan, a, b);
        remember(block);
        renderShelf();
        selected = block.from;
        view.select(selected);
        notice.textContent = "";
        chooseTool("paste");
      } catch (e) {
        toast(tr((e as Error).message), true);
      }
    },
    paste: (p) => {
      if (!block) return;
      try {
        changed(paste(plan, block, p));
        selected = p;
        view.select(p);
        inspector();
      } catch (e) {
        toast(tr((e as Error).message), true);
      }
    },
    move: (direction) => command({ op: "move", dir: direction }),
    place: (p) => {
      void command({ op: "place", ...p });
    },
    use,
    escape: () => {
      if (tool === "capture" || tool === "paste") chooseTool(live() ? "pilot" : "inspect");
      else if (frame.classList.contains("wb-focus")) focusBtn.click();
      else if (live()) stop();
      else chooseTool("inspect");
    },
    edit: (indices) => {
      const brush: Brush = {
        tool: tool === "erase" ? "erase" : stamp ? "stamp" : "paint",
        layer,
        dir,
        path: path.value.trim(),
        stamp,
      };
      try {
        changed(plan.paint(indices, brush));
      } catch (e) {
        toast(tr((e as Error).message), true);
      }
    },
  }, signal);
  function format(p: Pos) {
    const { x, y, z } = plan.absolute(p);
    return "X " + x + "   Y " + y + "   Z " + z;
  }
  function positionLabel(p: Pos) {
    const { x, y, z } = plan.absolute(p);
    return "X" + x + " Y" + y + " Z" + z;
  }
  function choose(k: Kind | "area", value?: string, d: Facing = 2) {
    dir = d;
    stamp = undefined;
    layer = k === "area" ? "area" : ground(k) ? "turf" : "obj";
    kind = k === "area" ? "floor" : k;
    path.value = value ?? (k === "area" ? "/area" : plan.suggest(k));
    if (layer === "area") setDisplay("areaView");
    if (layer === "obj") {
      if (service(path.value) && mode.value !== "allView") setDisplay("serviceView");
      else if (["serviceView", "terrainView"].includes(mode.value)) setDisplay("structureView");
      const icon = materials.get(k)?.querySelector("canvas");
      if (icon) paintIcon(icon, kind, dir);
    }
    chooseTool(["line", "rect", "fill"].includes(tool) ? tool : "brush");
  }
  function swatches(label: string, kinds: readonly Kind[]) {
    const list = el("div", "wb-swatches");
    for (const k of kinds) {
      const b = button(k, () => choose(k), true);
      b.title = tr(k);
      const sprite = el("canvas");
      b.prepend(sprite);
      materials.set(k, b);
      list.append(b);
    }
    return el("div", "wb-section", el("h3", "", tr(label)), list);
  }
  const shelf = el("div", "wb-group"),
    copies = el("div", "wb-section wb-copies", el("h3", "", tr("recentBlocks")), shelf);
  function renderShelf() {
    copies.hidden = !blocksFor(plan).length;
    shelf.replaceChildren(
      ...blocksFor(plan).map((piece, i) => {
        const title = tr("paste") + " · " + piece.width + " × " + piece.height + " · " + format(piece.from);
        const b = el("button", "wb-piece", mono(piece.width + "×" + piece.height));
        b.type = "button";
        b.title = title;
        b.setAttribute("aria-label", title);
        b.onclick = () => {
          block = piece;
          chooseTool("paste");
        };
        b.dataset.piece = String(i);
        const sample = el("canvas");
        b.prepend(sample);
        // A compact thumbnail uses the same colours as the placement preview.
        sample.width = 96;
        sample.height = 64;
        const ctx = sample.getContext("2d")!;
        const size = Math.min(96 / piece.width, 64 / piece.height, 32);
        const dx = (96 - piece.width * size) / 2, dy = (64 - piece.height * size) / 2;
        ctx.imageSmoothingEnabled = false;
        const sprites = new Map<string, HTMLCanvasElement>();
        for (const { x, y, cell } of piece.entries) {
          const prop = cell.props.at(-1), label = prop?.kind ?? cell.ground, d = prop?.dir ?? 2;
          let sprite = sprites.get(label + d);
          if (!sprite) {
            sprite = el("canvas");
            paintIcon(sprite, label, d);
            sprites.set(label + d, sprite);
          }
          ctx.drawImage(sprite, dx + size * x, dy + size * y, size, size);
        }
        return b;
      }),
    );
  }
  function palette() {
    for (const [name, b] of materials) {
      pressed(
        b,
        !stamp && (layer === "area" ? name === "area" : name === kind) &&
          !["pilot", "place", "capture", "paste"].includes(tool),
      );
    }
    Array.from(shelf.children).forEach((b, i) =>
      pressed(b as HTMLButtonElement, tool === "paste" && (block?.source ?? block) === blocksFor(plan)[i])
    );
    path.disabled = !!stamp;
    path.title = path.value;
    const placing = tool === "paste" ? block : undefined;
    dirTag.textContent = placing ? placing.width + "×" + placing.height : glyph[dir];
    rotateBtn.disabled = !placing && (layer !== "obj" || !!stamp || tool === "capture");
  }
  function update() {
    frame.dataset.mode = live() ? "play" : play ? "loading" : "build";
    frame.dataset.tool = tool;
    document.documentElement.dataset.worldDirty = frame.dataset.dirty = String(plan.dirty);
    title.textContent = plan.source?.path.split(/[\\/]/).at(-1) ??
      (plan.sample ? tr("station") : tr("untitled"));
    title.title = plan.source?.path ?? title.textContent;
    guide.hidden = !plan.sample || !!play;
    const z = plan.source?.z ?? 1;
    detail.textContent = plan.width + " × " + plan.height + "  ·  Z " + z;
    // The first pointer changes dimensions to coordinates. Reserve their
    // longest label so wrapping the footer cannot move the map mid-stroke.
    const positionWidth = positionLabel({ x: plan.width, y: plan.height }).length;
    coord.style.inlineSize = positionWidth + "ch";
    status.textContent = tr(live() ? api.demo ? "offline" : "live" : play ? "loading" : "build");
    status.title = tr("safe");
    hint.textContent = tr(toolHint(tool, live()));
    controls.textContent = tr(live() ? "walkHint" : "mouseHint");
    canvas.setAttribute("aria-label", [status.textContent, hint.textContent, controls.textContent].join(" · "));
    playBtn.hidden = !!play;
    stopBtn.hidden = !play;
    playTools.hidden = !live();
    undo.disabled = !plan.canUndo;
    redo.disabled = !plan.canRedo;
    groupTools.forEach((b, i) => pressed(b, tools[i] === tool));
    pressed(pilot, tool === "pilot");
    pressed(place, tool === "place");
    palette();
    view.draw();
  }
  function inspector() {
    const p = currentTile(plan, selected, play?.player);
    const i = index(p, plan.width), tile = plan.tiles[i];
    layers.replaceChildren(el("h3", "", tr("select")), mono(format(p)));
    if (!tile) {
      layers.append(muted(tr("hole")));
      return;
    }
    const record = (
      name: string,
      value: string,
      description: string,
      select: () => void,
      ...actions: HTMLElement[]
    ) => {
      const b = el("button", "wb-value", el("span", "", name), mono(value));
      b.type = "button";
      b.onclick = select;
      b.title = value;
      const part = el("div", "wb-part", b);
      if (actions.length) part.append(group(...actions));
      if (description) part.append(el("small", "mono", description));
      layers.append(part);
    };
    const stack = plan.original(tile);
    for (const key of ["turf", "area"] as const) {
      const value = plan.path(tile, key);
      const k = key === "area" ? "area" : material(value);
      const vars = stack.find((p) => p.kind === key && p.path === value)?.vars ?? [];
      record(tr(k), value, vars.map((v) => v.key + " = " + v.value).join(" · "), () => choose(k, value));
    }
    const objects = plan.objects(tile);
    objects.forEach((o, j) => {
      const obj = plan.object(tile, o);
      const k = fixture(obj.path);
      const indexedDir = icons?.types.get(obj.path)?.dir;
      const rotated = rotateObject(plan, tile, o, indexedDir);
      const facing = o.dir ?? (obj.vars.some((v) => v.key === "dir") ? obj.dir : indexedDir);
      const mutate = (rotate: boolean) => {
        const changedObjects = [...objects];
        if (rotate) {
          if (!rotated) return;
          changedObjects[j] = rotated;
        } else changedObjects.splice(j, 1);
        try {
          changed(plan.edit([i], (t) => plan.withObjects(t, changedObjects)));
        } catch (e) {
          toast(tr((e as Error).message), true);
        }
        focus();
      };
      const rotate = button("rotate", () => mutate(true));
      rotate.disabled = !rotated;
      if (!rotated) rotate.title = tr("unknownDirection");
      record(
        tr(k) + (facing !== undefined && glyph[facing] ? " " + glyph[facing] : ""),
        obj.path,
        obj.vars.filter((v) => !rotated || v.key !== "dir").map((v) => v.key + " = " + v.value).join(" · "),
        () => choose(k, obj.path, cardinal(facing ?? 2)),
        rotate,
        button("remove", () => mutate(false)),
      );
    });
    for (const part of stack) {
      if (!["area", "obj", "turf"].includes(part.kind)) layers.append(mono(part.path));
    }
    layers.append(button("stamp", () => pick(p), true, "P"));
  }
  function locateTile(p: Pos) {
    selected = p;
    view.select(p);
    view.center(p);
    chooseTool("inspect");
    canvas.scrollIntoView({ block: "nearest" });
  }
  function review() {
    view.cancel();
    compare(signal, plan, original, locateTile);
  }
  function check() {
    view.cancel();
    const { reachable, passable, findings, start } = checkPlan(plan);
    const rows = el("div", "wb-checks");
    const stats = el(
      "div",
      "wb-summary",
      el("strong", "", tr("reachable")),
      mono(reachable + " / " + passable),
    );
    const d = dialog("checkMap", signal, stats, muted(tr("checkNote")), rows, muted(tr("safe")));
    const locate = (i: number) => {
      const p = pos(i, plan.width);
      const b = action(tr("locate") + " · " + format(p), () => {
        d.close();
        locateTile(p);
      });
      b.dataset.tile = String(i);
      return b;
    };
    if (start !== undefined) stats.append(locate(start));
    if (!findings.length) rows.append(el("p", "", tr("noIssues")));
    for (const f of findings) {
      const item = el("div", "wb-finding", el("span", "", tr(f.key)));
      item.dataset.check = f.key;
      item.dataset.level = f.level;
      if (f.indices.length) {
        const here = selected ? f.indices.indexOf(index(selected, plan.width)) : -1;
        const next = (here + 1) % f.indices.length;
        item.append(group(mono((next + 1) + " / " + f.indices.length), locate(f.indices[next])));
      }
      rows.append(item);
    }
  }
  function changed(indices: number[]) {
    if (!indices.length) return;
    if (play && !live()) stop(false);
    if (live()) {
      void command({
        op: "patch",
        edits: indices.map((i) => ({ ...pos(i, plan.width), cell: plan.cells[i] })),
      });
    }
    notice.textContent = "";
    update();
    inspector();
  }
  function history(redo: boolean) {
    view.cancel();
    changed(plan.history(redo));
    focus();
  }
  function use(at?: Pos) {
    void command(at ? { op: "use", x: at.x, y: at.y } : { op: "useAhead" });
  }
  function fail(error: unknown) {
    stop(false);
    const message = (error as Error).message;
    const reason = message === "no_walkable_cell"
      ? "no_walkable_tile"
      : message === "too_many_props"
      ? "too_many_objects"
      : message;
    notice.textContent = ["no_walkable_tile", "too_many_objects"].includes(reason) ? tr(reason) : tr("lost");
    toast(tr("lost") + " " + tr(reason), true);
  }
  async function command(action: Action) {
    const active = play;
    if (!active?.player) return;
    try {
      const event = await active.send(action);
      if (!event || play !== active || signal.aborted) return;
      if (event === "look") return;
      notice.textContent = event === "moved" ? "" : tr(event);
      const { x, y, dir } = active.player;
      frame.dataset.player = [x, y, dir].join(",");
      if (["move", "place"].includes(action.op) || event === "relocated") view.center(active.player, false);
      if (!selected) inspector();
      view.draw();
    } catch (e) {
      if (play === active && !signal.aborted) fail(e);
    }
  }
  async function start() {
    if (play) return;
    // Delayed session cleanup belongs to the credentials that opened it.
    const owner = { ...api };
    const active = play = new Playtest(
      plan,
      owner.demo ? undefined : (payload) =>
        owner.request("atelier/world", {
          method: "POST",
          body: payload,
          signal: AbortSignal.timeout(12000),
        }),
    );
    view.cancel();
    notice.textContent = "";
    update();
    try {
      await active.start();
      if (active !== play || signal.aborted || !active.player) return;
      const { x, y, dir } = active.player;
      frame.dataset.player = [x, y, dir].join(",");
      chooseTool("pilot");
      view.center(active.player, false);
      notice.textContent = tr("loaded");
      // The launch button may be a full screen above the movement controls.
      dpad.parentElement?.scrollIntoView({ block: "nearest" });
    } catch (e) {
      if (play === active && !signal.aborted) fail(e);
    }
  }
  function stop(refocus = true) {
    play?.stop();
    play = undefined;
    delete frame.dataset.player;
    if (tool === "pilot" || tool === "place") tool = "brush";
    view.cancel();
    notice.textContent = "";
    update();
    inspector();
    if (refocus) focus();
  }
  const file = files(signal, () => plan, (next) => {
    stop(false);
    plan = next;
    original = baseline(plan);
    if (icons) {
      const types = icons.types;
      icons.dispose();
      icons = new ProjectIcons(types, () => view.draw());
    }
    setDisplay(modes[0]);
    workspace = plan;
    block = undefined;
    renderShelf();
    selected = stamp = undefined;
    reloadPaths();
    view.reset();
    choose("wall");
  }, update);
  const area = button("area", () => choose("area"), true);
  materials.set("area", area);
  function applyPath(p: string) {
    if (p.startsWith("/obj/") || p === "/obj") choose(fixture(p), p, dir);
    else if (p.startsWith("/area/") || p === "/area") choose("area", p);
    else if (p.startsWith("/turf/") || p === "/turf") choose(material(p), p);
  }
  path.onchange = () => applyPath(path.value.trim());
  path.onkeydown = (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter") {
      e.preventDefault();
      path.blur();
      focus();
    }
  };
  const palettePanel = el(
    "aside",
    "wb-palette",
    swatches("terrain", grounds),
    swatches("fixtures", props.filter((k) => k !== "unknown")),
    group(area, rotateBtn),
    el("label", "field", el("span", "", tr("pathHint")), path, choices),
    !api.demo && el("div", "wb-icons", library, project, iconStatus),
    copies,
  );
  const dpad = el("div", "wb-pad");
  for (
    const [direction, label] of [[8, "moveLeft"], [1, "moveUp"], [2, "moveDown"], [4, "moveRight"]] as const
  ) {
    const b = el("button", "", glyph[direction]);
    b.setAttribute("aria-label", tr(label));
    b.type = "button";
    b.onclick = () => {
      void command({ op: "move", dir: direction });
      focus();
    };
    dpad.append(b);
  }
  dpad.append(button(
    "use",
    () => {
      use();
      focus();
    },
    true,
    "E",
  ));
  frame.append(
    el(
      "div",
      "wb-header",
      group(title, detail, button("checkMap", check, true), button("compare", review, true)),
      guide,
      group(
        button("new", file.create, true),
        button("openMap", file.open, true),
        button("export", file.send, true),
        playBtn,
        stopBtn,
      ),
    ),
    el(
      "div",
      "wb-work",
      palettePanel,
      el(
        "div",
        "wb-center",
        el(
          "div",
          "wb-bar",
          group(...groupTools),
          group(undo, redo),
          playTools,
          group(
            grid,
            button(
              "fit",
              () => {
                view.fit();
                focus();
              },
              false,
              "0",
            ),
            focusBtn,
          ),
        ),
        el("div", "wb-screen", canvas),
        el(
          "div",
          "wb-bar wb-bottom",
          group(status, coord, mode),
          notice,
          group(
            button("zoomOut", () => {
              view.zoom(1 / 1.25);
              focus();
            }),
            zoom,
            button("zoomIn", () => {
              view.zoom(1.25);
              focus();
            }),
          ),
        ),
        dpad,
      ),
      el("aside", "wb-inspector", layers, muted(tr("noChange"))),
    ),
    el("div", "wb-footer", hint, controls),
    muted(tr("safe")),
  );
  root.replaceChildren(frame);
  workspace = plan;
  reloadPaths();
  renderShelf();
  setDisplay(modes[0]);
  path.value = plan.suggest(kind);
  for (const [name, b] of materials) {
    const c = b.querySelector("canvas");
    if (c) paintIcon(c, name as Kind);
  }
  update();
  inspector();
  if (crop) run(() => file.openCrop(crop));
  const heartbeat = setInterval(() => {
    if (!document.hidden && live() && !play!.busy) void command({ op: "look" });
  }, 35000);
  window.addEventListener("pagehide", () => stop(false), { signal });
  signal.addEventListener("abort", () => {
    clearInterval(heartbeat);
    icons?.dispose();
    play?.stop();
    play = undefined;
  }, { once: true });
}
(host as WorldScript).mount = mount;
