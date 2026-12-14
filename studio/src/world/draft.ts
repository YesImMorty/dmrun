import { type Crop, index, type Item, Plan, type Source, type Tile, validPath } from "./model";

export const MAX_DRAFT = 16 * 1024 * 1024;
export function draft(plan: Plan) {
  const r = plan.source;
  const edits = plan.export().edits;
  const format = edits.some((e) => e.repeat) ? "dmrun-world-v2" : "dmrun-world-v1";
  const raw = JSON.stringify({
    format,
    width: plan.width,
    height: plan.height,
    ...(r && { region: { path: r.path, x: r.x, y: r.y, z: r.z, sha256: r.sha256 } }),
    edits,
  });
  check(new TextEncoder().encode(raw).byteLength <= MAX_DRAFT);
  return raw;
}
function check(ok: unknown): asserts ok {
  if (!ok) throw Error("invalid_draft");
}
function fields(v: unknown, keys: string[]): asserts v is Record<string, unknown> {
  check(v && typeof v === "object" && !Array.isArray(v) && Object.keys(v).every((k) => keys.includes(k)));
}
function integer(n: unknown, min: number, max: number): asserts n is number {
  check(typeof n === "number" && Number.isInteger(n) && n >= min && n <= max);
}

// JSON.parse keeps only the last occurrence of an object member. After
// syntax validation, check the original keys before trusting a region or
// edits array. Escaped spellings of the same property must also collide.
function uniqueMembers(raw: string) {
  const stack: Set<string>[] = [];
  for (let i = 0; i < raw.length; i++) {
    if (raw[i] === "{") {
      check(stack.length < 3); // draft, edit, object (arrays need no state)
      stack.push(new Set());
    } else if (raw[i] === "}") {
      stack.pop();
    } else if (raw[i] === '"') {
      const start = i;
      let escaped = false;
      for (i++; i < raw.length && raw[i] !== '"'; i++) {
        if (raw[i] === "\\") {
          escaped = true;
          i++;
        }
      }
      const end = i;
      while (i + 1 < raw.length && raw.charCodeAt(i + 1) <= 32) i++;
      if (raw[i + 1] !== ":") continue;
      const key = escaped ? JSON.parse(raw.slice(start, end + 1)) : raw.slice(start + 1, end);
      const names = stack.at(-1)!;
      check(!names.has(key));
      names.add(key);
    }
  }
}

// A draft carries a list of typed edits, never a serialized VM, renderer or
// executable. Re-read the original using the regular bounded region endpoint.
export async function restore(raw: string, load: (crop: Crop) => Promise<Source>) {
  check(raw.length <= MAX_DRAFT && new TextEncoder().encode(raw).byteLength <= MAX_DRAFT);
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    throw Error("invalid_draft");
  }
  uniqueMembers(raw);
  fields(data, ["format", "width", "height", "region", "edits"]);
  const { width, height, edits, region } = data;
  integer(width, 1, 128);
  integer(height, 1, 128);
  const grouped = data.format === "dmrun-world-v2";
  check(
    (grouped || data.format === "dmrun-world-v1") && Array.isArray(edits) && edits.length <= width * height,
  );
  let source: Source | undefined;
  if (region !== undefined) {
    fields(region, ["x", "y", "z", "path", "sha256"]);
    const { x, y, z, path, sha256 } = region;
    integer(x, 1, 4097 - width);
    integer(y, 1, 4097 - height);
    integer(z, 1, 4096);
    check(
      typeof path === "string" && new TextEncoder().encode(path).byteLength <= 2048 &&
        path.trim() === path &&
        !/[\x00-\x1f\x7f]/.test(path) && /\.dmm$/i.test(path) &&
        !/^(?:[\\/]|\w:)/.test(path) && !path.split(/[\\/]/).includes(".."),
    );
    check(typeof sha256 === "string" && /^[a-f0-9]{64}$/.test(sha256));
    source = await load({ path, x: x as number, y: y as number, z: z as number, width, height });
    check(source.sha256 === sha256);
  }
  const plan = new Plan(width, height, source), seen = new Set<number>();
  for (const edit of edits) {
    fields(edit, ["x", "y", "z", "key", "area", "turf", "objects", ...(grouped ? ["repeat"] : [])]);
    const t: Tile = {};
    if (source) {
      check(typeof edit.key === "string" && Object.hasOwn(source.dictionary, edit.key));
      t.key = edit.key;
    } else check(edit.key === undefined && edit.area && edit.turf);
    for (const layer of ["area", "turf"] as const) {
      if (edit[layer] !== undefined) {
        const path = edit[layer];
        check(typeof path === "string" && validPath(path, layer));
        t[layer] = path;
      }
    }
    if (edit.objects !== undefined) {
      check(Array.isArray(edit.objects) && edit.objects.length <= 256);
      const refs = new Set<number>();
      t.objects = edit.objects.map((o: unknown): Item => {
        fields(o, ["source_index", "dir", "path"]);
        const { dir, source_index, path } = o;
        if (dir !== undefined) check(typeof dir === "number" && [1, 2, 4, 5, 6, 8, 9, 10].includes(dir));
        if (source_index !== undefined) {
          integer(source_index, 0, 255);
          check(
            path === undefined && !refs.has(source_index) && plan.original(t)[source_index]?.kind === "obj",
          );
          refs.add(source_index);
          return { source_index, dir };
        }
        check(typeof path === "string" && validPath(path, "obj"));
        return { path, dir };
      });
    }
    plan.checkStack(t);
    const view = plan.view(t);
    const place = (x: unknown, y: unknown, z: unknown) => {
      integer(x, 1, 4096);
      integer(y, 1, 4096);
      const p = { x: x - (source?.x ?? 1) + 1, y: y - (source?.y ?? 1) + 1 };
      const i = index(p, width);
      check(plan.contains(p) && !!plan.tiles[i] && !seen.has(i) && z === (source?.z ?? 1));
      seen.add(i);
      plan.tiles[i] = t;
      plan.cells[i] = view;
    };
    place(edit.x, edit.y, edit.z);
    if (edit.repeat !== undefined) {
      check(
        Array.isArray(edit.repeat) && edit.repeat.length > 0 &&
          edit.repeat.length <= width * height - seen.size,
      );
      for (const dest of edit.repeat) {
        check(Array.isArray(dest) && dest.length === 3);
        place(dest[0], dest[1], dest[2]);
      }
    }
  }
  check(source || seen.size === width * height);
  plan.recount();
  return plan;
}
