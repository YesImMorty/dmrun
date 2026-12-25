export const whole = (raw: unknown, fallback: number, min = 0, max = Infinity) =>
  Math.min(max, Math.max(min, Math.round(Number(raw) || fallback)));
export const hotInterval = (raw: unknown) => whole(raw, 500, 250, 10000);

export function splitDiskMib(mib: number): [string, "GiB" | "MiB"] {
  if (!Number.isFinite(mib) || mib <= 0) return ["0", "GiB"];
  if (mib % 1024 === 0) return [String(mib / 1024), "GiB"];
  return [String(mib), "MiB"];
}

export function joinDiskMib(raw: string, unit: string): number {
  const n = Number(raw);
  if (!Number.isFinite(n) || n <= 0) return 0;
  return Math.round(n * (unit === "GiB" ? 1024 : 1));
}
