// IndexedDB persistence bridge backing RustCraft's synchronous in-memory `WebVfs`.
// Hydrates saved worlds, thumbnails, progress, settings, and controls at startup and flushes dirty writes asynchronously.

const DB_NAME = 'rustcraft_web_fs';
const DB_VERSION = 1;
const STORE_NAME = 'files';

export class WebStorageBridge {
  constructor(options = {}) {
    this.db = null;
    this.onError = typeof options.onError === 'function' ? options.onError : null;
    this.pendingFlush = Promise.resolve();
  }

  async init() {
    if (typeof indexedDB === 'undefined') {
      return [];
    }

    try {
      this.db = await new Promise((resolve, reject) => {
        const req = indexedDB.open(DB_NAME, DB_VERSION);
        req.onupgradeneeded = () => {
          const db = req.result;
          if (!db.objectStoreNames.contains(STORE_NAME)) {
            db.createObjectStore(STORE_NAME, { keyPath: 'path' });
          }
        };
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error || new Error('Failed to open IndexedDB'));
        req.onblocked = () => reject(new Error('IndexedDB blocked'));
      });

      this.db.onversionchange = () => {
        if (this.db) {
          this.db.close();
          this.db = null;
        }
      };

      const records = await new Promise((resolve, reject) => {
        const tx = this.db.transaction(STORE_NAME, 'readonly');
        const store = tx.objectStore(STORE_NAME);
        const req = store.getAll();
        req.onsuccess = () => resolve(Array.isArray(req.result) ? req.result : []);
        req.onerror = () => reject(req.error || new Error('Failed to read IndexedDB store'));
      });

      return records
        .filter((rec) => rec && typeof rec.path === 'string' && rec.data)
        .map((rec) => ({
          path: rec.path,
          data: rec.data instanceof Uint8Array ? rec.data : new Uint8Array(rec.data),
          modifiedSecs: typeof rec.modifiedSecs === 'number' ? rec.modifiedSecs : 0,
        }));
    } catch (err) {
      // Private browsing / sandboxed cross-origin iframe: fall back cleanly to session memory.
      console.warn('IndexedDB unavailable; worlds will persist for this session only:', err);
      this.db = null;
      return [];
    }
  }

  flushFromWasm({ hasPending, takeNextOp, getBytes, getModifiedSecs }) {
    if (!hasPending || !hasPending()) {
      return this.pendingFlush;
    }

    const ops = [];
    while (hasPending()) {
      const encoded = takeNextOp();
      if (!encoded || encoded.length < 3) continue;
      const kind = encoded.slice(0, 2);
      const path = encoded.slice(2);
      if (kind === 'U:') {
        const bytes = getBytes(path);
        if (bytes) {
          ops.push({
            kind: 'put',
            path,
            data: new Uint8Array(bytes),
            modifiedSecs: getModifiedSecs(path),
          });
        }
      } else if (kind === 'D:') {
        ops.push({ kind: 'delete', path });
      }
    }

    if (!this.db || ops.length === 0) {
      return this.pendingFlush;
    }

    const txPromise = new Promise((resolve) => {
      try {
        const tx = this.db.transaction(STORE_NAME, 'readwrite');
        const store = tx.objectStore(STORE_NAME);
        for (const op of ops) {
          if (op.kind === 'put') {
            store.put({
              path: op.path,
              data: op.data,
              modifiedSecs: op.modifiedSecs,
            });
          } else {
            store.delete(op.path);
          }
        }
        tx.oncomplete = () => resolve();
        tx.onabort = () => resolve();
        tx.onerror = () => {
          const err = tx.error;
          if (err && err.name === 'QuotaExceededError') {
            console.warn('IndexedDB storage quota exceeded while saving world.');
            if (this.onError) {
              this.onError('Brak miejsca w pamięci przeglądarki (IndexedDB) do zapisania świata!');
            }
          } else {
            console.warn('IndexedDB write transaction failed:', err);
          }
          resolve();
        };
      } catch (err) {
        console.warn('Failed to flush writes to IndexedDB:', err);
        resolve();
      }
    });

    this.pendingFlush = this.pendingFlush.catch(() => {}).then(() => txPromise);
    return this.pendingFlush;
  }
}
