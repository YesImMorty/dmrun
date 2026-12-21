import { studioPath } from "./paths.ts";
import type { Context } from "./context";
import { api } from "./api";
import { t } from "./i18n";
import { btn, row, toast } from "./ui";

export function withBrowse(
  ctx: Context,
  n: HTMLInputElement,
  kind: "file" | "folder",
  extensions?: string[],
) {
  if (api.demo || (ctx.info as { local_picker?: boolean }).local_picker === false) return n;
  const b = btn("browse", async () => {
    try {
      const r = await api.request<{
        cancelled?: boolean;
        path?: string;
        relative_path?: string | null;
        in_workspace?: boolean;
      }>("system/pick-path", { method: "POST", body: { kind, extensions } });
      if (!r.cancelled && r.path) {
        n.value = studioPath(kind === "file" && r.in_workspace && r.relative_path ? r.relative_path : r.path);
        n.dispatchEvent(new Event("input", { bubbles: true }));
      }
    } catch (e) {
      const s = (e as { status?: number }).status;
      if (s === 403 || s === 501) {
        b.hidden = true;
        toast(t("pickerUnavailable"), true);
      } else throw e;
    }
  });
  const r = row();
  n.before(r);
  r.append(n, b);
  return r;
}
