// Keep drive and UNC roots intact. Repository URLs may contain meaningful
// repeated slashes, and DM type paths are never passed through this helper.
export function studioPath(raw: string): string {
  const value = raw.trim();
  if (/^[a-z][a-z0-9+.-]+:\/\//i.test(value) && !/^[a-z]:/i.test(value)) return value;
  const path = value.replaceAll("\\", "/")
    .replace(/^\/\/\?\/UNC\//i, "//")
    .replace(/^\/\/\?\/(?=[a-z]:\/)/i, "");
  return (path.startsWith("//") ? "/" : "") + path.replace(/\/{2,}/g, "/");
}
