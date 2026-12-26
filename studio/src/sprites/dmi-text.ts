import type { Sheet } from "../types.ts";

/** The description a .dmi file carries, written like the server writes it */
export function dmiText({ width, height, states }: Sheet): string {
  const lines = ["# BEGIN DMI", "version = 4.0", `\twidth = ${width}`, `\theight = ${height}`];
  for (const { name, dirs, frames, delays, loop_count, rewind, movement, hotspot } of states) {
    lines.push(`state = "${name.replace(/["\\]/g, "\\$&")}"`, `\tdirs = ${dirs}`, `\tframes = ${frames}`);
    if (frames > 1) lines.push(`\tdelay = ${Array.from({ length: frames }, (_, i) => +(delays[i] ?? delays.at(-1) ?? 1).toFixed(4)).join(",")}`);
    if (loop_count > 0) lines.push(`\tloop = ${loop_count}`);
    if (rewind) lines.push("\trewind = 1");
    if (movement) lines.push("\tmovement = 1");
    if (hotspot) lines.push(`\thotspot = ${hotspot.join(",")},1`);
  }
  return [...lines, "# END DMI", ""].join("\n");
}
