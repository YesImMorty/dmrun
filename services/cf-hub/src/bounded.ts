import type { D1DatabaseLike } from "./crypto.ts";

export const RELEASE_JSON_LIMIT = 4 * 1024 * 1024;
const decoder = new TextDecoder("utf-8", { fatal: true });

// Keep a single chunk by reference. Fragmented bodies grow geometrically,
// without retaining an array of arbitrarily many tiny stream chunks.
export async function readBoundedBytes(
  source: Request | Response,
  limit: number,
): Promise<Uint8Array | null> {
  if (Number(source.headers.get("Content-Length")) > limit) {
    await source.body?.cancel().catch(() => {});
    return null;
  }
  const reader = source.body?.getReader();
  if (!reader) return new Uint8Array(0);
  let bytes: Uint8Array | undefined;
  let used = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value.byteLength) continue;
      const next = used + value.byteLength;
      if (next > limit) {
        await reader.cancel().catch(() => {});
        return null;
      }
      if (!bytes) {
        bytes = value;
      } else {
        if (next > bytes.byteLength) {
          const grown = new Uint8Array(Math.min(limit, Math.max(next, used * 2, 1024)));
          grown.set(bytes);
          bytes = grown;
        }
        bytes.set(value, used);
      }
      used = next;
    }
  } finally {
    reader.releaseLock();
  }
  return bytes ? (used === bytes.byteLength ? bytes : bytes.subarray(0, used)) : new Uint8Array(0);
}

export async function readBoundedJson(
  source: Request | Response,
  limit: number,
  optional = false,
): Promise<Record<string, unknown> | null> {
  const bytes = await readBoundedBytes(source, limit);
  if (!bytes) return null;
  try {
    const text = decoder.decode(bytes);
    if (optional && !text.trim()) return {};
    const parsed: unknown = JSON.parse(text);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? parsed as Record<string, unknown> : null;
  } catch {
    return null;
  }
}

// Admission and increment must share a single SQL statement across isolates.
// Only rejected requests need a second trip to compute Retry-After.
export async function consumeWindow(
  db: D1DatabaseLike, key: string, nowMs: number, max: number, windowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const result = await db.prepare(
    `INSERT INTO rate_limits (key, count, window_start_ms) VALUES (?1, 1, ?2)
     ON CONFLICT(key) DO UPDATE SET
       count = CASE WHEN window_start_ms <= ?3 THEN 1 ELSE count + 1 END,
       window_start_ms = CASE WHEN window_start_ms <= ?3 THEN ?2 ELSE window_start_ms END
     WHERE window_start_ms <= ?3 OR count < ?4`,
  ).bind(key, nowMs, nowMs - windowMs, max).run();
  if (result.meta?.changes === 1) return { allowed: true };
  if (!result.success || result.meta?.changes !== 0) throw new Error("rate_limit_write_failed");
  const row = await db.prepare("SELECT window_start_ms FROM rate_limits WHERE key = ?1")
    .bind(key).first<{ window_start_ms: number }>();
  const remaining = row ? row.window_start_ms + windowMs - nowMs : 0;
  return { allowed: false, retryAfterSecs: Math.max(1, Math.ceil(remaining / 1000)) };
}
