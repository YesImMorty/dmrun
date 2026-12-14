import { index, type Plan, pos } from "./model";
import type { Cell } from "./scene";
import { MAX_CELL_OBJECTS, MAX_SCENE_OBJECTS, startPoint, walkable } from "./play";

export type Finding = {
  key:
    | "no_walkable_tile"
    | "too_many_objects"
    | "spawnFallback"
    | "spawnBlocked"
    | "spawnMultiple"
    | "coveredControl"
    | "isolatedTile"
    | "isolatedControl"
    | "customFixtures";
  level: "error" | "warning" | "info";
  indices: number[];
};

// Use the same interaction order as the isolated world. Only the uppermost
// appliance can be used, and opening one door does not clear a second door.
function canEnter(cell: Cell, control: number) {
  return walkable(cell) || (cell.props[control]?.kind === "door" &&
    walkable({ ...cell, props: cell.props.filter((_, i) => i !== control) }));
}

// Check the authored region, not the changing player overlay. A disconnected
// floor can be intentional (e.g. an air gap or a different deck). Only hard
// preview limits are errors. No result prevents saving a draft or map.
export function checkPlan(plan: Plan) {
  const { cells, width } = plan;
  const findings: Finding[] = [];
  const blocked: number[] = [],
    available: number[] = [],
    limits: number[] = [],
    custom: number[] = [],
    covered: number[] = [];
  const passage = new Uint8Array(cells.length);
  const controls: number[] = [];
  let objects = 0;
  cells.forEach((cell, i) => {
    const { props } = cell;
    objects += props.length;
    if (
      props.length > MAX_CELL_OBJECTS ||
      objects > MAX_SCENE_OBJECTS && objects - props.length <= MAX_SCENE_OBJECTS
    ) limits.push(i);
    if (props.some((p) => p.kind === "spawn")) (walkable(cell) ? available : blocked).push(i);
    if (props.some((p) => p.kind === "unknown")) custom.push(i);
    let control = -1;
    for (let j = 0; j < props.length; j++) {
      if (!["door", "lamp", "console"].includes(props[j].kind)) continue;
      if (control !== -1 && covered.at(-1) !== i) covered.push(i);
      control = j;
    }
    if (control !== -1) controls.push(i);
    if (canEnter(cell, control)) passage[i] = 1;
  });
  if (limits.length) findings.push({ key: "too_many_objects", level: "error", indices: limits });
  if (blocked.length) findings.push({ key: "spawnBlocked", level: "warning", indices: blocked });
  if (available.length > 1) findings.push({ key: "spawnMultiple", level: "info", indices: available });
  if (covered.length) findings.push({ key: "coveredControl", level: "warning", indices: covered });
  if (custom.length) findings.push({ key: "customFixtures", level: "info", indices: custom });

  let start: number;
  try {
    start = index(startPoint(cells, width), width);
  } catch {
    findings.unshift({ key: "no_walkable_tile", level: "error", indices: [] });
    return { findings, reachable: 0, passable: 0, start: undefined };
  }
  if (!available.length) findings.push({ key: "spawnFallback", level: "info", indices: [start] });
  const visited = new Set([start]);
  const add = (n: number) => {
    if (passage[n]) visited.add(n);
  };
  for (const i of visited) {
    if (i % width > 0) add(i - 1);
    if (i % width < width - 1) add(i + 1);
    add(i - width);
    add(i + width);
  }
  const isolated: number[] = [];
  passage.forEach((canWalk, i) => {
    if (canWalk && !visited.has(i)) isolated.push(i);
  });
  // Interaction uses Chebyshev distance, movement uses four directions.
  const unreachable = controls.filter((i) => {
    const p = pos(i, width);
    for (let y = p.y - 1; y <= p.y + 1; y++) {
      for (let x = p.x - 1; x <= p.x + 1; x++) {
        if (plan.contains({ x, y }) && visited.has(index({ x, y }, width))) return false;
      }
    }
    return true;
  });
  if (isolated.length) findings.push({ key: "isolatedTile", level: "warning", indices: isolated });
  if (unreachable.length) findings.push({ key: "isolatedControl", level: "warning", indices: unreachable });
  findings.sort((a, b) =>
    ["error", "warning", "info"].indexOf(a.level) - ["error", "warning", "info"].indexOf(b.level)
  );
  return { findings, reachable: visited.size, passable: visited.size + isolated.length, start };
}
