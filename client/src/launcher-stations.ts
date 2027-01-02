import { type ServerProbeItem } from './native-bridge.js';
import {
  type SitesFilter,
  type LauncherStateSnapshot,
  isLegacyDefaultLocalFavorite,
  normalizeBannerUrls,
  normalizeHttpBase,
  resolveServerWebUrl,
  stationDeclaresOwnAuth,
} from './launcher-core.js';

export const admissionClosed = (probe?: ServerProbeItem): boolean =>
  probe?.online === true && probe.admissionOpen === false;

export function normalizeCodebase(raw?: string | null): string | null {
  const trimmed = typeof raw === 'string' ? raw.trim() : '';
  if (!trimmed || trimmed.toLowerCase() === 'unknown') return null;
  return trimmed;
}

export const admissionPhase = (phase: unknown): ServerProbeItem['admissionPhase'] =>
  phase === 'booting' || phase === 'verifying' || phase === 'shutting_down' ? phase : undefined;

export function admissionLabel(probe?: ServerProbeItem) {
  switch (admissionClosed(probe) && admissionPhase(probe?.admissionPhase)) {
    case 'booting': return 'admissionBooting';
    case 'verifying': return 'admissionVerifying';
    case 'shutting_down': return 'admissionShuttingDown';
    default: return 'admissionClosed';
  }
}

export interface UnifiedStation {
  id: string;
  name: string;
  liveName?: string | null;
  address: string;
  webUrl: string | null;
  httpBase: string;
  description: string;
  bannerUrl?: string | null;
  bannerUrls: string[];
  codebase?: string | null;
  language?: string | null;
  tags: string[];
  players: number | null;
  maxPlayers: number | null;
  online: boolean | null;
  // Re-check the endpoint that supplied the gate, including a distinct Web mount.
  closedEndpoint?: string;
  closedLabel?: ReturnType<typeof admissionLabel>;
  rttMs: number | null;
  authMode?: string | null;
  pubkeyAuth?: boolean;
  ssoLabel?: string | null;
  hasOwnAuth: boolean;
  isFavorite: boolean;
  featured: boolean;
  inDirectory: boolean;
  isByondHub: boolean;
  isAdult: boolean;
  source?: string | null;
  worldId?: string | null;
  hubPath?: string | null;
  signedIn: boolean;
  probe?: ServerProbeItem;
}

const ADULT_SERVER_RE =
  /(?:^|[\s\[\(\)\{\/|,;:\-·•—–_"'`])(?:18\s*\+|\+\s*18|r-?18|nsfw|(?:m\/)?erp|merp|smut|lewd|yiff|vore|fetish|kink|bdsm|gooning|porn|rape|adults?\s*only|18\s*only|18\s*and\s*over|18\s*plus)(?:$|[\s\[\]\(\)\{\/|,;:\-·•—–!?.~"'`])|(?:18\s*禁|成人向|成年人专属|仅限成年人|限制级)/i;

export function isAdultServerMeta(meta: {
  adult?: boolean;
  nsfw?: boolean;
  name?: string | null;
  liveName?: string | null;
  description?: string | null;
  tagline?: string | null;
  statusText?: string | null;
  tags?: readonly string[];
}): boolean {
  if (meta.adult === true || meta.nsfw === true) return true;
  const combined = [
    meta.name,
    meta.liveName,
    meta.description,
    meta.tagline,
    meta.statusText,
    ...(meta.tags ?? []),
  ]
    .filter((v): v is string => typeof v === 'string' && v.length > 0)
    .join(' ');
  return combined.length > 0 && ADULT_SERVER_RE.test(combined);
}

// Index once per host snapshot. Do not scan and normalize every probe
// for every directory row during search or carousel navigation.
export function buildStations(state: LauncherStateSnapshot): UnifiedStation[] {
  const probes = new Map(Object.entries(state.probes ?? {}).map(([key, value]) => [normalizeHttpBase(key), value]));
  const sessions = new Set(Object.entries(state.sessions ?? {}).filter(([, value]) => value).map(([key]) => normalizeHttpBase(key)));
  const map = new Map<string, UnifiedStation>();

  for (const fav of state.favorites ?? []) {
    if (isLegacyDefaultLocalFavorite(fav)) continue;
    const base = normalizeHttpBase(fav.address) || fav.address;
    const probe = probes.get(base);
    const probePubkey = probe?.authConfig?.pubkeyAuth ?? probe?.authConfig?.pubkey_auth;
    const probeBanners = normalizeBannerUrls(probe?.bannerUrl, probe?.bannerUrls);
    map.set(base, {
      id: base,
      name: fav.name || probe?.name || fav.address,
      liveName: probe?.name ?? null,
      address: fav.address,
      // Launcher favorites normally store just the address.
      // Defer the address fallback until both sources have supplied explicit URLs.
      webUrl: resolveServerWebUrl('', fav.webUrl),
      httpBase: base,
      description: fav.description || probe?.tagline || '',
      bannerUrl: probeBanners[0] ?? null,
      bannerUrls: probeBanners,
      codebase: normalizeCodebase(probe?.codebase),
      language: probe?.language ?? null,
      tags: probe?.tags ?? [],
      players: probe?.players ?? null,
      maxPlayers: null,
      online: probe ? probe.online : null,
      rttMs: probe?.rttMs ?? null,
      authMode: probe?.authConfig?.mode ?? null,
      pubkeyAuth: probePubkey === true,
      ssoLabel: probe?.authConfig?.sso?.enabled ? probe.authConfig.sso.label : null,
      hasOwnAuth: stationDeclaresOwnAuth(probe?.authConfig, {
        ssoLabel: probe?.authConfig?.sso?.enabled ? probe.authConfig.sso.label : null,
        pubkeyAuth: probePubkey === true,
      }),
      isFavorite: true,
      featured: !!fav.featured,
      inDirectory: false,
      isByondHub: /^byond:\/\//i.test(fav.address.trim()),
      isAdult: isAdultServerMeta({
        name: fav.name || probe?.name || fav.address,
        liveName: probe?.name ?? null,
        description: fav.description || probe?.tagline || '',
        tags: probe?.tags ?? [],
      }),
      source: /^byond:\/\//i.test(fav.address.trim()) ? 'byond_hub' : null,
      worldId: null,
      hubPath: null,
      signedIn: sessions.has(base),
      probe,
    });
  }

  for (const dir of state.directory?.servers ?? []) {
    const base = normalizeHttpBase(dir.address) || dir.address;
    const probe = probes.get(base);
    const probePubkey = probe?.authConfig?.pubkeyAuth ?? probe?.authConfig?.pubkey_auth;
    const existing = map.get(base);
    const dirBanners = normalizeBannerUrls(dir.bannerUrl, dir.bannerUrls);
    const dirIsByondHub = dir.source === 'byond_hub'
      || (dir.authMode === 'byond' && /^byond:\/\//i.test(dir.address.trim()));
    const dirDesc = dir.tagline || dir.description || dir.statusText || '';
    const dirIsAdult = isAdultServerMeta({
      adult: dir.adult,
      nsfw: dir.nsfw,
      name: dir.name,
      liveName: probe?.name ?? null,
      description: dir.description,
      tagline: dir.tagline,
      statusText: dir.statusText,
      tags: [...(dir.tags ?? []), ...(probe?.tags ?? [])],
    });
    if (existing) {
      existing.inDirectory = true;
      existing.isByondHub = existing.isByondHub || dirIsByondHub;
      existing.isAdult = existing.isAdult || dirIsAdult;
      existing.source = existing.source || dir.source || (dirIsByondHub ? 'byond_hub' : null);
      existing.worldId = existing.worldId || dir.worldId || null;
      existing.hubPath = existing.hubPath || dir.hubPath || null;
      existing.liveName = existing.liveName || probe?.name || null;
      existing.webUrl ??= resolveServerWebUrl(existing.address, dir.webUrl);
      existing.description = existing.description || dirDesc;
      if (existing.bannerUrls.length === 0 && dirBanners.length > 0) {
        existing.bannerUrls = dirBanners;
        existing.bannerUrl = dirBanners[0];
      } else if (
        existing.bannerUrls.length === 1 &&
        dirBanners.length > 1 &&
        dirBanners.includes(existing.bannerUrls[0])
      ) {
        existing.bannerUrls = normalizeBannerUrls(existing.bannerUrls[0], dirBanners);
        existing.bannerUrl = existing.bannerUrls[0] ?? null;
      }
      existing.codebase = normalizeCodebase(existing.codebase) || normalizeCodebase(dir.codebase);
      existing.language = existing.language || dir.language || null;
      if (existing.tags.length === 0 && dir.tags) existing.tags = dir.tags;
      if (existing.players === null) existing.players = dir.players;
      existing.maxPlayers = dir.maxPlayers ?? existing.maxPlayers;
      if (existing.online === null) existing.online = dir.online;
      existing.authMode = existing.authMode || dir.authMode || null;
      existing.pubkeyAuth = typeof probePubkey === 'boolean' ? probePubkey : (existing.pubkeyAuth || dir.pubkeyAuth === true);
      existing.ssoLabel = existing.ssoLabel || dir.ssoLabel || null;
      existing.hasOwnAuth = dirIsByondHub
        ? false
        : stationDeclaresOwnAuth(probe?.authConfig, {
            ssoLabel: existing.ssoLabel,
            pubkeyAuth: existing.pubkeyAuth,
          });
      existing.signedIn = existing.signedIn || sessions.has(base);
    } else {
      const ssoLabel = probe?.authConfig?.sso?.enabled ? probe.authConfig.sso.label : (dir.ssoLabel ?? null);
      const pubkeyAuth = typeof probePubkey === 'boolean' ? probePubkey : dir.pubkeyAuth === true;
      const probeBanners = normalizeBannerUrls(probe?.bannerUrl, probe?.bannerUrls);
      const mergedBanners = probeBanners.length > 1
        ? probeBanners
        : (probeBanners.length === 1 && dirBanners.length > 1 && dirBanners.includes(probeBanners[0]))
          ? normalizeBannerUrls(probeBanners[0], dirBanners)
          : (probeBanners.length > 0 ? probeBanners : dirBanners);
      map.set(base, {
        id: dir.id || base,
        name: dir.name || dir.address,
        liveName: probe?.name ?? null,
        address: dir.address,
        webUrl: dirIsByondHub ? null : resolveServerWebUrl(dir.address, dir.webUrl),
        httpBase: base,
        description: dirDesc,
        bannerUrl: mergedBanners[0] ?? null,
        bannerUrls: mergedBanners,
        codebase: normalizeCodebase(probe?.codebase) || normalizeCodebase(dir.codebase),
        language: dir.language ?? null,
        tags: dir.tags ?? [],
        players: probe?.players ?? dir.players,
        maxPlayers: dir.maxPlayers ?? null,
        online: probe ? probe.online : dir.online,
        rttMs: probe?.rttMs ?? null,
        authMode: probe?.authConfig?.mode ?? dir.authMode ?? null,
        pubkeyAuth,
        ssoLabel,
        hasOwnAuth: dirIsByondHub ? false : stationDeclaresOwnAuth(probe?.authConfig, { ssoLabel, pubkeyAuth }),
        isFavorite: false,
        featured: false,
        inDirectory: true,
        isByondHub: dirIsByondHub,
        isAdult: dirIsAdult,
        source: dir.source ?? (dirIsByondHub ? 'byond_hub' : null),
        worldId: dir.worldId ?? null,
        hubPath: dir.hubPath ?? null,
        signedIn: sessions.has(base),
        probe,
      });
    }
  }

  for (const item of map.values()) {
    item.webUrl ??= resolveServerWebUrl(item.address);
    const web = item.webUrl && normalizeHttpBase(item.webUrl);
    if (admissionClosed(item.probe)) item.closedEndpoint = item.address;
    else if (web && web !== item.httpBase && admissionClosed(probes.get(web))) item.closedEndpoint = web;
    if (item.closedEndpoint) {
      item.online = null;
      // Use only the probe that paused entry. The Web mount may be a different world.
      item.closedLabel = admissionLabel(item.closedEndpoint === item.address ? item.probe : probes.get(item.closedEndpoint));
    }
  }

  // The previous listing remains actionable. Its badges and counts must not
  // imply a live observation after the directory has failed.
  if (state.directory.error) {
    for (const item of map.values()) {
      if (!item.inDirectory || item.isByondHub) continue;
      item.online = null;
      item.players = null;
      item.rttMs = null;
    }
  }

  return [...map.values()].sort((a, b) => {
    if (a.featured !== b.featured) return a.featured ? -1 : 1;
    if (a.isFavorite !== b.isFavorite) return a.isFavorite ? -1 : 1;
    const aOn = a.online === true ? 1 : 0;
    const bOn = b.online === true ? 1 : 0;
    if (aOn !== bOn) return bOn - aOn;
    return (b.players ?? -1) - (a.players ?? -1);
  });
}

export interface StationFilterOptions {
  showAdult?: boolean;
}

export function filterStations(
  stations: readonly UnifiedStation[],
  filter: SitesFilter,
  search: string,
  options: StationFilterOptions = {},
): UnifiedStation[] {
  const q = search.trim().toLowerCase();
  const showAdult = options.showAdult === true;
  return stations.filter((st) => {
    if (filter === 'all' && st.isByondHub) return false;
    if (filter === 'saved' && !st.isFavorite) return false;
    if (filter === 'directory' && (!st.inDirectory || st.isByondHub)) return false;
    if (filter === 'byond' && !st.isByondHub) return false;
    if (!showAdult && st.isAdult && filter !== 'saved') return false;
    if (!q) return true;
    return [st.name, st.address, st.description, st.codebase, st.language, st.worldId, ...st.tags].join(' ').toLowerCase().includes(q);
  });
}
