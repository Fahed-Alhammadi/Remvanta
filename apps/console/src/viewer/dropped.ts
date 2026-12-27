// What a person drops on the page, or picks: files, and folders with all that is in them.

import { count, MOST } from "./files";
import type { Tree } from "./files";

export interface Dropped { files: File[]; folders: Tree[] }

/** What systems leave in folders for themselves. Nobody means to send it. */
const LITTER = new Set([".DS_Store", "Thumbs.db", "desktop.ini"]);

/** Reads what was dropped. Undefined when it is more than a computer takes at once. */
export async function readDropped(data: DataTransfer): Promise<Dropped | undefined> {
  // All of it is asked for before the first wait: the browser empties the list after that.
  const found = Array.from(data.items).filter((i) => i.kind === "file").map((i) => ({ entry: i.webkitGetAsEntry?.() ?? null, file: i.getAsFile() }));
  const left = { things: MOST };
  const dropped: Dropped = { files: [], folders: [] };
  try {
    for (const { entry, file } of found) {
      if (entry?.isDirectory) dropped.folders.push(await tree(entry as FileSystemDirectoryEntry, left));
      else if (file) {
        if (--left.things < 0) throw TOO_MANY;
        dropped.files.push(file);
      }
    }
  } catch (e) {
    if (e === TOO_MANY) return undefined;
    throw e;
  }
  return dropped;
}

const TOO_MANY = new Error("too many");

async function tree(folder: FileSystemDirectoryEntry, left: { things: number }): Promise<Tree> {
  const all: Tree = { name: folder.name, folders: [], files: [] };
  if (--left.things < 0) throw TOO_MANY;
  const reader = folder.createReader();
  for (;;) {
    // It gives at most a hundred at a time, and none at the end.
    const some = await new Promise<FileSystemEntry[]>((resolve, reject) => reader.readEntries(resolve, reject));
    if (!some.length) return all;
    for (const entry of some) {
      if (entry.isDirectory) all.folders.push(await tree(entry as FileSystemDirectoryEntry, left));
      else if (!LITTER.has(entry.name)) {
        if (--left.things < 0) throw TOO_MANY;
        all.files.push(await new Promise<File>((resolve, reject) => (entry as FileSystemFileEntry).file(resolve, reject)));
      }
    }
  }
}

/** A folder that was picked: the browser gives its files, each with its way through the folders. */
export function picked(list: File[]): Tree | undefined {
  const top: Tree = { name: "", folders: [], files: [] };
  for (const file of list) {
    const way = file.webkitRelativePath.split("/").slice(0, -1);
    if (LITTER.has(file.name) || !way.length) continue;
    let at = top;
    for (const name of way) {
      let next = at.folders.find((f) => f.name === name);
      if (!next) at.folders.push(next = { name, folders: [], files: [] });
      at = next;
    }
    at.files.push(file);
  }
  const whole = top.folders[0];
  return whole && count(whole).things <= MOST ? whole : undefined;
}
