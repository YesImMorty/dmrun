import { type LauncherHostAdapter, displayHostWithPort, isLocalHostAddress, safeImageUrl, defaultHeroStationArtUrl } from './launcher-core.js';
import { type UnifiedStation } from './launcher-stations.js';
import { type CopyKey } from './launcher-copy.js';
import { ICONS } from './launcher-icons.js';

export interface CardContext {
  doc: Document;
  adapter: LauncherHostAdapter;
  t: (key: CopyKey) => string;
  formatPlayersCount: (count: number) => string;
  makePill: (text: string, variant?: string) => HTMLElement;
  setIcon: (element: HTMLElement, svg: string) => void;
  openAuthModal: (address: string) => void;
  launch: (opts: Parameters<LauncherHostAdapter['launchGame']>[0], refresh?: string) => void;
  select: (station: UnifiedStation, pin: boolean) => void;
  isLaunching?: (station: UnifiedStation) => boolean;
}

const rendered = new WeakMap<HTMLElement, string>();

// Keep buttons and art attached on unrelated probes. Move cards only if the
// sort order changed. The trailing add button is outside the keyed collection.
export function syncStationCards(
  parent: HTMLElement, stations: readonly UnifiedStation[], selected: string, view: CardContext, ribbon = false,
): void {
  const existing = new Map(Array.from(parent.children, el => el as HTMLElement)
    .filter(el => el.dataset.stationKey).map(el => [el.dataset.stationKey!, el]));
  const active = view.doc.activeElement;
  let restore: HTMLElement | undefined;
  let cursor = parent.firstElementChild;
  for (const st of stations) {
    const key = st.httpBase || st.address;
    const old = existing.get(key);
    existing.delete(key);
    const signature = JSON.stringify(ribbon
      ? [st.name, st.address, st.webUrl, st.bannerUrl, st.online, st.closedEndpoint, st.closedLabel, st.players]
      : [st.name, st.address, st.webUrl, st.description, st.isFavorite, st.online, st.closedEndpoint, st.closedLabel, st.players, st.maxPlayers,
         st.rttMs, st.codebase, st.language, st.signedIn, st.ssoLabel, st.pubkeyAuth, st.hasOwnAuth, st.tags]);
    let card = old;
    if (!card || rendered.get(card) !== signature) {
      card = ribbon ? buildRibbonCard(view, st) : buildStationCard(view, st);
      card.dataset.stationKey = key;
      rendered.set(card, signature);
      if (old === cursor) cursor = old.nextElementSibling;
      old?.remove();
    }
    if (old && active && old.contains(active)) {
      const index = Array.from(old.querySelectorAll('button')).findIndex(button => button === active);
      restore = index < 0 ? card : card.querySelectorAll('button')[index];
    }
    const current = key === selected;
    card.classList.toggle('selected', current);
    if (current) card.setAttribute('aria-current', 'true');
    else card.removeAttribute('aria-current');
    if (!ribbon && view.adapter.mode === 'native') {
      const playBtn = card.querySelector<HTMLButtonElement>('[data-station-action="play-native"]');
      if (playBtn && !st.closedEndpoint) {
        const launching = view.isLaunching?.(st) ?? false;
        playBtn.textContent = view.t(launching ? 'launching' : 'play');
        playBtn.classList.toggle('is-launching', launching);
        playBtn.dataset.launching = launching ? 'true' : 'false';
        if (launching) playBtn.setAttribute('aria-busy', 'true');
        else playBtn.removeAttribute('aria-busy');
      }
    }
    if (card !== cursor) parent.insertBefore(card, cursor);
    cursor = card.nextElementSibling;
  }
  for (const removed of existing.values()) removed.remove();
  if (restore && restore !== view.doc.activeElement) restore.focus({ preventScroll: true });
}

function buildRibbonCard(view: CardContext, st: UnifiedStation): HTMLElement {
  const defaultArt = defaultHeroStationArtUrl(view.adapter.mode);
  const card = view.doc.createElement('div');
  card.className = 'dm-ribbon-card';
  card.setAttribute('role', 'button');
  card.tabIndex = 0;
  card.dataset.ribbonStation = st.httpBase || st.address;
  card.title = st.name;

  const thumb = view.doc.createElement('div');
  thumb.className = 'dm-ribbon-thumb';
  const customBanner = safeImageUrl(st.bannerUrl);
  const isLocal = isLocalHostAddress(st.address);
  // Different details of the bundled station identify unbranded entries, even
  // after reordering. Never crop or recolor a server's own banner.
  const showStationArt = (img: HTMLImageElement) => {
    const key = st.httpBase || st.address;
    let hash = 0;
    for (let i = 0; i < key.length; i++) hash = (Math.imul(hash, 31) + key.charCodeAt(i)) >>> 0;
    img.dataset.stationView = String(hash % 5);
    img.dataset.thumbKind = 'station-art';
    img.src = defaultArt;
  };
  if (customBanner) {
    const img = view.doc.createElement('img');
    img.className = 'dm-ribbon-thumb-img';
    img.src = customBanner;
    img.alt = '';
    img.loading = 'lazy';
    img.dataset.thumbKind = 'banner';
    img.addEventListener('error', () => {
      if (isLocal) {
        const svgWrap = view.doc.createElement('div');
        svgWrap.className = 'dm-ribbon-thumb-svg';
        svgWrap.dataset.thumbKind = 'orbital-local';
        view.setIcon(svgWrap, ICONS.orbitalGlobeThumb);
        img.replaceWith(svgWrap);
      } else if (img.dataset.fallbackApplied !== 'true') {
        img.dataset.fallbackApplied = 'true';
        showStationArt(img);
      }
    });
    thumb.append(img);
  } else if (isLocal) {
    const svgWrap = view.doc.createElement('div');
    svgWrap.className = 'dm-ribbon-thumb-svg';
    svgWrap.dataset.thumbKind = 'orbital-local';
    view.setIcon(svgWrap, ICONS.orbitalGlobeThumb);
    thumb.append(svgWrap);
  } else {
    const img = view.doc.createElement('img');
    img.className = 'dm-ribbon-thumb-img';
    img.alt = '';
    img.loading = 'lazy';
    showStationArt(img);
    thumb.append(img);
  }

  const info = view.doc.createElement('div');
  info.className = 'dm-ribbon-info';
  const infoTop = view.doc.createElement('div');
  infoTop.className = 'dm-ribbon-info-top';
  const nm = view.doc.createElement('span');
  nm.className = 'dm-ribbon-name';
  nm.textContent = st.name;
  const dot = view.doc.createElement('span');
  dot.className = `dm-status-dot dm-ribbon-dot ${st.online === true ? 'online' : st.online === false ? 'offline' : ''}`;
  dot.setAttribute('aria-hidden', 'true');
  infoTop.append(nm, dot);

  const hostEl = view.doc.createElement('div');
  hostEl.className = 'dm-ribbon-host';
  hostEl.textContent = (st.closedLabel ? view.t(st.closedLabel) + ' · ' : '') + displayHostWithPort(st.address);
  if (st.closedLabel) card.title = [st.name, view.t(st.closedLabel), st.address].join(' · ');
  info.append(infoTop, hostEl);
  if (st.players !== null) {
    const count = view.doc.createElement('span');
    count.className = 'dm-ribbon-count';
    view.setIcon(count, ICONS.account);
    count.append(String(st.players));
    count.title = view.formatPlayersCount(st.players);
    count.setAttribute('aria-label', count.title);
    thumb.append(count);
  }
  const status = view.t(st.closedLabel ?? (st.online === true ? 'online' : st.online === false ? 'offline' : 'unknownStatus'));
  card.setAttribute('aria-label', [st.name, status, st.players !== null ? view.formatPlayersCount(st.players) : ''].filter(Boolean).join(' · '));

  card.append(thumb, info);

  const selectStation = () => {
    view.select(st, true);
  };
  card.addEventListener('click', selectStation);
  card.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      selectStation();
    }
  });
  card.addEventListener('dblclick', () => {
    view.select(st, false);
    view.launch({ address: st.address, webUrl: st.webUrl, title: st.name }, st.closedEndpoint);
  });
  return card;
}

export function buildStationCard(view: CardContext, st: UnifiedStation): HTMLElement {
  const card = view.doc.createElement('article');
  card.className = 'dm-station-card';

  const head = view.doc.createElement('div');
  head.className = 'dm-station-head';
  const titleWrap = view.doc.createElement('div');
  titleWrap.className = 'dm-station-title-wrap';
  const nameRow = view.doc.createElement('div');
  nameRow.className = 'dm-station-name';
  const dot = view.doc.createElement('span');
  dot.className = `dm-status-dot ${st.online === true ? 'online' : st.online === false ? 'offline' : ''}`;
  const nameTxt = view.doc.createElement('span');
  nameTxt.textContent = st.name;
  nameRow.append(dot, nameTxt);
  dot.setAttribute('role', 'img');
  dot.setAttribute('aria-label', view.t(st.closedLabel ?? (st.online === true ? 'online' : st.online === false ? 'offline' : 'unknownStatus')));
  const addrTxt = view.doc.createElement('div');
  addrTxt.className = 'dm-station-addr';
  addrTxt.textContent = st.address;
  titleWrap.append(nameRow, addrTxt);

  const favBtn = view.doc.createElement('button');
  favBtn.type = 'button';
  favBtn.className = 'icon-btn';
  const favTip = view.t(st.isFavorite ? 'favoriteRemove' : 'favoriteAdd');
  favBtn.title = favTip;
  favBtn.setAttribute('aria-pressed', String(st.isFavorite));
  favBtn.setAttribute('aria-label', favTip);
  view.setIcon(favBtn, st.isFavorite ? ICONS.starFill : ICONS.star);
  favBtn.addEventListener('click', () => {
    if (st.isFavorite) view.adapter.removeFavorite(st.address);
    else view.adapter.saveFavorite({ name: st.name, address: st.address, description: st.description });
  });
  head.append(titleWrap, favBtn);

  const desc = view.doc.createElement('p');
  desc.className = 'dm-station-desc';
  desc.textContent = st.description || '—';

  const tags = view.doc.createElement('div');
  tags.className = 'dm-station-tags';
  if (st.codebase) tags.append(view.makePill(st.codebase));
  if (st.language) tags.append(view.makePill(st.language));
  if (st.signedIn) tags.append(view.makePill(view.t('signedIn'), 'ok'));
  else if (st.ssoLabel) tags.append(view.makePill(`SSO · ${st.ssoLabel}`, 'accent'));
  else if (st.pubkeyAuth) tags.append(view.makePill('Ed25519', 'accent'));
  for (const tag of st.tags.slice(0, 3)) {
    tags.append(view.makePill(tag));
  }

  const foot = view.doc.createElement('div');
  foot.className = 'dm-station-foot';
  const stats = view.doc.createElement('div');
  stats.className = 'dm-station-stats';
  const statBits: string[] = st.closedLabel ? [view.t(st.closedLabel)] : [];
  if (st.players !== null) statBits.push(st.maxPlayers ? `${st.players} / ${st.maxPlayers}` : view.formatPlayersCount(st.players));
  if (st.rttMs !== null) statBits.push(`${Math.round(st.rttMs)} ms`);
  stats.textContent = statBits.join(' · ') || view.t(st.online === true ? 'online' : st.online === false ? 'offline' : 'unknownStatus');

  const btns = view.doc.createElement('div');
  btns.className = 'dm-station-btns';
  if (view.adapter.mode === 'native') {
    if (st.hasOwnAuth) {
      const authB = view.doc.createElement('button');
      authB.type = 'button';
      authB.className = 'dm-btn dm-btn-sm';
      authB.textContent = view.t('auth');
      authB.addEventListener('click', () => view.openAuthModal(st.httpBase));
      btns.append(authB);
    }
    const playB = view.doc.createElement('button');
    playB.type = 'button';
    playB.dataset.stationAction = 'play-native';
    playB.dataset.stationAddress = st.httpBase || st.address;
    playB.dataset.closedEndpoint = st.closedEndpoint ? 'true' : 'false';
    playB.className = 'dm-btn dm-btn-primary dm-btn-sm';
    const launching = !st.closedEndpoint && (view.isLaunching?.(st) ?? false);
    playB.textContent = view.t(st.closedEndpoint ? 'refresh' : launching ? 'launching' : 'play');
    playB.classList.toggle('is-launching', launching);
    playB.dataset.launching = launching ? 'true' : 'false';
    if (launching) playB.setAttribute('aria-busy', 'true');
    playB.addEventListener('click', () => {
      view.select(st, false);
      view.launch({ address: st.address, title: st.name }, st.closedEndpoint);
    });
    btns.append(playB);
  } else {
    const webB = view.doc.createElement('button');
    webB.type = 'button';
    webB.dataset.stationAction = 'play-web';
    webB.className = 'dm-btn dm-btn-primary dm-btn-sm';
    webB.textContent = view.t(st.closedEndpoint ? 'refresh' : 'playBrowser');
    if (!st.webUrl && !st.closedEndpoint) {
      webB.disabled = true;
      webB.title = view.t('playBrowserDisabled');
    }
    webB.addEventListener('click', () => {
      if (!st.webUrl && !st.closedEndpoint) return;
      view.select(st, false);
      view.launch({ address: st.address, webUrl: st.webUrl, title: st.name }, st.closedEndpoint);
    });

    const nativeB = view.doc.createElement('button');
    nativeB.type = 'button';
    nativeB.dataset.stationAction = 'launch-native';
    nativeB.className = 'dm-btn dm-btn-sm';
    nativeB.textContent = view.t('launchNative');
    nativeB.disabled = !!st.closedEndpoint;
    nativeB.title = view.t(st.closedLabel ?? 'launchNativeTip');
    nativeB.addEventListener('click', () => {
      view.select(st, false);
      view.launch({ address: st.address, title: st.name, viaProtocol: true }, st.closedEndpoint);
    });
    btns.append(webB, nativeB);
  }
  foot.append(stats, btns);

  card.append(head, desc, tags, foot);
  return card;
}
