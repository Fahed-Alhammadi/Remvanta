import { createHash } from "node:crypto";
import { describe, expect, it } from "vitest";
import { CHUNK, Files, MAX_FILE, join, localName, sorted } from "./files";
import type { Folder, Line, Transfer } from "./files";

/** A channel that keeps what was sent. `full`: it has more waiting than it wants. */
function setup() {
  const said: Record<string, unknown>[] = [];
  const bytes: ArrayBuffer[] = [];
  const channel: Line & { bufferedAmount: number } = {
    bufferedAmount: 0, most: 1 << 20,
    send: (data) => { if (typeof data === "string") said.push(JSON.parse(data) as Record<string, unknown>); else bytes.push(data); },
  };
  let list: Transfer[] = [];
  const saved: { name: string; data: Blob }[] = [];
  const files = new Files(channel, (t) => { list = t; }, (name, data) => saved.push({ name, data }));
  const hear = (m: object) => files.message(JSON.stringify(m));
  return { files, channel, said, bytes, saved, hear, now: () => list };
}
const chunk = (id: number, seq: number, text: string) => {
  const data = new TextEncoder().encode(text);
  const out = new Uint8Array(8 + data.length);
  new DataView(out.buffer).setUint32(0, id);
  new DataView(out.buffer).setUint32(4, seq);
  out.set(data, 8);
  return out.buffer;
};
const hash = (text: string) => createHash("sha256").update(text).digest("hex");
const settle = () => new Promise((r) => setTimeout(r, 20));

it("a line that is cut fails what is on its way, and the next file goes again", async () => {
  const { files, said, hear, now } = setup();
  files.fetch("/a", "a", 5);
  const look = files.list("/");
  files.send(new File(["hello"], "b"));
  files.cut();
  expect(await look).toEqual({ error: "cut" });
  expect(now().map((t) => [t.state, t.error])).toEqual([["failed", "cut"], ["failed", "cut"]]);
  said.length = 0;
  files.fetch("/c", "c", 1);
  expect(said).toMatchObject([{ t: "fetch", path: "/c" }]);
  hear({ t: "refused", id: said[0]!.id, code: "not_found" });
  expect(now().at(-1)).toMatchObject({ name: "c", state: "failed", error: "not_found" });
});

it("a file waits while enough is on its way out, and goes on when it has left", async () => {
  const { files, channel, said, bytes, hear } = setup();
  files.send(new File([new Uint8Array(3 * CHUNK)], "big"));
  channel.bufferedAmount = channel.most + 1;
  hear({ t: "accept", id: said[0]!.id });
  await settle();
  expect(bytes).toHaveLength(0);
  channel.bufferedAmount = channel.most / 4;
  await settle();
  await settle();
  expect(bytes).toHaveLength(3);
});

it("looks at the line again after it waited for the computer's disk", async () => {
  const { files, channel, said, bytes, hear } = setup();
  const ahead = (4 * 1024 * 1024) / CHUNK;
  files.send(new File([new Uint8Array((ahead + 2) * CHUNK)], "big"), "/tmp");
  const { id } = said[0]!;
  hear({ t: "accept", id });
  await settle();
  expect(bytes).toHaveLength(ahead);
  // Something else filled the line while the file waited.
  channel.bufferedAmount = channel.most + 1;
  hear({ t: "got", id, bytes: 4 * 1024 * 1024 });
  await settle();
  expect(bytes).toHaveLength(ahead);
  channel.bufferedAmount = 0;
  await settle();
  await settle();
  expect(bytes).toHaveLength(ahead + 2);
});

describe("files from the computer", () => {
  it("puts a folder together from its messages", async () => {
    const { files, said, hear } = setup();
    const answer = files.list("");
    const id = said[0]!.id;
    hear({ t: "listing", id, path: "/home/me", parent: "/home", places: [{ n: "Home", p: "/home/me" }], entries: [{ n: "file10", k: "f", s: 3 }, { n: "x", k: "o" }], cut: false, last: false });
    hear({ t: "listing", id, path: "/home/me", parent: "/home", entries: [{ n: "file2", k: "f", s: 1, m: 5 }, { n: "zoo", k: "d" }, { bad: 1 }], cut: true, last: true });
    const folder = (await answer) as Folder;
    expect(folder.entries.map((e) => e.name)).toEqual(["zoo", "file2", "file10", "x"]);
    expect(folder).toMatchObject({ path: "/home/me", parent: "/home", cut: true, places: [{ name: "Home", path: "/home/me" }] });
  });

  it("says why a folder is not shown", async () => {
    const { files, said, hear } = setup();
    const answer = files.list("/root");
    hear({ t: "refused", id: said[0]!.id, code: "not_allowed" });
    expect(await answer).toEqual({ error: "not_allowed" });
  });

  it("fetches a file, checks it and saves it once", async () => {
    const { files, said, saved, hear, now } = setup();
    files.fetch("/home/me/a.txt", "a.txt", 5);
    hear({ t: "offer", id: 40, name: "a.txt", size: 5, for: said[0]!.id });
    expect(said[1]).toEqual({ t: "accept", id: 40 });
    files.message(chunk(40, 0, "hel"));
    files.message(chunk(40, 1, "lo"));
    hear({ t: "done", id: 40, sha256: hash("hello") });
    expect(said[2]).toEqual({ t: "saved", id: 40 });
    expect(await saved[0]!.data.text()).toBe("hello");
    hear({ t: "done", id: 40, sha256: hash("hello") });
    expect(saved).toHaveLength(1);
    expect(now()[0]!.state).toBe("done");
  });

  it("saves nothing that was changed, came out of order or is too long", () => {
    for (const wrong of ["hash", "order", "long"]) {
      const { files, said, saved, hear, now } = setup();
      files.fetch("/a", "a", 5);
      hear({ t: "offer", id: 1, name: "a", size: 5, for: said[0]!.id });
      files.message(chunk(1, wrong === "order" ? 1 : 0, wrong === "long" ? "hello!" : "hello"));
      hear({ t: "done", id: 1, sha256: hash("other") });
      expect(saved).toHaveLength(0);
      expect(now()[0]!.state, wrong).toBe("failed");
    }
  });

  it("takes no file it did not ask for", () => {
    const { said, hear, now } = setup();
    hear({ t: "offer", id: 9, name: "virus.exe", size: 5 });
    hear({ t: "offer", id: 10, name: "virus.exe", size: 5, for: 77 });
    expect(said).toEqual([{ t: "reject", id: 9, code: "cancelled" }, { t: "reject", id: 10, code: "cancelled" }]);
    expect(now()).toEqual([]);
  });

  it("asks for two at a time and goes on when one ends", () => {
    const { files, said, hear, now } = setup();
    for (const name of ["a", "b", "c"]) files.fetch(`/${name}`, name, 1);
    expect(said.map((m) => m.path)).toEqual(["/a", "/b"]);
    hear({ t: "refused", id: said[0]!.id, code: "not_found" });
    expect(said.map((m) => m.path)).toEqual(["/a", "/b", "/c"]);
    expect(now()[0]).toMatchObject({ state: "failed", error: "not_found" });
  });
});

describe("files to the computer", () => {
  it("offers, sends in pieces once accepted, and is done when it was saved", async () => {
    const { files, said, bytes, hear, now } = setup();
    const text = "x".repeat(CHUNK + 10);
    files.send(new File([text], "big.txt"), "/home/me");
    expect(said[0]).toMatchObject({ t: "offer", name: "big.txt", size: text.length, to: "/home/me" });
    await settle();
    expect(bytes).toHaveLength(0);
    hear({ t: "accept", id: said[0]!.id });
    await settle();
    expect(bytes.map((b) => b.byteLength)).toEqual([CHUNK + 8, 18]);
    expect(said[1]).toEqual({ t: "done", id: said[0]!.id, sha256: hash(text) });
    expect(now()[0]!.state).toBe("active");
    hear({ t: "saved", id: said[0]!.id });
    expect(now()[0]!.state).toBe("done");
  });

  it("stops when the computer says no or the person cancels", async () => {
    const { files, said, bytes, hear, now } = setup();
    files.send(new File(["a"], "a"));
    hear({ t: "reject", id: said[0]!.id, code: "no_space" });
    expect(now()[0]).toMatchObject({ state: "failed", error: "no_space" });
    files.send(new File(["b"], "b"));
    files.cancel(now()[1]!.key);
    expect(said.at(-1)).toMatchObject({ t: "cancel" });
    await settle();
    expect(bytes).toHaveLength(0);
  });

  it("does not run far ahead of the computer's disk", async () => {
    const { files, said, bytes, hear } = setup();
    const size = 6 * 1024 * 1024;
    files.send(new File([new Uint8Array(size)], "big"), "/home/me");
    const id = said[0]!.id;
    hear({ t: "accept", id });
    await settle();
    const sent = () => bytes.reduce((n, b) => n + b.byteLength - 8, 0);
    expect(sent()).toBe(4 * 1024 * 1024);
    hear({ t: "got", id, bytes: 1024 * 1024 });
    await settle();
    expect(sent()).toBe(5 * 1024 * 1024);
    hear({ t: "got", id, bytes: 4 * 1024 * 1024 });
    await settle();
    expect(sent()).toBe(size);
  });

  it("ends everything at once when the screen there is locked", async () => {
    const { files, said, hear, now } = setup();
    const look = files.list("/");
    for (const name of ["a", "b", "c"]) files.fetch(`/${name}`, name, 1);
    const before = said.length;
    hear({ t: "gone", code: "nobody" });
    expect(await look).toEqual({ error: "nobody" });
    expect(now().map((t) => t.error)).toEqual(["nobody", "nobody", "nobody"]);
    expect(said.length, "nothing new was asked for").toBe(before);
  });

  it("refuses here what the computer would refuse, and ends everything with the session", () => {
    const { files, said, now } = setup();
    files.fetch("/huge", "huge", MAX_FILE + 1);
    expect(said).toHaveLength(0);
    expect(now()[0]).toMatchObject({ state: "failed", error: "too_large" });
    files.fetch("/a", "a", 1);
    files.close();
    expect(now()[1]).toMatchObject({ state: "failed", error: "closed" });
  });
});

describe("names and paths", () => {
  it("uses the computer's own separator", () => {
    expect(join("C:\\", "a")).toBe("C:\\a");
    expect(join("C:\\Users\\me", "a")).toBe("C:\\Users\\me\\a");
    expect(join("/", "a")).toBe("/a");
    expect(join("/home/me", "a\\b")).toBe("/home/me/a\\b");
  });
  it("saves under a name that hides nothing", () => {
    expect(localName("report.pdf")).toBe("report.pdf");
    expect(localName("gpj.\u202eexe")).toBe("gpj._exe");
    expect(localName("../../x")).toBe("__.._x");
    expect(localName(".bashrc")).toBe("_bashrc");
    expect(localName("...")).toBe("_");
  });
  it("counts like people do", () => {
    const of = (name: string) => ({ name, kind: "file" as const, size: 0, modified: 0 });
    expect(sorted([of("b"), of("a10"), of("A2")]).map((e) => e.name)).toEqual(["A2", "a10", "b"]);
  });
});

describe("a whole folder to the computer", () => {
  const file = (name: string, text = "") => new File([text], name);
  const tree = { name: "Photos", files: [file("a.txt")], folders: [{ name: "Trip", files: [file("b.txt"), file("c.txt")], folders: [{ name: "Empty", files: [], folders: [] }] }] };

  it("makes each folder where the computer says it is, and shows one line for all of it", async () => {
    const { files, said, hear, now } = setup();
    files.sendFolder(tree, "/to");
    let read = 0;
    const answer = async () => {
      for (let quiet = 0; quiet < 3; quiet++) {
        await settle();
        while (read < said.length) {
          const m = said[read++]!;
          quiet = 0;
          if (m.t === "make") hear({ t: "made", id: m.id, path: `${m.path as string}/${m.name === "Photos" ? "Photos (2)" : m.name as string}` });
          if (m.t === "offer") hear({ t: "accept", id: m.id });
          if (m.t === "done") hear({ t: "saved", id: m.id });
        }
      }
    };
    await answer();
    expect(said.filter((m) => m.t === "make").map((m) => `${m.path as string}|${m.name as string}`)).toEqual(["/to|Photos", "/to/Photos (2)|Trip", "/to/Photos (2)/Trip|Empty"]);
    expect(said.filter((m) => m.t === "offer").map((m) => `${m.to as string}/${m.name as string}`)).toEqual(["/to/Photos (2)/a.txt", "/to/Photos (2)/Trip/b.txt", "/to/Photos (2)/Trip/c.txt"]);
    expect(now()).toMatchObject([{ name: "Photos", state: "done", files: { all: 3, there: 3, bad: 0 } }]);
  });

  it("shows many loose files as one line, and never has more than a few under way", async () => {
    const { files, said, hear, now } = setup();
    files.sendAll(Array.from({ length: 3000 }, (_, n) => file(`${n}.txt`)), "/to");
    await settle();
    expect(now()).toMatchObject([{ name: "3,000 files", state: "active", files: { all: 3000, there: 0, bad: 0 } }]);
    expect(said.filter((m) => m.t === "make")).toEqual([]);
    expect(said.filter((m) => m.t === "offer")).toHaveLength(2);
    hear({ t: "accept", id: said[0]!.id });
    await settle();
    hear({ t: "saved", id: said[0]!.id });
    await settle();
    expect(said.filter((m) => m.t === "offer")).toHaveLength(3);
    expect(now()[0]!.files).toEqual({ all: 3000, there: 1, bad: 0 });
  });

  it("goes on without what could not be sent, and says how many that were", async () => {
    const { files, said, hear, now } = setup();
    files.sendFolder(tree, "/to");
    hear({ t: "made", id: said[0]!.id, path: "/to/Photos" });
    await settle();
    hear({ t: "reject", id: said.find((m) => m.t === "offer")!.id, code: "bad_name" });
    await settle();
    hear({ t: "refused", id: said.filter((m) => m.t === "make")[1]!.id, code: "not_allowed" });
    await settle();
    expect(now()).toMatchObject([{ state: "failed", error: "bad_name", files: { all: 3, there: 0, bad: 3 } }]);
  });

  it("stops as a whole, by the person and with the session", async () => {
    const { files, said, hear, now } = setup();
    files.sendFolder(tree, "/to");
    hear({ t: "made", id: said[0]!.id, path: "/to/Photos" });
    await settle();
    files.cancel(now()[0]!.key);
    await settle();
    expect(said.at(-1)).toMatchObject({ t: "cancel" });
    expect(now()).toMatchObject([{ state: "cancelled" }]);
    files.sendFolder(tree, "/to");
    files.close();
    await settle();
    expect(now().at(-1)).toMatchObject({ state: "failed", error: "closed" });
    expect(said.filter((m) => m.t === "offer")).toHaveLength(1);
  });
});
