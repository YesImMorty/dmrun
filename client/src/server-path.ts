// The reverse proxy may mount the whole client under a directory such as /ss13/.
export function serverPath(path: string): string {
  const page = typeof location === 'undefined' ? '/' : location.pathname || '/';
  return page.slice(0, page.lastIndexOf('/') + 1).replace(/\/{2,}/g, '/') + path.slice(1);
}

/** DM preserves literal spellings such as icons/./tiles.dmi in game state. */
export function resourceKey(path: string): string {
  return path.split('/').filter(part => part && part !== '.').join('/');
}
