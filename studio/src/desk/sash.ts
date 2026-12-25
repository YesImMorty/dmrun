import { el } from "../tools-host";

// "column" stands between two columns, "row" between two rows. A positive step makes the docked side larger
export function sash(
  kind: "column" | "row",
  size: () => number,
  resize: (size: number) => void,
  fold: () => void,
  grows: 1 | -1 = kind === "row" ? -1 : 1,
): HTMLElement {
  const bar = el("div", `dk-sash dk-sash-${kind}`);
  bar.tabIndex = 0;
  bar.setAttribute("role", "separator");
  bar.setAttribute("aria-orientation", kind === "column" ? "vertical" : "horizontal");
  const at = (e: PointerEvent) => kind === "column" ? e.clientX : e.clientY;
  let start = 0, from = 0, held = false;

  bar.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    held = true;
    start = at(e);
    from = size();
    bar.setPointerCapture(e.pointerId);
  });
  // Without this the browser may start a drag of its own and cancel the pointer
  bar.addEventListener("mousedown", (e) => e.preventDefault());
  bar.addEventListener("pointermove", (e) => {
    if (held) resize(from + (at(e) - start) * grows);
  });
  for (const end of ["pointerup", "pointercancel"] as const) bar.addEventListener(end, () => held = false);
  bar.addEventListener("dblclick", fold);
  bar.addEventListener("keydown", (e) => {
    const [less, more] = kind === "column" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
    if (e.key === "Enter") fold();
    else if (e.key === less) resize(size() - 16 * grows);
    else if (e.key === more) resize(size() + 16 * grows);
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
  return bar;
}
