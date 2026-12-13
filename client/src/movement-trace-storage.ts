const PREFIX = 'dmrun-f3-trace-';
const MAX_STALE_MS = 7 * 24 * 60 * 60 * 1000;

/** One temporary database per open F3, with no identifiers shared across tabs. */
export class TemporaryTraceStorage<T> {
  private readonly name = `${PREFIX}${Date.now()}-${crypto.getRandomValues(new Uint32Array(2)).join('-')}`;
  private readonly database: Promise<IDBDatabase>;

  constructor() {
    if (typeof indexedDB === 'undefined') throw new Error('IndexedDB is unavailable');
    this.database = new Promise((resolve, reject) => {
      const request = indexedDB.open(this.name, 1);
      request.onupgradeneeded = () => request.result.createObjectStore('chunks');
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    // Give crash-orphaned temporary databases a bounded lifetime. An active
    // database keeps its connection until its own session closes.
    void Promise.resolve().then(() => indexedDB.databases?.()).then(databases => {
      const cutoff = Date.now() - MAX_STALE_MS;
      for (const { name } of databases ?? []) {
        const match = name?.match(/^dmrun-f3-trace-(\d+)-\d+-\d+$/);
        if (match && Number(match[1]) < cutoff) indexedDB.deleteDatabase(name!);
      }
    }).catch(() => {});
  }

  async write(index: number, chunk: T) {
    const db = await this.database;
    await new Promise<void>((resolve, reject) => {
      const transaction = db.transaction('chunks', 'readwrite');
      transaction.oncomplete = () => resolve();
      transaction.onabort = () => reject(transaction.error);
      transaction.objectStore('chunks').put(chunk, index);
    });
  }

  async read(index: number): Promise<T> {
    const db = await this.database;
    return new Promise((resolve, reject) => {
      const request = db.transaction('chunks', 'readonly').objectStore('chunks').get(index);
      request.onsuccess = () => {
        if (request.result === undefined) reject(new Error('Missing diagnostic chunk'));
        else resolve(request.result as T);
      };
      request.onerror = () => reject(request.error);
    });
  }

  close() {
    void this.database.then(db => db.close()).catch(() => {});
    indexedDB.deleteDatabase(this.name);
  }
}
