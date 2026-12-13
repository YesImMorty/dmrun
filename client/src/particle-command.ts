/** Parse BYOND's client-side `.add-particles [0x...] count` command. */
export function parseParticleCommand(line: string): { owner: number; count: number } | null {
  const match = /^\.add-particles\s+\[0x([0-9a-f]+)\]\s+(-?\d+)\s*$/i.exec(line);
  if (!match) return null;
  const owner = Number.parseInt(match[1], 16), count = Number(match[2]);
  return Number.isSafeInteger(owner) && Number.isSafeInteger(count) ? { owner, count } : null;
}
