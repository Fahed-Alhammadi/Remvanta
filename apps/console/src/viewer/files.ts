// Files between this page and a computer, on the `files` channel or the tunnel. The messages are in
// contracts/control.md. Nothing is shown to the server: not a name, not a byte.

import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex } from "@noble/hashes/utils.js";
import { every } from "./clock";

export const CHUNK = 32 * 1024;
export const MAX_FILE = 2 ** 30;
/** The computer takes two at once in each direction. The others wait here. */
const AT_ONCE = 2;
/** How far a file for a chosen folder may run ahead of what the computer has on its disk. */
const AHEAD = 4 * 1024 * 1024;
/** So many files get a line each. */
const APIECE = 10;
/** Received bytes are handed to the browser in pieces of this size, which it may keep on the disk. */
const PIECE = 4 * 1024 * 1024;

export interface RemoteEntry { name: string; kind: "folder" | "file" | "other"; size: number; modified: number }
export interface Place { name: string; path: string }
/** `makes`: the computer can make folders, so whole ones can be sent to it. Said where one begins. */
export interface Folder { path: string; parent?: string; places: Place[]; entries: RemoteEntry[]; cut: boolean; makes?: boolean }
/** A folder of this computer, to be sent. */
export interface Tree { name: string; folders: Tree[]; files: File[] }
/** The most files and folders a computer takes in one session. */
export const MOST = 10_000;
export interface Transfer {
  key: string; direction: "from" | "to"; name: string; size: number; done: number;
  state: "waiting" | "active" | "done" | "failed" | "cancelled"; error: string;
  /** A whole folder: how many files it has, how many are there, and how many could not be sent. */
  files?: { all: number; there: number; bad: number };
}

/** How many files and folders are in it, and how many bytes. */
export function count(tree: Tree): { things: number; files: number; bytes: number } {
  const all = { things: 1 + tree.files.length, files: tree.files.length, bytes: tree.files.reduce((sum, f) => sum + f.size, 0) };
  for (const sub of tree.folders) {
    const more = count(sub);
    all.things += more.things; all.files += more.files; all.bytes += more.bytes;
  }
  return all;
}

/** What the messages travel on: a data channel, or the tunnel through the server. */
export interface Line {
  send(data: string | ArrayBuffer): void;
  readonly bufferedAmount: number;
  /** A file waits while more than this is on its way out. It goes on at a quarter of it. */
  readonly most: number;
  /** Calls back when little waits any more, on a line that can tell. */
  low?(then: () => void): void;
}

interface Job extends Transfer {
  /** The folder it is a part of. Only that is shown. */
  part?: Whole;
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

/** A folder on its way. Its files take their turn a few at a time. */
interface Whole extends Transfer { files: { all: number; there: number; bad: number }; ended: number; walked?: boolean; next?: () => void }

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
  private wholes: Whole[] = [];
  private asks = new Map<number, (answer: { path: string } | { error: string }) => void>();
  private next = 1;
  private looks = new Map<number, { folder: Folder; done: (answer: Folder | { error: string }) => void; timer: ReturnType<typeof setTimeout> }>();
  private closed = false;
  private shown = 0;

  constructor(
    private readonly line: Line,
    private readonly changed: (transfers: Transfer[]) => void,
    /** A whole file, checked, to be saved here. */
    private readonly save: (name: string, data: Blob) => void,
  ) {}

  private say(message: Text) {
    if (!this.closed) this.line.send(JSON.stringify(message));
  }

  private tell(now = true) {
    // While bytes run, the page need not draw more than a few times a second.
    if (!now && Date.now() - this.shown < 250) return;
    this.shown = Date.now();
    const shown: Transfer[] = this.jobs.filter((j) => !j.part).map(({ key, direction, name, size, done, state, error }) => ({ key, direction, name, size, done, state, error }));
    for (const w of this.wholes) {
      const now = this.jobs.reduce((sum, j) => (j.part === w ? sum + j.done : sum), 0);
      shown.push({ key: w.key, direction: "to", name: w.name, size: w.size, done: Math.min(w.size, w.done + now), state: w.state, error: w.error, files: { ...w.files } });
    }
    this.changed(shown);
  }

  private end(job: Job, state: Transfer["state"], error = "") {
    if (job.state !== "waiting" && job.state !== "active") return;
    job.state = state;
    job.error = error;
    job.got = undefined;
    job.accepted?.();
    job.more?.();
    if (job.part) this.ended(job, job.part);
    this.tell();
    this.go();
  }

  // -------------------------------------------------------------- what a person asks for

  /** What is in a folder. An empty path is where to begin. */
  list(path: string): Promise<Folder | { error: string }> {
    if (this.closed) return Promise.resolve({ error: "closed" });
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

  /** Sends files to the computer. Many of them are shown as one line, and take their turn as those of a folder do. */
  sendAll(list: File[], to?: string) {
    if (list.length <= APIECE) for (const file of list) this.send(file, to);
    else this.whole({ name: `${list.length.toLocaleString("en")} files`, folders: [], files: list }, to, true);
  }

  /** Sends a file to the computer, into this folder or into its folder for received files. */
  send(file: File, to?: string) {
    this.add({ direction: "to", name: file.name, size: file.size, file, to });
  }

  /**
   * Sends a folder with all that is in it, into this folder there. It becomes a new one: nothing that is
   * there already is touched.
   */
  sendFolder(tree: Tree, to: string) {
    this.whole(tree, to, false);
  }

  private whole(tree: Tree, to: string | undefined, loose: boolean) {
    const all = count(tree);
    const whole: Whole = { key: `whole-${this.next++}`, direction: "to", name: tree.name, size: all.bytes, done: 0, state: "active", error: "",
      files: { all: all.files, there: 0, bad: 0 }, ended: 0 };
    this.wholes.push(whole);
    this.tell();
    void (loose ? this.give(tree.files, to, whole) : this.walk(tree, to!, whole)).then(() => { whole.walked = true; this.over(whole); });
  }

  private async walk(tree: Tree, to: string, whole: Whole) {
    const made = await this.make(to, tree.name);
    if (whole.state !== "active") return;
    if ("error" in made) {
      const { files, bytes } = count(tree);
      whole.files.bad += files;
      whole.ended += files;
      whole.done += bytes;
      whole.error ||= made.error;
      return;
    }
    await this.give(tree.files, made.path, whole);
    for (const sub of tree.folders) {
      if (whole.state !== "active") return;
      await this.walk(sub, made.path, whole);
    }
  }

  /** Puts files on the list, a few at a time. */
  private async give(files: File[], to: string | undefined, whole: Whole) {
    for (const file of files) {
      // Two are on their way and two wait: a folder with thousands of files never fills the list.
      while (whole.state === "active" && this.jobs.filter((j) => j.part === whole).length >= 2 * AT_ONCE) await new Promise<void>((resolve) => { whole.next = resolve; });
      if (whole.state !== "active") return;
      this.add({ direction: "to", name: file.name, size: file.size, file, to, part: whole });
    }
  }

  /** One file of a folder is over. It leaves the list, so that a large folder stays quick. */
  private ended(job: Job, whole: Whole) {
    this.jobs = this.jobs.filter((j) => j !== job);
    whole.ended++;
    whole.done += job.state === "done" ? job.size : 0;
    if (job.state === "done") whole.files.there++;
    else { whole.files.bad++; if (job.error) whole.error ||= job.error; }
    whole.next?.();
    this.over(whole);
  }

  private over(whole: Whole) {
    if (whole.state !== "active" || !whole.walked || whole.ended < whole.files.all) return;
    whole.state = whole.files.bad || whole.error ? "failed" : "done";
    this.tell();
  }

  private stop(whole: Whole, state: "cancelled" | "failed", error = "") {
    if (whole.state !== "active") return;
    whole.state = state;
    whole.error = error;
    whole.next?.();
  }

  /** Makes a folder there. */
  private make(path: string, name: string): Promise<{ path: string } | { error: string }> {
    if (this.closed) return Promise.resolve({ error: "closed" });
    const id = this.next++;
    return new Promise((resolve) => {
      // Longer than a question of Windows can hold the files there, which is a minute.
      const timer = setTimeout(() => done({ error: "timeout" }), 90_000);
      const done = (answer: { path: string } | { error: string }) => {
        clearTimeout(timer);
        this.asks.delete(id);
        resolve(answer);
      };
      this.asks.set(id, done);
      this.say({ t: "make", id, path, name });
    });
  }

  private add(job: Pick<Job, "direction" | "name" | "size"> & Partial<Job>) {
    const made: Job = { key: `${job.direction}-${this.next++}`, done: 0, state: "waiting", error: "", ...job };
    this.jobs.push(made);
    if (made.size > MAX_FILE) this.end(made, "failed", "too_large");
    else { this.tell(); this.go(); }
  }

  cancel(key: string) {
    const whole = this.wholes.find((w) => w.key === key);
    if (whole) {
      this.stop(whole, "cancelled");
      for (const job of this.jobs.filter((j) => j.part === whole)) this.cancel(job.key);
      this.tell();
      return;
    }
    const job = this.jobs.find((j) => j.key === key);
    if (!job || (job.state !== "waiting" && job.state !== "active")) return;
    if (job.id !== undefined) this.say(job.direction === "to" ? { t: "cancel", id: job.id } : { t: "reject", id: job.id, code: "cancelled" });
    this.end(job, "cancelled");
  }

  /** Takes what is over off the list. */
  clear() {
    this.jobs = this.jobs.filter((j) => j.state === "waiting" || j.state === "active");
    this.wholes = this.wholes.filter((w) => w.state === "active");
    this.tell();
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    this.gone("closed");
  }

  /** The line was cut. What is on its way is lost, and what is asked next goes over a new one. */
  cut() {
    if (!this.closed) this.gone("cut");
  }

  /** Starts what waits, as far as the computer takes more. */
  private go() {
    if (this.closed) return;
    for (const direction of ["from", "to"] as const) {
      let room = AT_ONCE - this.jobs.filter((j) => j.direction === direction && j.state === "active").length;
      for (const job of [...this.jobs]) {
        if (room <= 0) break;
        if (job.direction !== direction || job.state !== "waiting") continue;
        room--;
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
          // Only a computer that says how far it is, is waited for.
          while (job.to && !over() && job.done - (job.there ?? 0) >= AHEAD) await new Promise<void>((resolve) => { job.more = resolve; });
          // Looked at last, and again after each wait: other files use the line too.
          while (!over() && this.line.bufferedAmount > this.line.most) await this.drained();
          if (over()) return;
          hash.update(bytes);
          const message = new Uint8Array(8 + bytes.length);
          const head = new DataView(message.buffer);
          head.setUint32(0, id);
          head.setUint32(4, seq++);
          message.set(bytes, 8);
          this.line.send(message.buffer);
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
      this.line.low?.(resolve);
      // Not every line can tell, and one can close or drain just before it is asked.
      const stop = every(20, () => {
        if (this.closed || this.line.bufferedAmount <= this.line.most / 4) { stop(); resolve(); }
      });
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
        this.asks.get(id)?.({ error: code });
        const job = this.jobs.find((j) => j.direction === "from" && j.asked === id && j.state === "active");
        // One that was just stopped still holds its place there for a moment.
        if (job && code === "busy" && (job.tries = (job.tries ?? 0) + 1) <= 20) {
          setTimeout(() => { if (job.state === "active" && !this.closed) { job.state = "waiting"; job.asked = undefined; this.go(); } }, 500);
        } else if (job) this.end(job, "failed", code);
        return;
      }
      case "made": this.asks.get(id)?.({ path: str(m.path) }); return;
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
    for (const whole of this.wholes) this.stop(whole, "failed", code);
    for (const ask of [...this.asks.values()]) ask({ error: code });
    // All of them first: ending one would start the next.
    for (const job of this.jobs) if (job.state === "waiting") { job.state = "failed"; job.error = code; }
    for (const job of [...this.jobs]) this.end(job, "failed", code);
    this.jobs = this.jobs.filter((j) => !j.part);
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
    folder.makes ||= m.makes === true;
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
