// Files between this page and a computer, on the `files` channel. The messages are in
// contracts/control.md. Nothing is shown to the server: not a name, not a byte.

import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex } from "@noble/hashes/utils.js";

export const CHUNK = 32 * 1024;
export const MAX_FILE = 2 ** 30;
/** The computer takes two at once in each direction. The others wait here. */
const AT_ONCE = 2;
const HIGH_WATER = 1 << 20;
const LOW_WATER = 256 * 1024;
/** How far a file for a chosen folder may run ahead of what the computer has on its disk. */
const AHEAD = 4 * 1024 * 1024;
/** Received bytes are handed to the browser in pieces of this size, which it may keep on the disk. */
const PIECE = 4 * 1024 * 1024;

export interface RemoteEntry { name: string; kind: "folder" | "file" | "other"; size: number; modified: number }
export interface Place { name: string; path: string }
export interface Folder { path: string; parent?: string; places: Place[]; entries: RemoteEntry[]; cut: boolean }
export interface Transfer {
  key: string; direction: "from" | "to"; name: string; size: number; done: number;
  state: "waiting" | "active" | "done" | "failed" | "cancelled"; error: string;
}

/** The part of a data channel that is used here. */
export interface Channel {
  readyState: string; bufferedAmount: number; bufferedAmountLowThreshold: number;
  send(data: string | ArrayBuffer): void;
  addEventListener(type: "bufferedamountlow", listener: () => void, options?: { once: boolean }): void;
}

interface Job extends Transfer {
  /** The number it has on the channel: this page's own for a file it sends, the computer's for one it gets. */
  id?: number;
  path?: string;
  file?: File;
  to?: string;
  /** What a `fetch` was asked with. */
  asked?: number;
  tries?: number;
  accepted?: () => void;
  /** Bytes on the computer's disk, and who waits for more of them. */
  there?: number;
  more?: () => void;
  got?: { parts: Blob[]; piece: ArrayBuffer[]; pieceSize: number; hash: ReturnType<typeof sha256.create>; seq: number };
}

type Text = Record<string, unknown>;

const str = (v: unknown) => (typeof v === "string" ? v : "");
const num = (v: unknown) => (typeof v === "number" && Number.isSafeInteger(v) && v >= 0 ? v : 0);

/** One entry as the computer sent it, or nothing when it is not one. */
function entry(raw: unknown): RemoteEntry | undefined {
  const e = raw as Text | null;
  if (typeof e?.n !== "string" || e.n === "") return undefined;
  return { name: e.n, kind: e.k === "d" ? "folder" : e.k === "f" ? "file" : "other", size: num(e.s), modified: num(e.m) };
}

/** Folders first, then by name, the way people count: file2 before file10. */
export function sorted(entries: RemoteEntry[]): RemoteEntry[] {
  const order = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  return [...entries].sort((a, b) => Number(b.kind === "folder") - Number(a.kind === "folder") || order.compare(a.name, b.name));
}

/** The path of something in a folder. The computer's own separator is the one its path has. */
export function join(folder: string, name: string): string {
  const mark = /^[A-Za-z]:/.test(folder) ? "\\" : "/";
  return folder.endsWith(mark) ? folder + name : folder + mark + name;
}

/** A name to save under here: what hides, reorders or leaves the folder is taken out. */
export function localName(name: string): string {
  const clean = name.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}/\\:*?"<>|]/gu, "_").replace(/^[. ]+/, "_").replace(/[. ]+$/, "_");
  return clean || "file";
}

export class Files {
  private jobs: Job[] = [];
  private next = 1;
  private looks = new Map<number, { folder: Folder; done: (answer: Folder | { error: string }) => void; timer: ReturnType<typeof setTimeout> }>();
  private closed = false;
  private shown = 0;

  constructor(
    private readonly channel: Channel,
    private readonly changed: (transfers: Transfer[]) => void,
    /** A whole file, checked, to be saved here. */
    private readonly save: (name: string, data: Blob) => void,
  ) {
    channel.bufferedAmountLowThreshold = LOW_WATER;
  }

  private say(message: Text) {
    if (!this.closed && this.channel.readyState === "open") this.channel.send(JSON.stringify(message));
  }

  private tell(now = true) {
    // While bytes run, the page need not draw more than a few times a second.
    if (!now && Date.now() - this.shown < 250) return;
    this.shown = Date.now();
    this.changed(this.jobs.map(({ key, direction, name, size, done, state, error }) => ({ key, direction, name, size, done, state, error })));
  }

  private end(job: Job, state: Transfer["state"], error = "") {
    if (job.state !== "waiting" && job.state !== "active") return;
    job.state = state;
    job.error = error;
    job.got = undefined;
    job.accepted?.();
    job.more?.();
    this.tell();
    this.go();
  }

  // -------------------------------------------------------------- what a person asks for

  /** What is in a folder. An empty path is where to begin. */
  list(path: string): Promise<Folder | { error: string }> {
    if (this.closed || this.channel.readyState !== "open") return Promise.resolve({ error: "closed" });
    const id = this.next++;
    return new Promise((resolve) => {
      const done = (answer: Folder | { error: string }) => {
        clearTimeout(this.looks.get(id)?.timer);
        this.looks.delete(id);
        resolve(answer);
      };
      this.looks.set(id, { folder: { path: "", places: [], entries: [], cut: false }, done, timer: setTimeout(() => done({ error: "timeout" }), 30_000) });
      this.say({ t: "list", id, path });
    });
  }

  /** Gets a file from the computer. */
  fetch(path: string, name: string, size: number) {
    this.add({ direction: "from", name, size, path });
  }

  /** Sends a file to the computer, into this folder or into its folder for received files. */
  send(file: File, to?: string) {
    this.add({ direction: "to", name: file.name, size: file.size, file, to });
  }

  private add(job: Pick<Job, "direction" | "name" | "size"> & Partial<Job>) {
    const made: Job = { key: `${job.direction}-${this.next++}`, done: 0, state: "waiting", error: "", ...job };
    this.jobs.push(made);
    if (made.size > MAX_FILE) this.end(made, "failed", "too_large");
    else { this.tell(); this.go(); }
  }

  cancel(key: string) {
    const job = this.jobs.find((j) => j.key === key);
    if (!job || (job.state !== "waiting" && job.state !== "active")) return;
    if (job.id !== undefined) this.say(job.direction === "to" ? { t: "cancel", id: job.id } : { t: "reject", id: job.id, code: "cancelled" });
    this.end(job, "cancelled");
  }

  /** Takes what is over off the list. */
  clear() {
    this.jobs = this.jobs.filter((j) => j.state === "waiting" || j.state === "active");
    this.tell();
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    this.gone("closed");
  }

  /** Starts what waits, as far as the computer takes more. */
  private go() {
    if (this.closed) return;
    for (const direction of ["from", "to"] as const) {
      for (const job of this.jobs) {
        if (this.jobs.filter((j) => j.direction === direction && j.state === "active").length >= AT_ONCE) break;
        if (job.direction !== direction || job.state !== "waiting") continue;
        job.state = "active";
        if (direction === "to") void this.sendFile(job);
        else {
          job.asked = this.next++;
          this.say({ t: "fetch", id: job.asked, path: job.path });
        }
      }
    }
    this.tell();
  }

  // -------------------------------------------------------------- sending

  private async sendFile(job: Job) {
    const file = job.file!;
    const id = this.next++;
    job.id = id;
    const accepted = new Promise<void>((resolve) => { job.accepted = resolve; });
    this.say({ t: "offer", id, name: job.name, size: job.size, ...(job.to ? { to: job.to } : {}) });
    await accepted;
    const hash = sha256.create();
    const over = () => job.state !== "active" || this.closed;
    let seq = 0;
    try {
      for (let at = 0; at < file.size && !over(); at += PIECE) {
        const piece = new Uint8Array(await file.slice(at, at + PIECE).arrayBuffer());
        for (let from = 0; from < piece.length && !over(); from += CHUNK) {
          const bytes = piece.subarray(from, from + CHUNK);
          if (this.channel.bufferedAmount > HIGH_WATER) await this.drained();
          // Only a computer that says how far it is, is waited for.
          while (job.to && !over() && job.done - (job.there ?? 0) >= AHEAD) await new Promise<void>((resolve) => { job.more = resolve; });
          if (over()) return;
          hash.update(bytes);
          const message = new Uint8Array(8 + bytes.length);
          const head = new DataView(message.buffer);
          head.setUint32(0, id);
          head.setUint32(4, seq++);
          message.set(bytes, 8);
          this.channel.send(message.buffer);
          job.done += bytes.length;
          this.tell(false);
        }
      }
    } catch {
      // The file changed or went away while it was read, or the channel closed.
      this.say({ t: "cancel", id });
      this.end(job, "failed", "unreadable");
      return;
    }
    if (!over()) this.say({ t: "done", id, sha256: bytesToHex(hash.digest()) });
  }

  private drained(): Promise<void> {
    return new Promise((resolve) => {
      this.channel.addEventListener("bufferedamountlow", () => resolve(), { once: true });
      // The channel can close or drain just before the listener is there.
      const look = setInterval(() => {
        if (this.closed || this.channel.readyState !== "open" || this.channel.bufferedAmount <= LOW_WATER) { clearInterval(look); resolve(); }
      }, 250);
    });
  }

  // -------------------------------------------------------------- what the computer says

  message(data: unknown) {
    if (this.closed) return;
    if (data instanceof ArrayBuffer) return this.bytes(data);
    if (typeof data !== "string") return;
    let m: Text;
    try {
      m = JSON.parse(data) as Text;
    } catch {
      return;
    }
    const id = num(m.id);
    const sending = this.jobs.find((j) => j.direction === "to" && j.id === id && j.state === "active");
    const getting = this.jobs.find((j) => j.direction === "from" && j.id === id && j.state === "active");
    switch (m.t) {
      case "listing": return this.listing(id, m);
      case "refused": {
        const code = str(m.code) || "failed";
        this.looks.get(id)?.done({ error: code });
        const job = this.jobs.find((j) => j.direction === "from" && j.asked === id && j.state === "active");
        // One that was just stopped still holds its place there for a moment.
        if (job && code === "busy" && (job.tries = (job.tries ?? 0) + 1) <= 20) {
          setTimeout(() => { if (job.state === "active" && !this.closed) { job.state = "waiting"; job.asked = undefined; this.go(); } }, 500);
        } else if (job) this.end(job, "failed", code);
        return;
      }
      case "offer": return this.offered(id, m);
      case "accept": sending?.accepted?.(); return;
      case "got": if (sending) { sending.there = num(m.bytes); sending.more?.(); } return;
      case "gone": return this.gone(str(m.code) || "failed");
      case "saved": if (sending) { sending.done = sending.size; this.end(sending, "done"); } return;
      case "reject":
      case "failed": if (sending) this.end(sending, "failed", str(m.code) || "failed"); return;
      case "cancel": if (getting) this.end(getting, "failed", "stopped"); return;
      case "done": if (getting) this.finished(getting, str(m.sha256)); return;
    }
  }

  /** The computer does nothing with files any more, until it is asked again. */
  private gone(code: string) {
    for (const look of [...this.looks.values()]) look.done({ error: code });
    // All of them first: ending one would start the next.
    for (const job of this.jobs) if (job.state === "waiting") { job.state = "failed"; job.error = code; }
    for (const job of this.jobs) this.end(job, "failed", code);
    this.tell();
  }

  private listing(id: number, m: Text) {
    const look = this.looks.get(id);
    if (!look) return;
    const { folder } = look;
    folder.path = str(m.path);
    if (typeof m.parent === "string") folder.parent = m.parent;
    for (const raw of Array.isArray(m.places) ? m.places : []) {
      const place = raw as Text | null;
      if (typeof place?.n === "string" && typeof place.p === "string") folder.places.push({ name: place.n, path: place.p });
    }
    for (const raw of Array.isArray(m.entries) ? m.entries : []) {
      const one = entry(raw);
      if (one) folder.entries.push(one);
    }
    folder.cut ||= m.cut === true;
    if (m.last === true || folder.entries.length > 20_000) look.done({ ...folder, entries: sorted(folder.entries) });
  }

  /** Only a file this page asked for is taken. */
  private offered(id: number, m: Text) {
    const job = this.jobs.find((j) => j.direction === "from" && j.asked !== undefined && j.asked === m.for && j.id === undefined && j.state === "active");
    const size = num(m.size);
    if (!job || size > MAX_FILE) {
      this.say({ t: "reject", id, code: "cancelled" });
      if (job) this.end(job, "failed", "too_large");
      return;
    }
    job.id = id;
    job.size = size;
    job.got = { parts: [], piece: [], pieceSize: 0, hash: sha256.create(), seq: 0 };
    this.say({ t: "accept", id });
    this.tell();
  }

  private bytes(data: ArrayBuffer) {
    if (data.byteLength < 8 || data.byteLength > 8 + CHUNK) return;
    const head = new DataView(data);
    const job = this.jobs.find((j) => j.direction === "from" && j.id === head.getUint32(0) && j.state === "active");
    const got = job?.got;
    if (!job || !got) return;
    const bytes = data.slice(8);
    if (head.getUint32(4) !== got.seq || job.done + bytes.byteLength > job.size) return this.broken(job, "bad_data");
    got.seq++;
    got.hash.update(new Uint8Array(bytes));
    got.piece.push(bytes);
    got.pieceSize += bytes.byteLength;
    job.done += bytes.byteLength;
    if (got.pieceSize >= PIECE) {
      got.parts.push(new Blob(got.piece));
      got.piece = [];
      got.pieceSize = 0;
    }
    this.tell(false);
  }

  private broken(job: Job, code: string) {
    this.say({ t: "failed", id: job.id, code });
    this.end(job, "failed", code);
  }

  private finished(job: Job, hash: string) {
    const got = job.got;
    if (!got || job.done !== job.size) return this.broken(job, "bad_data");
    if (bytesToHex(got.hash.digest()) !== hash.toLowerCase()) return this.broken(job, "checksum");
    const whole = new Blob([...got.parts, ...got.piece], { type: "application/octet-stream" });
    this.say({ t: "saved", id: job.id });
    this.save(localName(job.name), whole);
    this.end(job, "done");
  }
}
