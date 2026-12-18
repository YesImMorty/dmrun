import { type ServerProbeItem } from './native-bridge.js';
import {
  type SitesFilter,
  type LauncherStateSnapshot,
  isLegacyDefaultLocalFavorite,
  normalizeHttpBase,
  resolveServerWebUrl,
  stationDeclaresOwnAuth,
} from './launcher-core.js';

export const admissionClosed = (probe?: ServerProbeItem): boolean =>
  probe?.online === true && probe.admissionOpen === false;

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
  signedIn: boolean;
  probe?: ServerProbeItem;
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
      bannerUrl: probe?.bannerUrl ?? null,
      codebase: probe?.codebase ?? null,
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
      signedIn: sessions.has(base),
      probe,
    });
  }

  for (const dir of state.directory?.servers ?? []) {
    const base = normalizeHttpBase(dir.address) || dir.address;
    const probe = probes.get(base);
    const probePubkey = probe?.authConfig?.pubkeyAuth ?? probe?.authConfig?.pubkey_auth;
    const existing = map.get(base);
    if (existing) {
      existing.inDirectory = true;
      existing.liveName = existing.liveName || probe?.name || null;
      existing.webUrl ??= resolveServerWebUrl(existing.address, dir.webUrl);
      existing.description = existing.description || dir.tagline || '';
      existing.bannerUrl = existing.bannerUrl || dir.bannerUrl || null;
      existing.codebase = existing.codebase || dir.codebase || null;
      existing.language = existing.language || dir.language || null;
      if (existing.tags.length === 0 && dir.tags) existing.tags = dir.tags;
      if (existing.players === null) existing.players = dir.players;
      existing.maxPlayers = dir.maxPlayers ?? existing.maxPlayers;
      if (existing.online === null) existing.online = dir.online;
      existing.authMode = existing.authMode || dir.authMode || null;
      existing.pubkeyAuth = typeof probePubkey === 'boolean' ? probePubkey : (existing.pubkeyAuth || dir.pubkeyAuth === true);
      existing.ssoLabel = existing.ssoLabel || dir.ssoLabel || null;
      existing.hasOwnAuth = stationDeclaresOwnAuth(probe?.authConfig, {
        ssoLabel: existing.ssoLabel,
        pubkeyAuth: existing.pubkeyAuth,
      });
      existing.signedIn = existing.signedIn || sessions.has(base);
    } else {
      const ssoLabel = probe?.authConfig?.sso?.enabled ? probe.authConfig.sso.label : (dir.ssoLabel ?? null);
      const pubkeyAuth = typeof probePubkey === 'boolean' ? probePubkey : dir.pubkeyAuth === true;
      map.set(base, {
        id: dir.id || base,
        name: dir.name || dir.address,
        liveName: probe?.name ?? null,
        address: dir.address,
        webUrl: resolveServerWebUrl(dir.address, dir.webUrl),
        httpBase: base,
        description: dir.tagline || '',
        bannerUrl: dir.bannerUrl ?? null,
        codebase: dir.codebase ?? null,
        language: dir.language ?? null,
        tags: dir.tags ?? [],
        players: probe?.players ?? dir.players,
        maxPlayers: dir.maxPlayers ?? null,
        online: probe ? probe.online : dir.online,
        rttMs: probe?.rttMs ?? null,
        authMode: probe?.authConfig?.mode ?? dir.authMode ?? null,
        pubkeyAuth,
        ssoLabel,
        hasOwnAuth: stationDeclaresOwnAuth(probe?.authConfig, { ssoLabel, pubkeyAuth }),
        isFavorite: false,
        featured: false,
        inDirectory: true,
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
      if (!item.inDirectory) continue;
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

export function filterStations(stations: readonly UnifiedStation[], filter: SitesFilter, search: string): UnifiedStation[] {
  const q = search.trim().toLowerCase();
  return stations.filter((st) => {
    if (filter === 'saved' && !st.isFavorite) return false;
    if (filter === 'directory' && !st.inDirectory) return false;
    if (!q) return true;
    return [st.name, st.address, st.description, st.codebase, st.language, ...st.tags].join(' ').toLowerCase().includes(q);
  });
}
