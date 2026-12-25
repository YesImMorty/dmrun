export type KeyPreset = "studio" | "strongdmm";
export const KEY_PRESETS: readonly KeyPreset[] = ["studio", "strongdmm"];
export const parseKeys = (raw?: string | null): KeyPreset => raw === "strongdmm" ? raw : "studio";

const STUDIO = {
  brush: "B", line: "L", connect: "C", rect: "R", rect_outline: "", fill: "F", erase: "E", select: "S", paste: "V", move: "M",
  inspect: "I", pick: "P", pan: "Space", rotate: "Q", mirrorH: "H", mirrorV: "J", grid: "G", fit: "0",
  open: "Ctrl O", save: "Ctrl S", undo: "Ctrl Z", redo: "Ctrl Y", copy: "Ctrl C", find: "Ctrl F", palette: "Ctrl K",
  slot: "", level: "", next: "", previous: "", goto: "", deselect: "Esc", reset: "", holdPick: "Alt", holdErase: "X",
};
export type KeyName = keyof typeof STUDIO;
const STRONG: Partial<Record<KeyName, string>> = {
  brush: "1", rect: "2", select: "3", move: "4", slot: "Shift", level: "Ctrl Up", next: "F3", previous: "Shift F3", goto: "Ctrl G",
  deselect: "Ctrl D", reset: "F5", holdPick: "S", holdErase: "D",
};
export const keyLabel = (preset: KeyPreset, name: KeyName): string =>
  (preset === "strongdmm" ? STRONG[name] : undefined) ?? STUDIO[name];

export type HeldKey = "pick" | "delete" | "replace";
export type StrongCommand =
  | { do: "tool"; tool: "brush" | "rect" | "select" | "move" }
  | { do: "hold"; held: HeldKey }
  | { do: "slot" | "layers"; index: number }
  | { do: "level"; step: 1 | -1 }
  | { do: "hit"; step: 1 | -1 }
  | { do: "goto" | "deselect" | "reset" | "nothing" };

export interface KeyLike {
  code: string;
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}

const HELD: Record<string, HeldKey> = { KeyS: "pick", KeyD: "delete", KeyR: "replace" };

export function strongCommand(e: KeyLike): StrongCommand | undefined {
  const mod = e.ctrlKey || e.metaKey;
  const digit = Number(/^Digit([1-9])$/.exec(e.code)?.[1] ?? 0);
  if (e.key === "F3") return { do: "hit", step: e.shiftKey ? -1 : 1 };
  if (e.key === "F5" && !mod) return { do: "reset" };
  if (mod) {
    if (digit >= 1 && digit <= 4) return { do: "layers", index: digit - 1 };
    if (e.key === "ArrowUp") return { do: "level", step: 1 };
    if (e.key === "ArrowDown") return { do: "level", step: -1 };
    if (e.code === "KeyG") return { do: "goto" };
    if (e.code === "KeyD") return { do: "deselect" };
    return undefined;
  }
  if (digit && e.shiftKey) return { do: "slot", index: digit - 1 };
  if (digit === 1) return { do: "tool", tool: "brush" };
  if (digit === 2) return { do: "tool", tool: "rect" };
  if (digit === 3) return { do: "tool", tool: "select" };
  if (digit === 4) return { do: "tool", tool: "move" };
  if (digit) return { do: "nothing" };
  const held = heldKey(e.code);
  return held && { do: "hold", held };
}

export const heldKey = (code: string): HeldKey | undefined => Object.hasOwn(HELD, code) ? HELD[code] : undefined;
