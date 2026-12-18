// What this browser keeps to be a viewer: its key, which cannot be read out, and the keys of
// the devices it has seen. All of it stays in this browser profile (IndexedDB).

export interface Identity {
  userId: string;
  deviceId: string;
  privateKey: CryptoKey;
  /** The public half, 65 bytes, base64url. */
  publicKey: string;
}

export interface Pin {
  id: string;
  /** The device's public key when this browser first saw it, base64url. */
  key: string;
  /** True once the person compared the verification code. */
  verified: boolean;
}

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("remvanta-viewer", 1);
    request.onupgradeneeded = () => {
      request.result.createObjectStore("identity", { keyPath: "userId" });
      request.result.createObjectStore("pins", { keyPath: "id" });
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error("storage"));
  });
}

async function run<T>(store: "identity" | "pins", mode: IDBTransactionMode, work: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await open();
  try {
    return await new Promise<T>((resolve, reject) => {
      const request = work(db.transaction(store, mode).objectStore(store));
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error ?? new Error("storage"));
    });
  } finally {
    db.close();
  }
}

export const store = {
  identity: (userId: string) => run<Identity | undefined>("identity", "readonly", (s) => s.get(userId)),
  saveIdentity: (identity: Identity) => run("identity", "readwrite", (s) => s.put(identity)),
  forgetIdentity: (userId: string) => run("identity", "readwrite", (s) => s.delete(userId)),
  pin: (userId: string, deviceId: string) => run<Pin | undefined>("pins", "readonly", (s) => s.get(`${userId}:${deviceId}`)),
  savePin: (userId: string, deviceId: string, key: string, verified: boolean) =>
    run("pins", "readwrite", (s) => s.put({ id: `${userId}:${deviceId}`, key, verified } satisfies Pin)),
};
