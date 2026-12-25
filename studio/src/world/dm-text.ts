const WHOLE = /^"((?:[^"\\]|\\.)*)"$/s;

export const readText = (raw: string): string | undefined =>
  WHOLE.exec(raw.trim())?.[1].replace(/\\([\s\S])/g, (pair, char) => char === '"' ? char : pair);

// Macros such as \improper stay as typed, only what would end the string early is escaped
export function dmText(shown: string): string {
  if (shown.trim() === "null") return "null";
  let out = "", escaped = false;
  for (const char of shown.replace(/\r?\n/g, "\\n")) {
    if (char === '"' && !escaped) out += "\\";
    out += char;
    escaped = char === "\\" && !escaped;
  }
  return `"${out}${escaped ? "\\" : ""}"`;
}
