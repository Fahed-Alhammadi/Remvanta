import { useCallback, useEffect, useRef, useState } from "react";
import type { DragEvent } from "react";
import { dateTime, fileSize } from "../format";
import { Icon } from "../icons";
import { Button, IconButton, useToast } from "../ui";
import { join } from "../viewer/files";
import type { Files, Folder, Transfer } from "../viewer/files";

const errors: Record<string, string> = {
  nobody: "Nobody is signed in there, or its screen is locked. Sign in or unlock it first: you see the files of that person.",
  not_allowed: "The person signed in there may not open this.",
  not_found: "It is not there any more.",
  not_a_file: "This is no ordinary file.",
  bad_path: "This place cannot be opened.",
  bad_name: "A file with this name cannot be saved there. Rename it first.",
  too_large: "It is larger than 1 GB, the most one file may be.",
  session_limit: "This session has moved as much as one may (5 GB). Connect again to go on.",
  no_space: "There is not enough free space there.",
  disk: "It could not be written there.",
  off: "Files are turned off on that computer.",
  failed: "That computer could not do it. Try again.",
  busy: "That computer is busy with other files. Try again in a moment.",
  checksum: "It did not arrive whole. Try again.",
  bad_data: "It did not arrive whole. Try again.",
  changed: "The file changed while it was sent. Try again.",
  unreadable: "The file could not be read here.",
  timeout: "That computer did not answer in time.",
  closed: "The session ended.",
  stopped: "That computer stopped it.",
};
const why = (code: string) => errors[code] ?? "It did not work.";

/** The files of the computer in a session: look, fetch, send. `browse`: more than sending is allowed. */
export function FilesPanel({ files, transfers, browse, onClose }: { files: Files; transfers: Transfer[]; browse: boolean; onClose: () => void }) {
  const [folder, setFolder] = useState<Folder>();
  const [places, setPlaces] = useState<Folder["places"]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [over, setOver] = useState(false);
  const pick = useRef<HTMLInputElement>(null);
  const latest = useRef(0);
  const toast = useToast();

  const open = useCallback(async (path: string) => {
    const mine = ++latest.current;
    setBusy(true);
    const answer = await files.list(path);
    if (mine !== latest.current) return;
    setBusy(false);
    if ("error" in answer) return setError(why(answer.error));
    setError("");
    setFolder(answer);
    if (answer.places.length) setPlaces(answer.places);
  }, [files]);
  useEffect(() => { if (browse) void open(""); }, [browse, open]);

  // A sent file is shown in its folder once it is there.
  const arrived = transfers.filter((t) => t.direction === "to" && t.state === "done").length;
  const here = folder?.path;
  useEffect(() => { if (arrived && browse && here) void open(here); }, [arrived]); // eslint-disable-line react-hooks/exhaustive-deps

  const send = (list: FileList | null) => {
    for (const file of Array.from(list ?? [])) files.send(file, browse ? folder?.path : undefined);
  };
  const drop = (e: DragEvent) => {
    e.preventDefault();
    setOver(false);
    // A folder looks like a file here, and cannot be read as one.
    const items = Array.from(e.dataTransfer.items);
    if (items.some((i) => i.webkitGetAsEntry?.()?.isDirectory)) toast("Folders cannot be sent. Send the files in them.");
    else send(e.dataTransfer.files);
  };
  const cannotSend = browse && !folder;

  return (
    <section className={`panel files${over ? " over" : ""}`} aria-label="Files"
      onDragOver={(e) => { if (!cannotSend && e.dataTransfer.types.includes("Files")) { e.preventDefault(); setOver(true); } }} onDragLeave={() => setOver(false)} onDrop={drop}>
      <div className="panel-head">
        <h2 className="grow">Files on that computer</h2>
        <input ref={pick} type="file" multiple hidden onChange={(e) => { send(e.target.files); e.target.value = ""; }} />
        <Button compact variant="primary" icon="plus" disabled={cannotSend} onClick={() => pick.current?.click()}>Send files{browse ? " here" : ""}</Button>
        <IconButton icon="close" label="Close files" onClick={onClose} />
      </div>
      {browse ? (
        <>
          <div className="filters">
            {places.map((p) => <Button key={p.path} compact onClick={() => void open(p.path)}>{p.name}</Button>)}
          </div>
          {error && <div className="panel-body"><div className="banner warning" role="alert"><Icon name="alert" /><span className="grow">{error}</span>
            <button type="button" className="link" onClick={() => void open(folder?.path ?? "")}>Try again</button></div></div>}
          {folder && (
            <>
              <div className="panel-body row files-path">
                <IconButton icon="up" label="Up one folder" disabled={folder.parent === undefined || busy} onClick={() => void open(folder.parent!)} />
                <span className="mono break grow"><bdi>{folder.path}</bdi></span>
                <IconButton icon="refresh" label="Look again" disabled={busy} onClick={() => void open(folder.path)} />
              </div>
              <div className="files-list" aria-busy={busy}>
                <table>
                  <thead><tr><th>Name</th><th>Size</th><th>Changed</th><th className="actions"><span className="sr-only">Actions</span></th></tr></thead>
                  <tbody>
                    {folder.entries.map((e) => (
                      <tr key={e.name}>
                        <td className="break">
                          {e.kind === "folder"
                            ? <button type="button" className="link plain" disabled={busy} onClick={() => void open(join(folder.path, e.name))}><Icon name="folder" size={16} /> <bdi>{e.name}</bdi></button>
                            : <span className={e.kind === "other" ? "muted" : ""}><Icon name="file" size={16} /> <bdi>{e.name}</bdi></span>}
                        </td>
                        <td className="num">{e.kind === "file" ? fileSize(e.size) : ""}</td>
                        <td className="num">{e.modified ? dateTime(new Date(e.modified * 1000).toISOString()) : ""}</td>
                        <td className="actions">{e.kind === "file" && <Button compact icon="download" aria-label={`Download ${e.name}`} onClick={() => files.fetch(join(folder.path, e.name), e.name, e.size)}>Download</Button>}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                {folder.entries.length === 0 && <p className="panel-body muted">This folder is empty.</p>}
                {folder.cut && <p className="panel-body muted">There is more in this folder than the {folder.entries.length} things that are shown.</p>}
              </div>
            </>
          )}
          {!folder && !error && <p className="panel-body muted" role="status">Looking…</p>}
        </>
      ) : <p className="panel-body muted">You may send files to that computer. They are saved in its folder for received files. You can also drop them here.</p>}
      {transfers.length > 0 && (
        <div className="panel-body stack-sm" aria-label="Transfers" role="group">
          {transfers.map((t) => (
            <div key={t.key} className="row transfer">
              <span className="grow break"><Icon name={t.direction === "from" ? "download" : "up"} size={16} /> <bdi>{t.name}</bdi></span>
              {t.state === "active" && <progress max={t.size || 1} value={t.done} aria-label={`${t.name}: ${fileSize(t.done)} of ${fileSize(t.size)}`} />}
              <span className={`small ${t.state === "failed" ? "bad" : "muted"}`}>
                {t.state === "active" ? `${fileSize(t.done)} of ${fileSize(t.size)}` : t.state === "waiting" ? "Waiting" : t.state === "cancelled" ? "Stopped"
                  : t.state === "failed" ? why(t.error) : t.direction === "from" ? "Saved by this browser" : "On that computer"}
              </span>
              {(t.state === "active" || t.state === "waiting") && <IconButton icon="close" label={`Stop ${t.name}`} onClick={() => files.cancel(t.key)} />}
            </div>
          ))}
          {transfers.some((t) => t.state !== "active" && t.state !== "waiting") && <div><button type="button" className="link" onClick={() => files.clear()}>Clear finished</button></div>}
        </div>
      )}
    </section>
  );
}

/** Hands a file to the browser's own downloads. */
export function saveHere(name: string, data: Blob) {
  const url = URL.createObjectURL(data);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  // The browser reads it a moment later.
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}
