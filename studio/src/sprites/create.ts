import { api, field, form, grid, input, modal, numeric, select, t } from "../tools-host";
import { studioPath } from "../paths.ts";

export function createDmi(open: (path: string) => Promise<void>, signal: AbortSignal) {
  const path = input("icons/new.dmi"),
    name = input("idle"),
    w = numeric(32, 1, 512),
    h = numeric(32, 1, 512),
    dirs = select(["1", "4", "8"]),
    frames = numeric(1, 1, 128);
  path.required =
    w.required =
    h.required =
    frames.required =
      true;
  path.pattern = ".+\\.[dD][mM][iI]";
  const d = modal(
    "newDmi",
    form("create", [
      field("path", path),
      field("stateName", name),
      grid(field("width", w), field("height", h), field("dirs", dirs), field("frames", frames)),
    ], async () => {
      if (
        w.valueAsNumber * h.valueAsNumber * Number(dirs.value) * frames.valueAsNumber > 16_777_216
      ) throw Error(t("invalid"));
      const target = studioPath(path.value);
      const files = await api.request<{ path: string }[]>("atelier/dmi/tree", {
        query: { q: target, limit: 500 },
        wrap: "files",
        signal,
      });
      if (files.some((f) => studioPath(f.path).toLowerCase() === target.toLowerCase())) {
        throw Error(t("duplicate"));
      }
      await api.request("atelier/dmi/create", {
        method: "POST",
        signal,
        body: {
          path: target,
          width: w.valueAsNumber,
          height: h.valueAsNumber,
          initial_state: name.value,
          dirs: Number(dirs.value),
          frames: frames.valueAsNumber,
        },
      });
      d.close();
      await open(target);
    }),
  );
}
