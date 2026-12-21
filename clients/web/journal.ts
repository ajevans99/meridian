// One opaque, versioned Rust snapshot includes both the draft and its effect
// ledger. A completed request is not durable until its transaction commits.
export interface Journal {
  read(): Promise<string>;
  write(value: string): Promise<void>;
  clear(): Promise<void>;
}

export class IndexedJournal implements Journal {
  constructor(private readonly name: string) {}

  private open(): Promise<IDBDatabase> {
    return new Promise((resolve, reject) => {
      const request = indexedDB.open(this.name, 1);
      request.onupgradeneeded = () => request.result.createObjectStore("state");
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
  }

  private async transact(
    mode: IDBTransactionMode,
    operation: (store: IDBObjectStore) => IDBRequest,
  ): Promise<unknown> {
    const db = await this.open();
    try {
      return await new Promise((resolve, reject) => {
        const tx = db.transaction("state", mode, { durability: "strict" });
        const request = operation(tx.objectStore("state"));
        tx.oncomplete = () => resolve(request.result);
        tx.onabort = () => reject(tx.error ?? new Error("Journal aborted"));
      });
    } finally {
      db.close();
    }
  }

  async read(): Promise<string> {
    const value = await this.transact("readonly", store => store.get(1));
    if (value === undefined) return "";
    if (typeof value !== "string") throw new Error("Invalid local record");
    return value;
  }

  async write(snapshot: string): Promise<void> {
    await this.transact("readwrite", store => store.put(snapshot, 1));
  }

  async clear(): Promise<void> {
    await this.transact("readwrite", store => store.delete(1));
  }
}
