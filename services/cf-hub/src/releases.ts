// Streaming Release Distribution & Manifest API for DMRun Hub + China Mirror.
// Endpoints:
//   GET /api/v1/releases         (latest.json manifest with Global & China Mirror URLs + SHA-256)
//   GET /releases/latest.json    (alias for /api/v1/releases)
//   GET /releases/<filename>     (streaming R2, upstream mirror, or authenticated GitHub Releases CDN)
//   GET /dl/<filename>           (short alias for /releases/<filename>)
//
// Strictly streams large installer binaries without ever buffering payloads in Worker memory.

import {
  constantTimeEqualString,
  loadSigningKeyMaterial,
  parseReleaseManifestSignature,
  signReleaseManifest,
} from "./crypto.ts";
import type {
  R2BucketLike,
  R2RangeOption,
  ReleaseManifestSignature,
  WorkerExecutionContextLike,
} from "./crypto.ts";

export type { ReleaseManifestSignature };

export type DownloadMirrorId = "global" | "cn";

export interface ReleaseArtifact {
  id: string;
  platform: "windows" | "linux" | "macos" | "other";
  arch: string;
  format: string;
  label: string;
  label_zh: string;
  filename: string;
  sha256: string;
  size_bytes: number;
  url: string;
  urls: {
    global: string;
    cn: string;
  };
}

export interface MirrorArtifactEntry {
  os: "windows" | "linux" | "macos" | "other";
  label: string;
  label_zh: string;
  filename: string;
  url: string;
  sha256: string;
  sizeBytes: number;
}

export interface MirrorReleaseCatalog {
  label: string;
  base_url: string;
  baseUrl: string;
  files: MirrorArtifactEntry[];
}

export interface ReleaseDeltaEntry {
  platform: "windows" | "linux" | "macos" | "other";
  arch: string;
  from_version: string;
  from_sha256: string;
  to_sha256: string;
  patch_sha256: string;
  size: number;
  size_bytes: number;
  filename: string;
  url: string;
  urls: {
    global: string;
    cn: string;
  };
  format: string;
}

export interface PlatformReleaseEntry {
  deltas: ReleaseDeltaEntry[];
  [key: string]: unknown;
}

export interface ReleaseHistoryEntry {
  version: string;
  tag: string;
  published_at: string;
  release_notes?: string;
  is_latest: boolean;
  mirrors: {
    global: MirrorReleaseCatalog;
    cn: MirrorReleaseCatalog;
  };
  artifacts: ReleaseArtifact[];
}

export interface ReleaseManifest {
  schema_version: 1;
  version: string;
  tag?: string;
  published_at: string;
  release_notes?: string;
  default_mirror: DownloadMirrorId;
  mirrors: {
    global: MirrorReleaseCatalog;
    cn: MirrorReleaseCatalog;
  };
  artifacts: ReleaseArtifact[];
  platforms?: Record<string, PlatformReleaseEntry>;
  deltas?: ReleaseDeltaEntry[];
  history?: ReleaseHistoryEntry[];
  signature?: ReleaseManifestSignature;
}

export interface ReleaseEnvLike {
  RELEASES_BUCKET?: R2BucketLike;
  GITHUB_RELEASES_REPO?: string;
  GITHUB_RELEASE_TAG?: string;
  GITHUB_TOKEN?: string;
  RELEASE_VERSION?: string;
  RELEASE_HISTORY_LIMIT?: string;
  GLOBAL_DL_ORIGIN?: string;
  CN_DL_ORIGIN?: string;
  DEFAULT_DOWNLOAD_MIRROR?: string;
  RELEASES_MANIFEST_JSON?: string;
  UPSTREAM_DL_ORIGIN?: string;
  HUB_SIGNING_KEY_PKCS8_B64?: string;
  HUB_ISSUER?: string;
  HUB_KEY_ID?: string;
  HEARTBEAT_SECRET?: string;
  MIRROR_FORWARD_SECRET?: string;
  fetchReleaseUpstream?: typeof fetch;
}

interface GitHubAssetRecord {
  id: number;
  name: string;
  size: number;
  url: string;
  browser_download_url: string;
  content_type?: string;
  sha256: string;
}

interface CachedGitHubDeltaRecord {
  platform?: string;
  arch?: string;
  from_version: string;
  from_sha256: string;
  to_sha256: string;
  patch_sha256: string;
  size: number;
  filename: string;
  format: string;
}

interface CachedGitHubRelease {
  tag_name: string;
  version: string;
  published_at: string;
  release_notes: string;
  assets: GitHubAssetRecord[];
  deltas?: CachedGitHubDeltaRecord[];
}

const DEFAULT_GLOBAL_DL_ORIGIN = "https://dmrun.org";
const DEFAULT_CN_DL_ORIGIN = "https://dmrun.org";
const DEFAULT_GITHUB_REPO = "sernseek/dmrun";
const DEFAULT_RELEASE_VERSION = "0.1.23";
const DEFAULT_RELEASE_HISTORY_LIMIT = 5;
const MAX_RELEASE_HISTORY_LIMIT = 10;
const GITHUB_USER_AGENT = "dmrun-cf-hub";
const GITHUB_RELEASE_CACHE_SECS = 300;
const MANIFEST_CACHE_CONTROL = "public, max-age=300, stale-while-revalidate=600";
const BINARY_CACHE_CONTROL = "public, max-age=3600";
const MAX_CHECKSUM_FILE_BYTES = 64 * 1024;
const SAFE_FILENAME_RE = /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$/;
const SAFE_RELEASE_TAG_RE = /^v?\d+\.\d+\.\d+(?:-[a-zA-Z0-9._-]{1,32})?$/;
const PGP_SIGNATURE_BLOCK_RE = /\r?\n?-----BEGIN PGP SIGNATURE-----[\s\S]*?-----END PGP SIGNATURE-----\s*/g;

export function stripPgpSignature(notes: string): string {
  return notes.replace(PGP_SIGNATURE_BLOCK_RE, "").trimEnd();
}
const SAFE_REPO_RE = /^[a-zA-Z0-9._-]+\/[a-zA-Z0-9._-]+$/;
const SHA256_HEX_RE = /^[0-9a-f]{64}$/i;

interface CloudflareCacheStorage {
  default?: Cache;
}

function getDefaultEdgeCache(): Cache | null {
  const g = globalThis as unknown as { caches?: CloudflareCacheStorage };
  return g.caches?.default ?? null;
}

function cleanOrigin(raw: string | undefined, fallback: string): string {
  const trimmed = raw?.trim().replace(/\/+$/, "");
  if (!trimmed) return fallback;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === "https:" || parsed.protocol === "http:") {
      return `${parsed.origin}${parsed.pathname.replace(/\/+$/, "")}`;
    }
  } catch {
    // Fall back to safe default origin.
  }
  return fallback;
}

export function isValidReleaseFilename(name: string): boolean {
  if (!SAFE_FILENAME_RE.test(name)) return false;
  if (name === "." || name === ".." || name.includes("..")) return false;
  return true;
}

export function isValidReleaseTag(tag: string): boolean {
  if (!SAFE_RELEASE_TAG_RE.test(tag)) return false;
  if (tag.includes("..") || tag.includes("/")) return false;
  return true;
}

export function resolveReleaseHistoryLimit(env: ReleaseEnvLike): number {
  const parsed = Number.parseInt(env.RELEASE_HISTORY_LIMIT?.trim() ?? "", 10);
  if (!Number.isFinite(parsed) || parsed < 1) return DEFAULT_RELEASE_HISTORY_LIMIT;
  return Math.min(MAX_RELEASE_HISTORY_LIMIT, parsed);
}

export function inferReleaseContentType(filename: string): {
  contentType: string;
  inline: boolean;
} {
  const lower = filename.toLowerCase();
  if (lower.endsWith(".json")) {
    return { contentType: "application/json; charset=utf-8", inline: true };
  }
  if (lower.endsWith(".sha256") || lower.endsWith(".txt") || lower === "sha256sums") {
    return { contentType: "text/plain; charset=utf-8", inline: true };
  }
  return { contentType: "application/octet-stream", inline: false };
}

function isAuxiliaryReleaseAsset(filename: string): boolean {
  const lower = filename.toLowerCase();
  return (
    lower.endsWith(".sha256") ||
    lower.endsWith(".sha256sum") ||
    lower.endsWith(".sig") ||
    lower.endsWith(".asc") ||
    lower.endsWith(".dmrpatch") ||
    lower.endsWith(".dmrpatch.json") ||
    lower === "deltas.json" ||
    lower === "sha256sums" ||
    lower === "sha256sums.txt" ||
    lower === "checksums.txt" ||
    lower === "latest.json"
  );
}

function isChecksumsManifestAsset(filename: string): boolean {
  const lower = filename.toLowerCase();
  return lower === "sha256sums" || lower === "sha256sums.txt" || lower === "checksums.txt";
}

function inferArtifactMetadata(filename: string): {
  id: string;
  platform: ReleaseArtifact["platform"];
  arch: string;
  format: string;
  label: string;
  label_zh: string;
} {
  const lower = filename.toLowerCase();
  const arch =
    lower.includes("arm64") || lower.includes("aarch64")
      ? "arm64"
      : lower.includes("i686") || lower.includes("win32")
        ? "x86"
        : "x86_64";

  if (lower.endsWith(".exe")) {
    return {
      id: `windows-setup-${arch}`,
      platform: "windows",
      arch,
      format: "exe",
      label: "Windows Installer (.exe)",
      label_zh: "Windows 一键安装程序 (.exe)",
    };
  }
  if (lower.endsWith(".msi")) {
    return {
      id: `windows-msi-${arch}`,
      platform: "windows",
      arch,
      format: "msi",
      label: "Windows MSI Installer (.msi)",
      label_zh: "Windows MSI 安装包 (.msi)",
    };
  }
  if (lower.endsWith(".zip") && (lower.includes("win") || lower.includes("windows"))) {
    return {
      id: `windows-portable-${arch}`,
      platform: "windows",
      arch,
      format: "zip",
      label: "Windows Portable (.zip)",
      label_zh: "Windows 绿色便携版 (.zip)",
    };
  }
  if (lower.endsWith(".run")) {
    return {
      id: `linux-installer-${arch}`,
      platform: "linux",
      arch,
      format: "run",
      label: "Linux Universal Installer (.run)",
      label_zh: "Linux 通用一键安装程序 (.run)",
    };
  }
  if (lower.endsWith(".deb")) {
    return {
      id: `linux-deb-${arch === "x86_64" ? "amd64" : arch}`,
      platform: "linux",
      arch,
      format: "deb",
      label: "Debian / Ubuntu (.deb)",
      label_zh: "Debian / Ubuntu 安装包 (.deb)",
    };
  }
  if (lower.endsWith(".rpm")) {
    return {
      id: `linux-rpm-${arch}`,
      platform: "linux",
      arch,
      format: "rpm",
      label: "Fedora / RHEL / openSUSE (.rpm)",
      label_zh: "Fedora / RHEL 安装包 (.rpm)",
    };
  }
  if (lower.endsWith(".appimage")) {
    return {
      id: `linux-appimage-${arch}`,
      platform: "linux",
      arch,
      format: "AppImage",
      label: "Linux AppImage (.AppImage)",
      label_zh: "Linux 便携镜像 (.AppImage)",
    };
  }
  if (lower.endsWith(".dmg") || lower.endsWith(".pkg")) {
    const format = lower.endsWith(".dmg") ? "dmg" : "pkg";
    return {
      id: `macos-${format}-${arch}`,
      platform: "macos",
      arch,
      format,
      label: `macOS Installer (.${format})`,
      label_zh: `macOS 安装包 (.${format})`,
    };
  }
  if (lower.endsWith(".tar.gz") || lower.endsWith(".tgz")) {
    const platform: ReleaseArtifact["platform"] =
      lower.includes("darwin") || lower.includes("macos")
        ? "macos"
        : lower.includes("win")
          ? "windows"
          : "linux";
    const isServer = lower.includes("server") || lower.startsWith("dmrun-linux");
    return {
      id: `${platform}-tar-${arch}`,
      platform,
      arch,
      format: "tar.gz",
      label: isServer ? "Linux Server Archive (.tar.gz)" : "Linux Portable Archive (.tar.gz)",
      label_zh: isServer ? "Linux 服务端压缩包 (.tar.gz)" : "Linux 便携压缩包 (.tar.gz)",
    };
  }
  const platform: ReleaseArtifact["platform"] =
    lower.includes("win")
      ? "windows"
      : lower.includes("darwin") || lower.includes("macos")
        ? "macos"
        : lower.includes("linux")
          ? "linux"
          : "other";
  const format = filename.split(".").pop() || "bin";
  return {
    id: filename.toLowerCase().replace(/[^a-z0-9._-]+/g, "-"),
    platform,
    arch,
    format,
    label: filename,
    label_zh: filename,
  };
}

function buildArtifactUrls(
  filename: string,
  globalOrigin: string,
  cnOrigin: string,
): { global: string; cn: string } {
  const encoded = encodeURIComponent(filename);
  return {
    global: `${globalOrigin}/releases/${encoded}`,
    cn: `${cnOrigin}/releases/${encoded}`,
  };
}

function buildMirrorFiles(
  artifacts: ReleaseArtifact[],
  mirror: DownloadMirrorId,
): MirrorArtifactEntry[] {
  return artifacts.map((a) => ({
    os: a.platform,
    label: mirror === "cn" ? a.label_zh : a.label,
    label_zh: a.label_zh,
    filename: a.filename,
    url: mirror === "cn" ? a.urls.cn : a.urls.global,
    sha256: a.sha256,
    sizeBytes: a.size_bytes,
  }));
}

function inferDeltaPlatformArch(
  filename: string,
  hintPlatform?: string,
  hintArch?: string,
  platformKey?: string,
): { platform: ReleaseArtifact["platform"]; arch: string } {
  let rawPlat = (hintPlatform ?? "").trim().toLowerCase();
  let rawArch = (hintArch ?? "").trim().toLowerCase();

  if (platformKey && (!rawPlat || !rawArch)) {
    const keyLower = platformKey.trim().toLowerCase();
    const parts = keyLower.split("-");
    if (!rawPlat && parts[0]) {
      rawPlat = parts[0];
    }
    if (!rawArch && parts.length > 1) {
      rawArch = parts.slice(1).join("-");
    }
  }

  const lower = filename.toLowerCase();
  const platform: ReleaseArtifact["platform"] =
    rawPlat === "windows" || rawPlat === "win" || rawPlat === "win32"
      ? "windows"
      : rawPlat === "linux"
        ? "linux"
        : rawPlat === "macos" || rawPlat === "darwin"
          ? "macos"
          : lower.includes("windows") || lower.includes("win64") || lower.includes("win32")
            ? "windows"
            : lower.includes("linux")
              ? "linux"
              : lower.includes("macos") || lower.includes("darwin")
                ? "macos"
                : "other";

  const arch = rawArch
    ? rawArch === "amd64"
      ? "x86_64"
      : rawArch
    : lower.includes("arm64") || lower.includes("aarch64")
      ? "arm64"
      : lower.includes("i686") || lower.includes("win32")
        ? "x86"
        : "x86_64";

  return { platform, arch };
}

function extractFilenameFromUrl(rawUrl: unknown): string {
  if (typeof rawUrl !== "string") return "";
  const trimmed = rawUrl.trim();
  if (!trimmed) return "";
  try {
    const parsed = new URL(trimmed);
    const leaf = decodeURIComponent(parsed.pathname.split("/").pop() ?? "");
    return isValidReleaseFilename(leaf) ? leaf : "";
  } catch {
    const leaf = trimmed.split("/").pop() ?? "";
    return isValidReleaseFilename(leaf) ? leaf : "";
  }
}

function normalizeDeltaEntry(
  raw: unknown,
  globalOrigin: string,
  cnOrigin: string,
  preferredMirror: DownloadMirrorId,
  hints?: { platform?: string; arch?: string; platformKey?: string },
): ReleaseDeltaEntry | null {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return null;
  const rec = raw as Record<string, unknown>;

  const urlsObj =
    typeof rec["urls"] === "object" && rec["urls"] !== null && !Array.isArray(rec["urls"])
      ? (rec["urls"] as Record<string, unknown>)
      : null;

  let filename = typeof rec["filename"] === "string" ? rec["filename"].trim() : "";
  if (!isValidReleaseFilename(filename)) {
    filename =
      extractFilenameFromUrl(rec["url"]) ||
      extractFilenameFromUrl(urlsObj?.["global"]) ||
      extractFilenameFromUrl(urlsObj?.["cn"]);
  }
  if (!isValidReleaseFilename(filename)) return null;

  const fromSha = parseSha256DigestField(rec["from_sha256"] ?? rec["fromSha256"]);
  const toSha = parseSha256DigestField(rec["to_sha256"] ?? rec["toSha256"]);
  const patchSha = parseSha256DigestField(rec["patch_sha256"] ?? rec["patchSha256"]);
  if (!fromSha || !toSha || !patchSha) return null;

  const fromVersionRaw =
    typeof rec["from_version"] === "string"
      ? rec["from_version"].trim()
      : typeof rec["fromVersion"] === "string"
        ? rec["fromVersion"].trim()
        : "";
  const fromVersion = fromVersionRaw.replace(/^v(?=\d)/i, "");

  const rawSize = rec["size"] ?? rec["size_bytes"] ?? rec["sizeBytes"];
  const size =
    typeof rawSize === "number" && Number.isFinite(rawSize) && rawSize > 0
      ? Math.trunc(rawSize)
      : 0;

  const format =
    typeof rec["format"] === "string" && rec["format"].trim().length > 0
      ? rec["format"].trim()
      : "dmrpatch-v1";

  const { platform, arch } = inferDeltaPlatformArch(
    filename,
    typeof rec["platform"] === "string" ? rec["platform"] : hints?.platform,
    typeof rec["arch"] === "string" ? rec["arch"] : hints?.arch,
    hints?.platformKey,
  );

  const urls = buildArtifactUrls(filename, globalOrigin, cnOrigin);
  return {
    platform,
    arch,
    from_version: fromVersion,
    from_sha256: fromSha,
    to_sha256: toSha,
    patch_sha256: patchSha,
    size,
    size_bytes: size,
    filename,
    url: preferredMirror === "cn" ? urls.cn : urls.global,
    urls,
    format,
  };
}

function buildPlatformsAndDeltas(
  entries: ReleaseDeltaEntry[],
  existingPlatforms?: Record<string, unknown>,
): {
  platforms?: Record<string, PlatformReleaseEntry>;
  deltas?: ReleaseDeltaEntry[];
} {
  const deduped: ReleaseDeltaEntry[] = [];
  const seen = new Set<string>();
  for (const d of entries) {
    const key = `${d.platform}-${d.arch}:${d.from_sha256}:${d.to_sha256}:${d.patch_sha256}`;
    if (seen.has(key)) continue;
    seen.add(key);
    deduped.push(d);
  }

  const platforms: Record<string, PlatformReleaseEntry> = {};
  if (existingPlatforms) {
    for (const [k, v] of Object.entries(existingPlatforms)) {
      if (typeof v === "object" && v !== null && !Array.isArray(v)) {
        const copy: Record<string, unknown> = { ...(v as Record<string, unknown>) };
        delete copy["deltas"];
        platforms[k] = { ...copy, deltas: [] };
      }
    }
  }

  for (const d of deduped) {
    const platKey = `${d.platform}-${d.arch}`;
    if (!platforms[platKey]) {
      platforms[platKey] = { deltas: [] };
    }
    platforms[platKey]!.deltas.push(d);
  }

  const hasPlatforms = Object.keys(platforms).length > 0;
  return {
    ...(hasPlatforms ? { platforms } : {}),
    ...(deduped.length > 0 ? { deltas: deduped } : {}),
  };
}

function parseDeltaJsonRecords(
  raw: unknown,
  fallbackFilename?: string,
): CachedGitHubDeltaRecord[] {
  const out: CachedGitHubDeltaRecord[] = [];
  const pushItem = (item: unknown, hints?: { platform?: string; arch?: string; platformKey?: string }) => {
    if (typeof item !== "object" || item === null || Array.isArray(item)) return;
    const rec = item as Record<string, unknown>;
    let filename = typeof rec["filename"] === "string" ? rec["filename"].trim() : "";
    if (!isValidReleaseFilename(filename)) {
      filename = extractFilenameFromUrl(rec["url"]) || (fallbackFilename ?? "");
    }
    if (!isValidReleaseFilename(filename)) return;
    const fromSha = parseSha256DigestField(rec["from_sha256"] ?? rec["fromSha256"]);
    const toSha = parseSha256DigestField(rec["to_sha256"] ?? rec["toSha256"]);
    const patchSha = parseSha256DigestField(rec["patch_sha256"] ?? rec["patchSha256"]);
    if (!fromSha || !toSha || !patchSha) return;
    const fromVersionRaw =
      typeof rec["from_version"] === "string"
        ? rec["from_version"].trim()
        : typeof rec["fromVersion"] === "string"
          ? rec["fromVersion"].trim()
          : "";
    const rawSize = rec["size"] ?? rec["size_bytes"] ?? rec["sizeBytes"];
    const size =
      typeof rawSize === "number" && Number.isFinite(rawSize) && rawSize > 0
        ? Math.trunc(rawSize)
        : 0;
    const { platform, arch } = inferDeltaPlatformArch(
      filename,
      typeof rec["platform"] === "string" ? rec["platform"] : hints?.platform,
      typeof rec["arch"] === "string" ? rec["arch"] : hints?.arch,
      hints?.platformKey,
    );
    out.push({
      platform,
      arch,
      from_version: fromVersionRaw.replace(/^v(?=\d)/i, ""),
      from_sha256: fromSha,
      to_sha256: toSha,
      patch_sha256: patchSha,
      size,
      filename,
      format:
        typeof rec["format"] === "string" && rec["format"].trim().length > 0
          ? rec["format"].trim()
          : "dmrpatch-v1",
    });
  };

  if (Array.isArray(raw)) {
    for (const item of raw) pushItem(item);
    return out;
  }
  if (typeof raw !== "object" || raw === null) return out;
  const obj = raw as Record<string, unknown>;
  if (Array.isArray(obj["deltas"])) {
    for (const item of obj["deltas"]) pushItem(item);
  }
  if (typeof obj["platforms"] === "object" && obj["platforms"] !== null && !Array.isArray(obj["platforms"])) {
    for (const [platKey, platVal] of Object.entries(obj["platforms"] as Record<string, unknown>)) {
      if (typeof platVal === "object" && platVal !== null && !Array.isArray(platVal)) {
        const platDeltas = (platVal as Record<string, unknown>)["deltas"];
        if (Array.isArray(platDeltas)) {
          for (const item of platDeltas) pushItem(item, { platformKey: platKey });
        }
      }
    }
  }
  if (out.length === 0) {
    pushItem(obj);
  }
  return out;
}

function originHost(origin: string, fallback: string): string {
  try {
    return new URL(origin).host || fallback;
  } catch {
    return fallback;
  }
}

function buildMirrorsBlock(
  globalOrigin: string,
  cnOrigin: string,
  artifacts: ReleaseArtifact[],
  tag?: string,
): ReleaseManifest["mirrors"] {
  const pathSuffix = tag ? `/releases/${encodeURIComponent(tag)}` : "/releases";
  return {
    global: {
      label: `Global CDN (${originHost(globalOrigin, "dmrun.org")})`,
      base_url: `${globalOrigin}${pathSuffix}`,
      baseUrl: globalOrigin,
      files: buildMirrorFiles(artifacts, "global"),
    },
    cn: {
      label: `区域镜像 (${originHost(cnOrigin, "dmrun.org")})`,
      base_url: `${cnOrigin}${pathSuffix}`,
      baseUrl: cnOrigin,
      files: buildMirrorFiles(artifacts, "cn"),
    },
  };
}

function buildVersionedArtifactUrls(
  tag: string,
  filename: string,
  globalOrigin: string,
  cnOrigin: string,
): { global: string; cn: string } {
  const encodedTag = encodeURIComponent(tag);
  const encodedFile = encodeURIComponent(filename);
  return {
    global: `${globalOrigin}/releases/${encodedTag}/${encodedFile}`,
    cn: `${cnOrigin}/releases/${encodedTag}/${encodedFile}`,
  };
}

function parseSha256DigestField(raw: unknown): string {
  if (typeof raw !== "string") return "";
  const trimmed = raw.trim();
  const withoutPrefix = trimmed.toLowerCase().startsWith("sha256:")
    ? trimmed.slice("sha256:".length).trim()
    : trimmed;
  return SHA256_HEX_RE.test(withoutPrefix) ? withoutPrefix.toLowerCase() : "";
}

function parseChecksumsText(text: string, fallbackTargetFilename?: string): Map<string, string> {
  const map = new Map<string, string>();
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const pairMatch = /^([0-9a-fA-F]{64})\s+\*?(.+)$/.exec(line);
    if (pairMatch) {
      const digest = pairMatch[1]!.toLowerCase();
      const rawName = pairMatch[2]!.trim();
      const baseName = rawName.split(/[\\/]/).pop() ?? rawName;
      if (isValidReleaseFilename(baseName)) {
        map.set(baseName, digest);
      }
      continue;
    }
    if (fallbackTargetFilename && SHA256_HEX_RE.test(line)) {
      map.set(fallbackTargetFilename, line.toLowerCase());
    }
  }
  return map;
}

async function readBoundedText(response: Response, maxBytes: number): Promise<string | null> {
  const reader = response.body?.getReader();
  if (!reader) return null;
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (value) {
        total += value.byteLength;
        if (total > maxBytes) {
          await reader.cancel();
          return null;
        }
        chunks.push(value);
      }
    }
  } finally {
    reader.releaseLock();
  }
  const merged = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return new TextDecoder("utf-8").decode(merged);
}

async function fetchGitHubAssetResponse(
  asset: Pick<GitHubAssetRecord, "url" | "browser_download_url">,
  env: ReleaseEnvLike,
  forwardHeaders?: Headers,
): Promise<Response> {
  const fetchFn = env.fetchReleaseUpstream ?? fetch;
  const token = env.GITHUB_TOKEN?.trim();

  if (token) {
    const apiHeaders = new Headers({
      Accept: "application/octet-stream",
      "User-Agent": GITHUB_USER_AGENT,
      Authorization: `Bearer ${token}`,
    });
    const redirectResp = await fetchFn(asset.url, {
      method: "GET",
      headers: apiHeaders,
      redirect: "manual",
    });

    if (
      redirectResp.status === 301 ||
      redirectResp.status === 302 ||
      redirectResp.status === 303 ||
      redirectResp.status === 307 ||
      redirectResp.status === 308
    ) {
      const location = redirectResp.headers.get("Location")?.trim();
      await redirectResp.body?.cancel().catch(() => {});
      if (!location || !(location.startsWith("https://") || location.startsWith("http://"))) {
        throw new Error("GitHub asset redirect missing valid Location header");
      }
      const cdnHeaders = new Headers({
        "User-Agent": GITHUB_USER_AGENT,
        Accept: "*/*",
      });
      if (forwardHeaders) {
        for (const h of ["Range", "If-None-Match", "If-Modified-Since"]) {
          const v = forwardHeaders.get(h);
          if (v) cdnHeaders.set(h, v);
        }
      }
      // Signed CDN URL MUST NOT receive the GitHub Authorization header.
      return fetchFn(location, {
        method: "GET",
        headers: cdnHeaders,
        redirect: "follow",
      });
    }

    return redirectResp;
  }

  const publicHeaders = new Headers({
    "User-Agent": GITHUB_USER_AGENT,
    Accept: "*/*",
  });
  if (forwardHeaders) {
    for (const h of ["Range", "If-None-Match", "If-Modified-Since"]) {
      const v = forwardHeaders.get(h);
      if (v) publicHeaders.set(h, v);
    }
  }
  return fetchFn(asset.browser_download_url, {
    method: "GET",
    headers: publicHeaders,
    redirect: "follow",
  });
}

async function parseGitHubReleaseObject(
  rec: Record<string, unknown>,
  env: ReleaseEnvLike,
  fallbackTag: string,
  includeDeltas: boolean,
): Promise<CachedGitHubRelease> {
  const tagName =
    typeof rec["tag_name"] === "string" && rec["tag_name"].trim().length > 0
      ? rec["tag_name"].trim()
      : fallbackTag === "latest"
        ? `v${env.RELEASE_VERSION?.trim() || DEFAULT_RELEASE_VERSION}`
        : fallbackTag;
  const version = tagName.replace(/^v(?=\d)/i, "");
  const publishedAt =
    typeof rec["published_at"] === "string" && rec["published_at"].trim().length > 0
      ? rec["published_at"].trim()
      : typeof rec["created_at"] === "string" && rec["created_at"].trim().length > 0
        ? rec["created_at"].trim()
        : new Date().toISOString();
  const releaseNotes = typeof rec["body"] === "string" ? stripPgpSignature(rec["body"]) : "";

  const rawAssets = Array.isArray(rec["assets"]) ? rec["assets"] : [];
  const assets: GitHubAssetRecord[] = [];
  for (const item of rawAssets) {
    if (typeof item !== "object" || item === null || Array.isArray(item)) continue;
    const a = item as Record<string, unknown>;
    const name = typeof a["name"] === "string" ? a["name"].trim() : "";
    const url = typeof a["url"] === "string" ? a["url"].trim() : "";
    const browserDownloadUrl =
      typeof a["browser_download_url"] === "string" ? a["browser_download_url"].trim() : "";
    const id = typeof a["id"] === "number" && Number.isFinite(a["id"]) ? Math.trunc(a["id"]) : 0;
    const size =
      typeof a["size"] === "number" && Number.isFinite(a["size"]) && a["size"] >= 0
        ? Math.trunc(a["size"])
        : 0;
    if (!isValidReleaseFilename(name) || (!url && !browserDownloadUrl)) continue;
    assets.push({
      id,
      name,
      size,
      url,
      browser_download_url: browserDownloadUrl,
      content_type: typeof a["content_type"] === "string" ? a["content_type"] : undefined,
      sha256: parseSha256DigestField(a["digest"]),
    });
  }

  // Enrich missing SHA-256 digests from SHA256SUMS / *.sha256 assets if present in the release.
  const needsDigest = assets.some((a) => !isAuxiliaryReleaseAsset(a.name) && !a.sha256);
  if (needsDigest) {
    const digestMap = new Map<string, string>();
    const sumsAsset = assets.find((a) => isChecksumsManifestAsset(a.name));
    if (sumsAsset) {
      try {
        const sumsResp = await fetchGitHubAssetResponse(sumsAsset, env);
        if (sumsResp.ok) {
          const text = await readBoundedText(sumsResp, MAX_CHECKSUM_FILE_BYTES);
          if (text) {
            for (const [k, v] of parseChecksumsText(text)) {
              digestMap.set(k, v);
            }
          }
        } else {
          await sumsResp.body?.cancel().catch(() => {});
        }
      } catch {
        // Checksum enrichment is best-effort.
      }
    }

    const sidecarTasks = assets
      .filter((a) => !isAuxiliaryReleaseAsset(a.name) && !a.sha256 && !digestMap.has(a.name))
      .map(async (target) => {
        const sidecar = assets.find((a) => a.name === `${target.name}.sha256`);
        if (!sidecar) return;
        try {
          const sidecarResp = await fetchGitHubAssetResponse(sidecar, env);
          if (sidecarResp.ok) {
            const text = await readBoundedText(sidecarResp, 4096);
            if (text) {
              for (const [k, v] of parseChecksumsText(text, target.name)) {
                digestMap.set(k, v);
              }
            }
          } else {
            await sidecarResp.body?.cancel().catch(() => {});
          }
        } catch {
          // Best-effort per-asset digest lookup.
        }
      });
    await Promise.all(sidecarTasks);

    for (const asset of assets) {
      if (!asset.sha256) {
        const found = digestMap.get(asset.name);
        if (found) asset.sha256 = found;
      }
    }
  }

  // Enrich incremental delta metadata from `deltas.json` and/or `*.dmrpatch.json` sidecars if present.
  const discoveredDeltas: CachedGitHubDeltaRecord[] = [];
  if (includeDeltas) {
    const deltaJsonAssets = assets.filter(
      (a) =>
        a.name.toLowerCase() === "deltas.json" ||
        a.name.toLowerCase().endsWith(".dmrpatch.json"),
    );
    if (deltaJsonAssets.length > 0) {
      await Promise.all(
        deltaJsonAssets.map(async (metaAsset) => {
          try {
            const resp = await fetchGitHubAssetResponse(metaAsset, env);
            if (!resp.ok) {
              await resp.body?.cancel().catch(() => {});
              return;
            }
            const text = await readBoundedText(resp, MAX_CHECKSUM_FILE_BYTES);
            if (!text) return;
            const parsed: unknown = JSON.parse(text);
            const fallbackName = metaAsset.name.toLowerCase().endsWith(".dmrpatch.json")
              ? metaAsset.name.slice(0, -".json".length)
              : undefined;
            for (const item of parseDeltaJsonRecords(parsed, fallbackName)) {
              const patchAsset = assets.find((a) => a.name === item.filename);
              if (!patchAsset) continue;
              if (item.size <= 0 && patchAsset.size > 0) {
                item.size = patchAsset.size;
              }
              discoveredDeltas.push(item);
            }
          } catch {
            // Best-effort delta metadata enrichment.
          }
        }),
      );
    }
  }

  return {
    tag_name: tagName,
    version,
    published_at: publishedAt,
    release_notes: releaseNotes,
    assets,
    ...(discoveredDeltas.length > 0 ? { deltas: discoveredDeltas } : {}),
  };
}

async function fetchGitHubRelease(
  env: ReleaseEnvLike,
  ctx?: WorkerExecutionContextLike,
  bypassCache = false,
): Promise<{ ok: true; release: CachedGitHubRelease } | { ok: false; status: number }> {
  const repo = env.GITHUB_RELEASES_REPO?.trim() || DEFAULT_GITHUB_REPO;
  if (!SAFE_REPO_RE.test(repo)) {
    return { ok: false, status: 503 };
  }
  const tag = env.GITHUB_RELEASE_TAG?.trim() || "latest";
  const edgeCache = getDefaultEdgeCache();
  const cacheKey = new Request(
    `https://dmrun-internal.cache/github-release/${repo}/${encodeURIComponent(tag)}`,
    { method: "GET" },
  );

  if (edgeCache && !bypassCache) {
    const cached = await edgeCache.match(cacheKey);
    if (cached) {
      try {
        const parsed = (await cached.json()) as CachedGitHubRelease;
        if (parsed && Array.isArray(parsed.assets)) {
          return { ok: true, release: parsed };
        }
      } catch {
        // Ignore corrupt edge cache entry.
      }
    }
  }

  const apiUrl =
    tag === "latest"
      ? `https://api.github.com/repos/${repo}/releases/latest`
      : `https://api.github.com/repos/${repo}/releases/tags/${encodeURIComponent(tag)}`;

  const apiHeaders = new Headers({
    Accept: "application/vnd.github+json",
    "User-Agent": GITHUB_USER_AGENT,
  });
  const token = env.GITHUB_TOKEN?.trim();
  if (token) {
    apiHeaders.set("Authorization", `Bearer ${token}`);
  }

  const fetchFn = env.fetchReleaseUpstream ?? fetch;
  let resp: Response;
  try {
    resp = await fetchFn(apiUrl, {
      method: "GET",
      headers: apiHeaders,
      redirect: "follow",
    });
  } catch (error) {
    console.error(
      JSON.stringify({
        message: "github_release_api_fetch_failed",
        repo,
        tag,
        error: error instanceof Error ? error.message : String(error),
      }),
    );
    return { ok: false, status: 502 };
  }

  if (resp.status === 404) {
    await resp.body?.cancel().catch(() => {});
    return { ok: false, status: 404 };
  }
  if (!resp.ok) {
    await resp.body?.cancel().catch(() => {});
    console.error(
      JSON.stringify({
        message: "github_release_api_non_ok",
        repo,
        tag,
        status: resp.status,
      }),
    );
    return { ok: false, status: 502 };
  }

  let data: unknown;
  try {
    data = await resp.json();
  } catch {
    return { ok: false, status: 502 };
  }
  if (typeof data !== "object" || data === null || Array.isArray(data)) {
    return { ok: false, status: 502 };
  }

  const release = await parseGitHubReleaseObject(data as Record<string, unknown>, env, tag, true);

  if (edgeCache) {
    const cacheResp = new Response(JSON.stringify(release), {
      status: 200,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": `public, max-age=${GITHUB_RELEASE_CACHE_SECS}`,
      },
    });
    if (ctx) {
      ctx.waitUntil(edgeCache.put(cacheKey, cacheResp));
    } else {
      await edgeCache.put(cacheKey, cacheResp).catch(() => {});
    }
  }

  return { ok: true, release };
}

async function fetchGitHubRecentReleases(
  env: ReleaseEnvLike,
  ctx?: WorkerExecutionContextLike,
  limit = DEFAULT_RELEASE_HISTORY_LIMIT,
  bypassCache = false,
): Promise<{ ok: true; releases: CachedGitHubRelease[] } | { ok: false; status: number }> {
  const repo = env.GITHUB_RELEASES_REPO?.trim() || DEFAULT_GITHUB_REPO;
  if (!SAFE_REPO_RE.test(repo)) {
    return { ok: false, status: 503 };
  }
  const safeLimit = Math.max(1, Math.min(MAX_RELEASE_HISTORY_LIMIT, Math.trunc(limit)));
  const edgeCache = getDefaultEdgeCache();
  const cacheKey = new Request(
    `https://dmrun-internal.cache/github-releases-history/${repo}/${safeLimit}`,
    { method: "GET" },
  );

  if (edgeCache && !bypassCache) {
    const cached = await edgeCache.match(cacheKey);
    if (cached) {
      try {
        const parsed = (await cached.json()) as CachedGitHubRelease[];
        if (Array.isArray(parsed) && parsed.length > 0) {
          return { ok: true, releases: parsed };
        }
      } catch {
        // Ignore corrupt edge cache entry.
      }
    }
  }

  const perPage = Math.min(25, Math.max(safeLimit * 2, 10));
  const apiUrl = `https://api.github.com/repos/${repo}/releases?per_page=${perPage}`;
  const apiHeaders = new Headers({
    Accept: "application/vnd.github+json",
    "User-Agent": GITHUB_USER_AGENT,
  });
  const token = env.GITHUB_TOKEN?.trim();
  if (token) {
    apiHeaders.set("Authorization", `Bearer ${token}`);
  }

  const fetchFn = env.fetchReleaseUpstream ?? fetch;
  let resp: Response;
  try {
    resp = await fetchFn(apiUrl, {
      method: "GET",
      headers: apiHeaders,
      redirect: "follow",
    });
  } catch {
    return { ok: false, status: 502 };
  }
  if (!resp.ok) {
    await resp.body?.cancel().catch(() => {});
    return { ok: false, status: resp.status === 404 ? 404 : 502 };
  }

  let data: unknown;
  try {
    data = await resp.json();
  } catch {
    return { ok: false, status: 502 };
  }
  if (!Array.isArray(data)) {
    return { ok: false, status: 502 };
  }

  const candidates: Record<string, unknown>[] = [];
  for (const item of data) {
    if (typeof item !== "object" || item === null || Array.isArray(item)) continue;
    const rec = item as Record<string, unknown>;
    if (rec["draft"] === true || rec["prerelease"] === true) continue;
    const rawTag = typeof rec["tag_name"] === "string" ? rec["tag_name"].trim() : "";
    if (!isValidReleaseTag(rawTag)) continue;
    const rawAssets = Array.isArray(rec["assets"]) ? rec["assets"] : [];
    const hasPrimary = rawAssets.some((a) => {
      if (typeof a !== "object" || a === null) return false;
      const n = typeof (a as Record<string, unknown>)["name"] === "string"
        ? String((a as Record<string, unknown>)["name"]).trim()
        : "";
      return isValidReleaseFilename(n) && !isAuxiliaryReleaseAsset(n);
    });
    if (!hasPrimary) continue;
    candidates.push(rec);
    if (candidates.length >= safeLimit) break;
  }

  const releases = await Promise.all(
    candidates.map((rec) =>
      parseGitHubReleaseObject(rec, env, String(rec["tag_name"] ?? ""), false),
    ),
  );

  if (edgeCache && releases.length > 0) {
    const cacheResp = new Response(JSON.stringify(releases), {
      status: 200,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": `public, max-age=${GITHUB_RELEASE_CACHE_SECS}`,
      },
    });
    if (ctx) {
      ctx.waitUntil(edgeCache.put(cacheKey, cacheResp));
    } else {
      await edgeCache.put(cacheKey, cacheResp).catch(() => {});
    }
  }

  return { ok: true, releases };
}

function buildHistoryEntryFromGitHubRelease(
  release: CachedGitHubRelease,
  latestTagOrVersion: string,
  env: ReleaseEnvLike,
  preferredMirror: DownloadMirrorId,
): ReleaseHistoryEntry {
  const globalOrigin = cleanOrigin(env.GLOBAL_DL_ORIGIN, DEFAULT_GLOBAL_DL_ORIGIN);
  const cnOrigin = cleanOrigin(env.CN_DL_ORIGIN, DEFAULT_CN_DL_ORIGIN);
  const primaryAssets = release.assets.filter((a) => !isAuxiliaryReleaseAsset(a.name));
  const selected = primaryAssets.length > 0 ? primaryAssets : release.assets;

  const artifacts: ReleaseArtifact[] = selected.map((asset) => {
    const meta = inferArtifactMetadata(asset.name);
    const urls = buildVersionedArtifactUrls(release.tag_name, asset.name, globalOrigin, cnOrigin);
    return {
      ...meta,
      filename: asset.name,
      sha256: asset.sha256,
      size_bytes: asset.size,
      url: preferredMirror === "cn" ? urls.cn : urls.global,
      urls,
    };
  });

  const normLatest = latestTagOrVersion.replace(/^v(?=\d)/i, "");
  return {
    version: release.version,
    tag: release.tag_name,
    published_at: release.published_at,
    ...(release.release_notes ? { release_notes: release.release_notes } : {}),
    is_latest: release.tag_name === latestTagOrVersion || release.version === normLatest,
    mirrors: buildMirrorsBlock(globalOrigin, cnOrigin, artifacts, release.tag_name),
    artifacts,
  };
}

function buildManifestFromGitHubRelease(
  release: CachedGitHubRelease,
  env: ReleaseEnvLike,
  preferredMirror: DownloadMirrorId,
): ReleaseManifest {
  const globalOrigin = cleanOrigin(env.GLOBAL_DL_ORIGIN, DEFAULT_GLOBAL_DL_ORIGIN);
  const cnOrigin = cleanOrigin(env.CN_DL_ORIGIN, DEFAULT_CN_DL_ORIGIN);

  const primaryAssets = release.assets.filter((a) => !isAuxiliaryReleaseAsset(a.name));
  const selected = primaryAssets.length > 0 ? primaryAssets : release.assets;

  const artifacts: ReleaseArtifact[] = selected.map((asset) => {
    const meta = inferArtifactMetadata(asset.name);
    const urls = buildArtifactUrls(asset.name, globalOrigin, cnOrigin);
    return {
      ...meta,
      filename: asset.name,
      sha256: asset.sha256,
      size_bytes: asset.size,
      url: preferredMirror === "cn" ? urls.cn : urls.global,
      urls,
    };
  });

  const normalizedDeltas: ReleaseDeltaEntry[] = (release.deltas ?? [])
    .map((d) => normalizeDeltaEntry(d, globalOrigin, cnOrigin, preferredMirror))
    .filter((d): d is ReleaseDeltaEntry => d !== null);
  const deltaBlocks = buildPlatformsAndDeltas(normalizedDeltas);

  return {
    schema_version: 1,
    version: release.version,
    tag: release.tag_name,
    published_at: release.published_at,
    release_notes: release.release_notes,
    default_mirror: preferredMirror,
    mirrors: buildMirrorsBlock(globalOrigin, cnOrigin, artifacts),
    artifacts,
    ...deltaBlocks,
  };
}

function defaultCatalogManifest(
  env: ReleaseEnvLike,
  preferredMirror: DownloadMirrorId,
): ReleaseManifest {
  const version = env.RELEASE_VERSION?.trim() || DEFAULT_RELEASE_VERSION;
  const globalOrigin = cleanOrigin(env.GLOBAL_DL_ORIGIN, DEFAULT_GLOBAL_DL_ORIGIN);
  const cnOrigin = cleanOrigin(env.CN_DL_ORIGIN, DEFAULT_CN_DL_ORIGIN);
  const rpmVer = version.replace(/-/g, "_");

  const specs: Array<Omit<ReleaseArtifact, "url" | "urls">> = [
    {
      id: "windows-setup-x86_64",
      platform: "windows",
      arch: "x86_64",
      format: "exe",
      label: "Windows Installer (.exe)",
      label_zh: "Windows 一键安装程序 (.exe)",
      filename: "DMRun-Client-Setup-x86_64.exe",
      sha256: "",
      size_bytes: 0,
    },
    {
      id: "windows-portable-x86_64",
      platform: "windows",
      arch: "x86_64",
      format: "zip",
      label: "Windows Portable (.zip)",
      label_zh: "Windows 绿色便携版 (.zip)",
      filename: "dmrun-client-windows-x86_64.zip",
      sha256: "",
      size_bytes: 0,
    },
    {
      id: "linux-installer-x86_64",
      platform: "linux",
      arch: "x86_64",
      format: "run",
      label: "Linux Universal Installer (.run)",
      label_zh: "Linux 通用一键安装程序 (.run)",
      filename: "dmrun-client-linux-x86_64-installer.run",
      sha256: "",
      size_bytes: 0,
    },
    {
      id: "linux-deb-amd64",
      platform: "linux",
      arch: "x86_64",
      format: "deb",
      label: "Debian / Ubuntu (.deb)",
      label_zh: "Debian / Ubuntu 安装包 (.deb)",
      filename: `dmrun-client_${version}_amd64.deb`,
      sha256: "",
      size_bytes: 0,
    },
    {
      id: "linux-rpm-x86_64",
      platform: "linux",
      arch: "x86_64",
      format: "rpm",
      label: "Fedora / RHEL / openSUSE (.rpm)",
      label_zh: "Fedora / RHEL 安装包 (.rpm)",
      filename: `dmrun-client-${rpmVer}-1.x86_64.rpm`,
      sha256: "",
      size_bytes: 0,
    },
    {
      id: "linux-tar-x86_64",
      platform: "linux",
      arch: "x86_64",
      format: "tar.gz",
      label: "Linux Portable Archive (.tar.gz)",
      label_zh: "Linux 便携压缩包 (.tar.gz)",
      filename: "dmrun-client-linux-x86_64.tar.gz",
      sha256: "",
      size_bytes: 0,
    },
  ];

  const artifacts: ReleaseArtifact[] = specs.map((spec) => {
    const urls = buildArtifactUrls(spec.filename, globalOrigin, cnOrigin);
    return {
      ...spec,
      url: preferredMirror === "cn" ? urls.cn : urls.global,
      urls,
    };
  });

  return {
    schema_version: 1,
    version,
    published_at: "2026-12-09T00:00:00Z",
    default_mirror: preferredMirror,
    mirrors: buildMirrorsBlock(globalOrigin, cnOrigin, artifacts),
    artifacts,
  };
}

/**
 * Normalize an arbitrary manifest object (from R2, env JSON, or upstream Hub) and
 * rewrite primary artifact URLs to the requested mirror (`global` or `cn`).
 */
export function normalizeReleaseManifest(
  raw: unknown,
  env: ReleaseEnvLike,
  preferredMirror: DownloadMirrorId,
): ReleaseManifest {
  const fallback = defaultCatalogManifest(env, preferredMirror);
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    return fallback;
  }
  const obj = raw as Record<string, unknown>;
  const globalOrigin = cleanOrigin(env.GLOBAL_DL_ORIGIN, DEFAULT_GLOBAL_DL_ORIGIN);
  const cnOrigin = cleanOrigin(env.CN_DL_ORIGIN, DEFAULT_CN_DL_ORIGIN);

  const version =
    typeof obj["version"] === "string" && obj["version"].trim().length > 0
      ? obj["version"].trim()
      : fallback.version;
  const tag =
    typeof obj["tag"] === "string" && obj["tag"].trim().length > 0 ? obj["tag"].trim() : undefined;
  const publishedAt =
    typeof obj["published_at"] === "string" && obj["published_at"].trim().length > 0
      ? obj["published_at"].trim()
      : fallback.published_at;
  const releaseNotes =
    typeof obj["release_notes"] === "string" ? stripPgpSignature(obj["release_notes"]) : undefined;

  const rawArtifacts = Array.isArray(obj["artifacts"]) ? obj["artifacts"] : null;
  const artifacts: ReleaseArtifact[] = [];
  const rawDeltasCollected: ReleaseDeltaEntry[] = [];
  if (rawArtifacts) {
    for (const item of rawArtifacts) {
      if (typeof item !== "object" || item === null || Array.isArray(item)) continue;
      const rec = item as Record<string, unknown>;
      const filename = typeof rec["filename"] === "string" ? rec["filename"].trim() : "";
      if (!isValidReleaseFilename(filename)) continue;
      const defaultUrls = buildArtifactUrls(filename, globalOrigin, cnOrigin);
      const globalUrl = defaultUrls.global;
      const cnUrl = defaultUrls.cn;
      const rawPlat =
        typeof rec["platform"] === "string" ? rec["platform"].trim().toLowerCase() : "other";
      const platform: ReleaseArtifact["platform"] =
        rawPlat === "windows" || rawPlat === "linux" || rawPlat === "macos" ? rawPlat : "other";
      const id =
        typeof rec["id"] === "string" && rec["id"].trim().length > 0 ? rec["id"].trim() : filename;
      const arch =
        typeof rec["arch"] === "string" && rec["arch"].trim().length > 0
          ? rec["arch"].trim()
          : "x86_64";
      const format =
        typeof rec["format"] === "string" && rec["format"].trim().length > 0
          ? rec["format"].trim()
          : filename.split(".").pop() || "bin";
      const label =
        typeof rec["label"] === "string" && rec["label"].trim().length > 0
          ? rec["label"].trim()
          : filename;
      const labelZh =
        typeof rec["label_zh"] === "string" && rec["label_zh"].trim().length > 0
          ? rec["label_zh"].trim()
          : label;
      const sha256 = typeof rec["sha256"] === "string" ? rec["sha256"].trim().toLowerCase() : "";
      const sizeBytes =
        typeof rec["size_bytes"] === "number" &&
        Number.isFinite(rec["size_bytes"]) &&
        rec["size_bytes"] >= 0
          ? Math.trunc(rec["size_bytes"])
          : 0;
      artifacts.push({
        id,
        platform,
        arch,
        format,
        label,
        label_zh: labelZh,
        filename,
        sha256,
        size_bytes: sizeBytes,
        url: preferredMirror === "cn" ? cnUrl : globalUrl,
        urls: { global: globalUrl, cn: cnUrl },
      });

      if (Array.isArray(rec["deltas"])) {
        for (const d of rec["deltas"]) {
          const norm = normalizeDeltaEntry(d, globalOrigin, cnOrigin, preferredMirror, {
            platform,
            arch,
          });
          if (norm) rawDeltasCollected.push(norm);
        }
      }
    }
  }

  const rawPlatforms =
    typeof obj["platforms"] === "object" &&
    obj["platforms"] !== null &&
    !Array.isArray(obj["platforms"])
      ? (obj["platforms"] as Record<string, unknown>)
      : undefined;
  if (rawPlatforms) {
    for (const [platKey, platVal] of Object.entries(rawPlatforms)) {
      if (typeof platVal === "object" && platVal !== null && !Array.isArray(platVal)) {
        const platDeltas = (platVal as Record<string, unknown>)["deltas"];
        if (Array.isArray(platDeltas)) {
          for (const d of platDeltas) {
            const norm = normalizeDeltaEntry(d, globalOrigin, cnOrigin, preferredMirror, {
              platformKey: platKey,
            });
            if (norm) rawDeltasCollected.push(norm);
          }
        }
      }
    }
  }

  if (Array.isArray(obj["deltas"])) {
    for (const d of obj["deltas"]) {
      const norm = normalizeDeltaEntry(d, globalOrigin, cnOrigin, preferredMirror);
      if (norm) rawDeltasCollected.push(norm);
    }
  }

  const deltaBlocks = buildPlatformsAndDeltas(rawDeltasCollected, rawPlatforms);
  const resolvedArtifacts = artifacts.length > 0 ? artifacts : fallback.artifacts;
  const signature = artifacts.length > 0 ? parseReleaseManifestSignature(obj["signature"]) : undefined;

  const historyLimit = resolveReleaseHistoryLimit(env);
  const normalizedHistory: ReleaseHistoryEntry[] = [];
  if (Array.isArray(obj["history"])) {
    for (const hItem of obj["history"]) {
      if (normalizedHistory.length >= historyLimit) break;
      if (typeof hItem !== "object" || hItem === null || Array.isArray(hItem)) continue;
      const hRec = hItem as Record<string, unknown>;
      const hVersionRaw =
        typeof hRec["version"] === "string" ? hRec["version"].trim() : "";
      const hTagRaw =
        typeof hRec["tag"] === "string" && hRec["tag"].trim().length > 0
          ? hRec["tag"].trim()
          : hVersionRaw
            ? (hVersionRaw.startsWith("v") ? hVersionRaw : `v${hVersionRaw}`)
            : "";
      if (!isValidReleaseTag(hTagRaw)) continue;
      const hVersion = (hVersionRaw || hTagRaw).replace(/^v(?=\d)/i, "");
      const hPublishedAt =
        typeof hRec["published_at"] === "string" ? hRec["published_at"].trim() : "";
      const hNotes =
        typeof hRec["release_notes"] === "string"
          ? stripPgpSignature(hRec["release_notes"])
          : undefined;
      const hRawArts = Array.isArray(hRec["artifacts"]) ? hRec["artifacts"] : [];
      const hArts: ReleaseArtifact[] = [];
      for (const aItem of hRawArts) {
        if (typeof aItem !== "object" || aItem === null || Array.isArray(aItem)) continue;
        const aRec = aItem as Record<string, unknown>;
        const aFn = typeof aRec["filename"] === "string" ? aRec["filename"].trim() : "";
        if (!isValidReleaseFilename(aFn)) continue;
        const urls = buildVersionedArtifactUrls(hTagRaw, aFn, globalOrigin, cnOrigin);
        const rawPlat =
          typeof aRec["platform"] === "string" ? aRec["platform"].trim().toLowerCase() : "other";
        const platform: ReleaseArtifact["platform"] =
          rawPlat === "windows" || rawPlat === "linux" || rawPlat === "macos" ? rawPlat : "other";
        const aId =
          typeof aRec["id"] === "string" && aRec["id"].trim().length > 0 ? aRec["id"].trim() : aFn;
        const aArch =
          typeof aRec["arch"] === "string" && aRec["arch"].trim().length > 0
            ? aRec["arch"].trim()
            : "x86_64";
        const aFormat =
          typeof aRec["format"] === "string" && aRec["format"].trim().length > 0
            ? aRec["format"].trim()
            : aFn.split(".").pop() || "bin";
        const aLabel =
          typeof aRec["label"] === "string" && aRec["label"].trim().length > 0
            ? aRec["label"].trim()
            : aFn;
        const aLabelZh =
          typeof aRec["label_zh"] === "string" && aRec["label_zh"].trim().length > 0
            ? aRec["label_zh"].trim()
            : aLabel;
        const aSha = typeof aRec["sha256"] === "string" ? aRec["sha256"].trim().toLowerCase() : "";
        const aSize =
          typeof aRec["size_bytes"] === "number" &&
          Number.isFinite(aRec["size_bytes"]) &&
          aRec["size_bytes"] >= 0
            ? Math.trunc(aRec["size_bytes"])
            : 0;
        hArts.push({
          id: aId,
          platform,
          arch: aArch,
          format: aFormat,
          label: aLabel,
          label_zh: aLabelZh,
          filename: aFn,
          sha256: aSha,
          size_bytes: aSize,
          url: preferredMirror === "cn" ? urls.cn : urls.global,
          urls,
        });
      }
      if (hArts.length === 0) continue;
      normalizedHistory.push({
        version: hVersion,
        tag: hTagRaw,
        published_at: hPublishedAt,
        ...(hNotes !== undefined ? { release_notes: hNotes } : {}),
        is_latest: hRec["is_latest"] === true || hVersion === version,
        mirrors: buildMirrorsBlock(globalOrigin, cnOrigin, hArts, hTagRaw),
        artifacts: hArts,
      });
    }
  }

  return {
    schema_version: 1,
    version,
    ...(tag !== undefined ? { tag } : {}),
    published_at: publishedAt,
    ...(releaseNotes !== undefined ? { release_notes: releaseNotes } : {}),
    default_mirror: preferredMirror,
    mirrors: buildMirrorsBlock(globalOrigin, cnOrigin, resolvedArtifacts),
    artifacts: resolvedArtifacts,
    ...deltaBlocks,
    ...(normalizedHistory.length > 0 ? { history: normalizedHistory } : {}),
    ...(signature !== undefined ? { signature } : {}),
  };
}

function resolvePreferredMirror(request: Request, env: ReleaseEnvLike): DownloadMirrorId {
  const url = new URL(request.url);
  const queryPref = url.searchParams.get("prefer")?.trim().toLowerCase();
  if (queryPref === "cn" || queryPref === "china") return "cn";
  if (queryPref === "global") return "global";
  const envPref = env.DEFAULT_DOWNLOAD_MIRROR?.trim().toLowerCase();
  if (envPref === "cn" || envPref === "china") return "cn";
  return "global";
}

async function isAuthorizedFreshBypass(
  request: Request,
  env: ReleaseEnvLike,
): Promise<boolean> {
  const mirrorSecret = env.MIRROR_FORWARD_SECRET?.trim();
  const heartbeatSecret = env.HEARTBEAT_SECRET?.trim();
  const providedMirror = request.headers.get("X-DMRun-Mirror-Secret")?.trim();
  const authHeader = request.headers.get("Authorization")?.trim() ?? "";
  const bearerMatch = /^Bearer\s+(.+)$/i.exec(authHeader);
  const providedBearer = bearerMatch?.[1]?.trim();

  if (mirrorSecret) {
    if (providedMirror && (await constantTimeEqualString(providedMirror, mirrorSecret))) {
      return true;
    }
    if (providedBearer && (await constantTimeEqualString(providedBearer, mirrorSecret))) {
      return true;
    }
  }
  if (heartbeatSecret && providedBearer) {
    if (await constantTimeEqualString(providedBearer, heartbeatSecret)) {
      return true;
    }
  }
  return false;
}

export async function handleListReleases(
  request: Request,
  env: ReleaseEnvLike,
  ctx?: WorkerExecutionContextLike,
): Promise<Response> {
  const reqUrl = new URL(request.url);
  const bypassCache =
    reqUrl.searchParams.get("fresh") === "1" && (await isAuthorizedFreshBypass(request, env));
  const preferredMirror = resolvePreferredMirror(request, env);
  let rawManifest: unknown = null;

  if (env.RELEASES_BUCKET) {
    for (const key of ["releases/latest.json", "latest.json"]) {
      try {
        const obj = await env.RELEASES_BUCKET.get(key);
        if (obj) {
          rawManifest = JSON.parse(await obj.text());
          break;
        }
      } catch (error) {
        console.warn(
          JSON.stringify({
            message: "r2_manifest_read_failed",
            key,
            error: error instanceof Error ? error.message : String(error),
          }),
        );
      }
    }
  }

  if (!rawManifest && env.RELEASES_MANIFEST_JSON?.trim()) {
    try {
      rawManifest = JSON.parse(env.RELEASES_MANIFEST_JSON);
    } catch {
      rawManifest = null;
    }
  }

  let manifest: ReleaseManifest;
  if (rawManifest) {
    manifest = normalizeReleaseManifest(rawManifest, env, preferredMirror);
  } else if (env.GITHUB_RELEASES_REPO?.trim() || env.GITHUB_TOKEN?.trim()) {
    const historyLimit = resolveReleaseHistoryLimit(env);
    const [gh, recent] = await Promise.all([
      fetchGitHubRelease(env, ctx, bypassCache),
      fetchGitHubRecentReleases(env, ctx, historyLimit, bypassCache),
    ]);
    manifest = gh.ok
      ? buildManifestFromGitHubRelease(gh.release, env, preferredMirror)
      : defaultCatalogManifest(env, preferredMirror);
    if (recent.ok && recent.releases.length > 0) {
      const latestKey = manifest.tag || manifest.version;
      const historyEntries = recent.releases.map((rel) =>
        buildHistoryEntryFromGitHubRelease(rel, latestKey, env, preferredMirror),
      );
      manifest = {
        ...manifest,
        history: historyEntries,
      };
    }
  } else {
    manifest = defaultCatalogManifest(env, preferredMirror);
  }

  const signingKeyB64 = env.HUB_SIGNING_KEY_PKCS8_B64?.trim();
  if (
    !manifest.signature &&
    signingKeyB64 &&
    manifest.artifacts.length > 0 &&
    manifest.artifacts.every((a) => SHA256_HEX_RE.test(a.sha256))
  ) {
    const iss = env.HUB_ISSUER?.trim() || DEFAULT_GLOBAL_DL_ORIGIN;
    const kid = env.HUB_KEY_ID?.trim() || "dmrun-hub-1";
    try {
      const keyMaterial = await loadSigningKeyMaterial(signingKeyB64, kid);
      manifest = {
        ...manifest,
        signature: await signReleaseManifest(manifest, keyMaterial.privateKey, { iss, kid }),
      };
    } catch (error) {
      console.error(
        JSON.stringify({
          message: "release_manifest_sign_failed",
          version: manifest.version,
          error: error instanceof Error ? error.message : String(error),
        }),
      );
    }
  }

  return new Response(JSON.stringify(manifest), {
    status: 200,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": MANIFEST_CACHE_CONTROL,
      "Access-Control-Allow-Origin": "*",
    },
  });
}

export async function handleListReleaseHistory(
  request: Request,
  env: ReleaseEnvLike,
  ctx?: WorkerExecutionContextLike,
): Promise<Response> {
  const resp = await handleListReleases(request, env, ctx);
  if (!resp.ok) return resp;
  const manifest = (await resp.json()) as ReleaseManifest;
  const limit = resolveReleaseHistoryLimit(env);
  const releases: ReleaseHistoryEntry[] =
    manifest.history && manifest.history.length > 0
      ? manifest.history
      : [
          {
            version: manifest.version,
            tag: manifest.tag || `v${manifest.version}`,
            published_at: manifest.published_at,
            ...(manifest.release_notes ? { release_notes: manifest.release_notes } : {}),
            is_latest: true,
            mirrors: manifest.mirrors,
            artifacts: manifest.artifacts,
          },
        ];
  return new Response(
    JSON.stringify({
      schema_version: 1,
      limit,
      latest_version: manifest.version,
      default_mirror: manifest.default_mirror,
      releases,
    }),
    {
      status: 200,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": MANIFEST_CACHE_CONTROL,
        "Access-Control-Allow-Origin": "*",
      },
    },
  );
}

interface ParsedByteRange {
  start: number;
  end: number;
  r2Range: R2RangeOption;
}

function parseSingleByteRange(
  rangeHeader: string,
  totalSize: number,
): { ok: true; range: ParsedByteRange } | { ok: false } {
  if (totalSize <= 0) return { ok: false };
  const match = /^bytes=(\d*)-(\d*)$/i.exec(rangeHeader.trim());
  if (!match) return { ok: false };
  const startStr = match[1] ?? "";
  const endStr = match[2] ?? "";
  if (startStr === "" && endStr === "") return { ok: false };

  if (startStr === "") {
    const suffix = Number.parseInt(endStr, 10);
    if (!Number.isFinite(suffix) || suffix <= 0) return { ok: false };
    const actualLen = Math.min(suffix, totalSize);
    const start = totalSize - actualLen;
    return {
      ok: true,
      range: { start, end: totalSize - 1, r2Range: { suffix: actualLen } },
    };
  }

  const start = Number.parseInt(startStr, 10);
  if (!Number.isFinite(start) || start < 0 || start >= totalSize) {
    return { ok: false };
  }
  const end =
    endStr === ""
      ? totalSize - 1
      : Math.min(totalSize - 1, Number.parseInt(endStr, 10));
  if (!Number.isFinite(end) || end < start) {
    return { ok: false };
  }
  const length = end - start + 1;
  return {
    ok: true,
    range: { start, end, r2Range: { offset: start, length } },
  };
}

function buildContentDisposition(filename: string, inline: boolean): string {
  return inline
    ? `inline; filename="${filename}"`
    : `attachment; filename="${filename}"`;
}

async function serveFromR2(
  request: Request,
  bucket: R2BucketLike,
  filename: string,
  tag?: string,
): Promise<Response | null> {
  const rangeHeader = request.headers.get("Range");
  const candidateKeys = tag
    ? [`releases/${tag}/${filename}`, `${tag}/${filename}`]
    : [`releases/${filename}`, filename];
  const { contentType, inline } = inferReleaseContentType(filename);

  for (const key of candidateKeys) {
    if (rangeHeader) {
      const head = bucket.head ? await bucket.head(key) : await bucket.get(key);
      if (!head) continue;
      const parsed = parseSingleByteRange(rangeHeader, head.size);
      if (!parsed.ok) {
        return new Response(JSON.stringify({ error: "range_not_satisfiable" }), {
          status: 416,
          headers: {
            "Content-Type": "application/json; charset=utf-8",
            "Content-Range": `bytes */${head.size}`,
            "Accept-Ranges": "bytes",
            "Access-Control-Allow-Origin": "*",
            "Cache-Control": "no-store",
          },
        });
      }
      const obj = await bucket.get(key, { range: parsed.range.r2Range });
      if (!obj) continue;
      const len = parsed.range.end - parsed.range.start + 1;
      const headers = new Headers({
        "Content-Type": obj.httpMetadata?.contentType || contentType,
        "Content-Disposition":
          obj.httpMetadata?.contentDisposition || buildContentDisposition(filename, inline),
        "Cache-Control": obj.httpMetadata?.cacheControl || BINARY_CACHE_CONTROL,
        "Accept-Ranges": "bytes",
        "Content-Range": `bytes ${parsed.range.start}-${parsed.range.end}/${obj.size}`,
        "Content-Length": String(len),
        "Access-Control-Allow-Origin": "*",
        "X-DMRun-Release-Source": "r2",
      });
      if (obj.httpEtag || obj.etag) {
        headers.set("ETag", obj.httpEtag || obj.etag!);
      }
      return new Response(request.method === "HEAD" ? null : obj.body, {
        status: 206,
        headers,
      });
    }

    const obj = await bucket.get(key);
    if (!obj) continue;
    const headers = new Headers({
      "Content-Type": obj.httpMetadata?.contentType || contentType,
      "Content-Disposition":
        obj.httpMetadata?.contentDisposition || buildContentDisposition(filename, inline),
      "Cache-Control": obj.httpMetadata?.cacheControl || BINARY_CACHE_CONTROL,
      "Accept-Ranges": "bytes",
      "Content-Length": String(obj.size),
      "Access-Control-Allow-Origin": "*",
      "X-DMRun-Release-Source": "r2",
    });
    if (obj.httpEtag || obj.etag) {
      headers.set("ETag", obj.httpEtag || obj.etag!);
    }
    return new Response(request.method === "HEAD" ? null : obj.body, {
      status: 200,
      headers,
    });
  }

  return null;
}

function resolveMirrorUpstreamReleaseUrl(
  filename: string,
  env: ReleaseEnvLike,
  tag?: string,
): string | null {
  const customUpstream = env.UPSTREAM_DL_ORIGIN?.trim().replace(/\/+$/, "");
  if (
    customUpstream &&
    (customUpstream.startsWith("https://") || customUpstream.startsWith("http://"))
  ) {
    return tag
      ? `${customUpstream}/releases/${encodeURIComponent(tag)}/${encodeURIComponent(filename)}`
      : `${customUpstream}/releases/${encodeURIComponent(filename)}`;
  }
  return null;
}

function finalizeStreamedResponse(
  request: Request,
  upstreamResp: Response,
  filename: string,
  sourceLabel: string,
  fallbackSize?: number,
): Response {
  const { contentType, inline } = inferReleaseContentType(filename);
  const outHeaders = new Headers({
    "Content-Type": contentType,
    "Content-Disposition": buildContentDisposition(filename, inline),
    "Access-Control-Allow-Origin": "*",
    "X-DMRun-Release-Source": sourceLabel,
  });
  if (upstreamResp.status === 200 || upstreamResp.status === 206 || upstreamResp.status === 304) {
    outHeaders.set("Cache-Control", BINARY_CACHE_CONTROL);
  } else {
    outHeaders.set("Cache-Control", "no-store");
  }
  for (const h of ["Content-Length", "Content-Range", "Accept-Ranges", "ETag", "Last-Modified"]) {
    const v = upstreamResp.headers.get(h);
    if (v) outHeaders.set(h, v);
  }
  if (!outHeaders.has("Content-Length") && upstreamResp.status === 200 && fallbackSize && fallbackSize > 0) {
    outHeaders.set("Content-Length", String(fallbackSize));
  }
  if (!outHeaders.has("Accept-Ranges") && upstreamResp.status === 200) {
    outHeaders.set("Accept-Ranges", "bytes");
  }

  return new Response(request.method === "HEAD" ? null : upstreamResp.body, {
    status: upstreamResp.status,
    headers: outHeaders,
  });
}

/**
 * Stream a release artifact from R2 (when bound), an upstream mirror origin, or
 * GitHub Releases (authenticating private repos via `GITHUB_TOKEN` and streaming
 * directly from the signed CDN `Location` URL without buffering in Worker memory).
 */
export async function handleReleaseDownload(
  request: Request,
  env: ReleaseEnvLike,
  ctx: WorkerExecutionContextLike,
  rawFilename: string,
  rawTag?: string,
): Promise<Response> {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return new Response(JSON.stringify({ error: "method_not_allowed" }), {
      status: 405,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
        "Access-Control-Allow-Origin": "*",
      },
    });
  }

  let filename: string;
  let tag: string | undefined;
  try {
    filename = decodeURIComponent(rawFilename);
    if (rawTag !== undefined) {
      tag = decodeURIComponent(rawTag);
    }
  } catch {
    return new Response(JSON.stringify({ error: "invalid_filename" }), {
      status: 400,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
        "Access-Control-Allow-Origin": "*",
      },
    });
  }
  if (!isValidReleaseFilename(filename) || (tag !== undefined && !isValidReleaseTag(tag))) {
    return new Response(JSON.stringify({ error: "invalid_filename" }), {
      status: 400,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
        "Access-Control-Allow-Origin": "*",
      },
    });
  }

  if (!tag && filename === "latest.json") {
    return handleListReleases(request, env, ctx);
  }

  // 1. Direct R2 streaming if bucket is bound and contains the artifact.
  if (env.RELEASES_BUCKET) {
    const r2Resp = await serveFromR2(request, env.RELEASES_BUCKET, filename, tag);
    if (r2Resp) return r2Resp;
  }

  // Only tagged URLs can be reused directly. A latest URL may still have
  // the previous release's bytes in the edge cache after a manifest refresh.
  const hasRange = Boolean(request.headers.get("Range"));
  const edgeCache = request.method === "GET" && !hasRange ? getDefaultEdgeCache() : null;
  let cacheKey = tag ? new Request(request.url, { method: "GET" }) : null;
  if (edgeCache && cacheKey) {
    const cached = await edgeCache.match(cacheKey);
    if (cached) {
      return cached;
    }
  }

  // 3. Mirror worker proxy from configured UPSTREAM_DL_ORIGIN (e.g. https://dmrun.org).
  const mirrorUpstreamUrl = resolveMirrorUpstreamReleaseUrl(filename, env, tag);
  if (mirrorUpstreamUrl) {
    const upstreamHeaders = new Headers({
      "User-Agent": GITHUB_USER_AGENT,
      Accept: "*/*",
    });
    for (const h of ["Range", "If-None-Match", "If-Modified-Since"]) {
      const v = request.headers.get(h);
      if (v) upstreamHeaders.set(h, v);
    }
    const fetchFn = env.fetchReleaseUpstream ?? fetch;
    const fetchInit: RequestInit & { cf?: { cacheEverything: boolean; cacheTtl: number } } = {
      method: request.method,
      headers: upstreamHeaders,
      redirect: "follow",
      ...(tag ? { cf: { cacheEverything: true, cacheTtl: 3600 } } : { cache: "no-store" }),
    };

    let upstreamResp: Response;
    try {
      upstreamResp = await fetchFn(mirrorUpstreamUrl, fetchInit);
    } catch (error) {
      console.error(
        JSON.stringify({
          message: "release_mirror_upstream_failed",
          filename,
          tag,
          error: error instanceof Error ? error.message : String(error),
        }),
      );
      return new Response(JSON.stringify({ error: "release_upstream_unavailable" }), {
        status: 502,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "no-store",
          "Access-Control-Allow-Origin": "*",
        },
      });
    }

    if (upstreamResp.status === 404) {
      await upstreamResp.body?.cancel().catch(() => {});
      return new Response(JSON.stringify({ error: "release_not_found" }), {
        status: 404,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "public, max-age=60",
          "Access-Control-Allow-Origin": "*",
        },
      });
    }

    const streamed = finalizeStreamedResponse(request, upstreamResp, filename, "mirror-upstream");
    if (!tag) streamed.headers.set("Cache-Control", "no-store");
    if (edgeCache && cacheKey && upstreamResp.status === 200) {
      ctx.waitUntil(edgeCache.put(cacheKey, streamed.clone()));
    }
    return streamed;
  }

  // 4. GitHub Releases API lookup (strict allowlist of actual release asset filenames;
  //    version-scoped `/releases/<tag>/<file>` requests are strictly restricted to the recent N releases).
  let targetRelease: CachedGitHubRelease | undefined;
  if (tag) {
    const historyLimit = resolveReleaseHistoryLimit(env);
    const recent = await fetchGitHubRecentReleases(env, ctx, historyLimit, false);
    if (!recent.ok) {
      if (recent.status === 404) {
        return new Response(JSON.stringify({ error: "release_not_found" }), {
          status: 404,
          headers: {
            "Content-Type": "application/json; charset=utf-8",
            "Cache-Control": "public, max-age=60",
            "Access-Control-Allow-Origin": "*",
          },
        });
      }
      return new Response(JSON.stringify({ error: "release_upstream_unavailable" }), {
        status: recent.status,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "no-store",
          "Access-Control-Allow-Origin": "*",
        },
      });
    }
    const normReq = tag.replace(/^v(?=\d)/i, "");
    targetRelease = recent.releases.find(
      (r) => r.tag_name === tag || r.version === normReq,
    );
    if (!targetRelease) {
      return new Response(JSON.stringify({ error: "release_not_found" }), {
        status: 404,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "public, max-age=60",
          "Access-Control-Allow-Origin": "*",
        },
      });
    }
  } else {
    const gh = await fetchGitHubRelease(env, ctx);
    if (!gh.ok) {
      if (gh.status === 404) {
        return new Response(JSON.stringify({ error: "release_not_found" }), {
          status: 404,
          headers: {
            "Content-Type": "application/json; charset=utf-8",
            "Cache-Control": "public, max-age=60",
            "Access-Control-Allow-Origin": "*",
          },
        });
      }
      return new Response(JSON.stringify({ error: "release_upstream_unavailable" }), {
        status: gh.status,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "no-store",
          "Access-Control-Allow-Origin": "*",
        },
      });
    }
    targetRelease = gh.release;
  }

  const asset = targetRelease.assets.find((a) => a.name === filename);
  if (!asset) {
    return new Response(JSON.stringify({ error: "release_not_found" }), {
      status: 404,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "public, max-age=60",
        "Access-Control-Allow-Origin": "*",
      },
    });
  }

  // Derive the key solely from trusted release metadata, never a client query,
  // signed CDN URL or credential. Both /dl and /releases share this entry.
  if (!tag && edgeCache && (asset.id > 0 || SHA256_HEX_RE.test(asset.sha256))) {
    const repo = env.GITHUB_RELEASES_REPO?.trim() || DEFAULT_GITHUB_REPO;
    cacheKey = new Request(
      `https://dmrun-internal.cache/github-asset/${repo}/${encodeURIComponent(targetRelease.tag_name)}/${asset.id}/${asset.sha256 || "-"}/${asset.name}`,
    );
    const cached = await edgeCache.match(cacheKey);
    if (cached) {
      const response = new Response(cached.body, cached);
      response.headers.set("Cache-Control", "no-store");
      return response;
    }
  }

  // Fast HEAD response directly from verified release metadata (also avoids GET-only S3 presigned URL 403s).
  if (request.method === "HEAD" && !hasRange) {
    const { contentType, inline } = inferReleaseContentType(filename);
    const headers = new Headers({
      "Content-Type": contentType,
      "Content-Disposition": buildContentDisposition(filename, inline),
      "Cache-Control": tag ? BINARY_CACHE_CONTROL : "no-store",
      "Accept-Ranges": "bytes",
      "Content-Length": String(asset.size),
      "Access-Control-Allow-Origin": "*",
      "X-DMRun-Release-Source": env.GITHUB_TOKEN?.trim() ? "github-private" : "github",
    });
    return new Response(null, { status: 200, headers });
  }

  let upstreamResp: Response;
  try {
    upstreamResp = await fetchGitHubAssetResponse(asset, env, request.headers);
  } catch (error) {
    console.error(
      JSON.stringify({
        message: "release_upstream_fetch_failed",
        filename,
        error: error instanceof Error ? error.message : String(error),
      }),
    );
    return new Response(JSON.stringify({ error: "release_upstream_unavailable" }), {
      status: 502,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
        "Access-Control-Allow-Origin": "*",
      },
    });
  }

  if (upstreamResp.status === 404) {
    await upstreamResp.body?.cancel().catch(() => {});
    return new Response(JSON.stringify({ error: "release_not_found" }), {
      status: 404,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "public, max-age=60",
        "Access-Control-Allow-Origin": "*",
      },
    });
  }

  if (!upstreamResp.ok && upstreamResp.status !== 206 && upstreamResp.status !== 304) {
    await upstreamResp.body?.cancel().catch(() => {});
    return new Response(JSON.stringify({ error: "release_upstream_unavailable" }), {
      status: 502,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
        "Access-Control-Allow-Origin": "*",
      },
    });
  }

  const sourceLabel = env.GITHUB_TOKEN?.trim() ? "github-private" : "github";
  const streamed = finalizeStreamedResponse(request, upstreamResp, filename, sourceLabel, asset.size);

  if (edgeCache && cacheKey && upstreamResp.status === 200) {
    ctx.waitUntil(edgeCache.put(cacheKey, streamed.clone()));
  }

  // Only the internal copy has a versioned key. Never let a browser or
  // downstream proxy cache new bytes under the mutable alias.
  if (!tag) streamed.headers.set("Cache-Control", "no-store");
  return streamed;
}
