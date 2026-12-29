import { useCallback, useEffect, useRef, useState } from "react";
import { crumbs } from "../crumbs";
import { dateTime, fileSize } from "../format";
import { Icon } from "../icons";
import { Button, IconButton, useToast } from "../ui";
import { picked } from "../viewer/dropped";
import { MOST, join } from "../viewer/files";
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
  cut: "The connection was interrupted. Try again.",
  stopped: "That computer stopped it.",
};
export const why = (code: string) => errors[code] ?? "It did not work.";
export const TOO_MANY = `This is empty, or more than ${MOST.toLocaleString("en")} files. Send it in parts, or as one zip file.`;

/** The files of the computer in a session: look, fetch, send. `browse`: more than sending is allowed. `onFolder`: which one is open. */
export function FilesPanel({ files, transfers, browse, onClose, onFolder }: {
  files: Files; transfers: Transfer[]; browse: boolean; onClose: () => void; onFolder?: (path: string | undefined) => void;
}) {
  const [folder, setFolder] = useState<Folder>();
  const [places, setPlaces] = useState<Folder["places"]>([]);
  const [makes, setMakes] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const pick = useRef<HTMLInputElement>(null);
  const pickFolder = useRef<HTMLInputElement>(null);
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
    if (answer.places.length) { setPlaces(answer.places); setMakes(answer.makes === true); }
  }, [files]);
  useEffect(() => { if (browse) void open(""); }, [browse, open]);
  // What is dropped on the screen goes to the folder that is open here.
  useEffect(() => { onFolder?.(folder?.path); return () => onFolder?.(undefined); }, [folder?.path]); // eslint-disable-line react-hooks/exhaustive-deps

  // A sent file is shown in its folder once it is there.
  const arrived = transfers.filter((t) => t.direction === "to" && t.state === "done").length;
  const here = folder?.path;
  useEffect(() => { if (arrived && browse && here) void open(here); }, [arrived]); // eslint-disable-line react-hooks/exhaustive-deps

  const send = (list: FileList | null) => {
    if (list && list.length > MOST) toast(TOO_MANY);
    else if (list) files.sendAll(Array.from(list), browse ? folder?.path : undefined);
  };
  const sendFolder = (list: FileList | null) => {
    if (!list?.length || !folder) return;
    const tree = picked(Array.from(list));
    if (tree) files.sendFolder(tree, folder.path);
    else toast(TOO_MANY);
  };
  const cannotSend = browse && !folder;

  return (
    <section className="panel files" aria-label="Files">
      <div className="panel-head">
        <h2 className="grow">Files</h2>
        <input ref={pick} type="file" multiple hidden onChange={(e) => { send(e.target.files); e.target.value = ""; }} />
        <input ref={pickFolder} type="file" hidden data-folder onChange={(e) => { sendFolder(e.target.files); e.target.value = ""; }} {...{ webkitdirectory: "" }} />
        <Button compact icon="plus" disabled={cannotSend} onClick={() => pick.current?.click()}>Send files</Button>
        {browse && makes && <Button compact icon="folder" disabled={cannotSend} onClick={() => pickFolder.current?.click()}>Send a folder</Button>}
        <IconButton icon="close" label="Close files" onClick={onClose} />
      </div>
      {browse ? (
        <>
          <div className="files-places">
            {places.map((p) => <Button key={p.path} compact className={folder?.path === p.path ? "active" : undefined} onClick={() => void open(p.path)}>{p.name}</Button>)}
          </div>
          {error && <div className="panel-body"><div className="banner warning" role="alert"><Icon name="alert" /><span className="grow">{error}</span>
            <button type="button" className="link" onClick={() => void open(folder?.path ?? "")}>Try again</button></div></div>}
          {folder && (
            <>
              <div className="panel-body row files-path">
                <IconButton icon="up" label="Up one folder" disabled={folder.parent === undefined || busy} onClick={() => void open(folder.parent!)} />
                <nav className="files-crumbs grow" aria-label="Folder path">
                  {crumbs(folder.path).map((crumb, idx, arr) => (
                    <span key={crumb.path} className="files-step">
                      {idx > 0 && arr[idx - 1]!.label !== "/" && <span className="files-sep" aria-hidden="true">/</span>}
                      <button type="button" className={`files-crumb${idx === arr.length - 1 ? " current" : ""}`} disabled={busy || idx === arr.length - 1}
                        title={crumb.path} onClick={() => void open(crumb.path)}><bdi>{crumb.label}</bdi></button>
                    </span>
                  ))}
                </nav>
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
                            ? <button type="button" className="link plain folder-link" disabled={busy} onClick={() => void open(join(folder.path, e.name))}><Icon name="folder" size={16} /><bdi>{e.name}</bdi></button>
                            : <span className={`file-item${e.kind === "other" ? " muted" : ""}`}><Icon name="file" size={16} /><bdi>{e.name}</bdi></span>}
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
      ) : <p className="panel-body muted">You may send files to that computer. They are saved in its folder for received files. You can also drop them on the screen.</p>}
      <Transfers files={files} transfers={transfers} />
    </section>
  );
}

/** What became of one: a folder says how far its files are. */
function state(t: Transfer): string {
  if (t.files) {
    const { all, there, bad } = t.files;
    if (t.state === "active") return `${there + bad} of ${all} files`;
    if (t.state === "cancelled") return `Stopped. ${there} of ${all} files are there`;
    if (t.state === "failed") return bad && t.files.all > bad ? `${bad} of ${all} files are missing. ${why(t.error)}` : why(t.error);
    return all === 1 ? "Its file is there" : `All ${all} files are there`;
  }
  return t.state === "active" ? `${fileSize(t.done)} of ${fileSize(t.size)}` : t.state === "waiting" ? "Waiting" : t.state === "cancelled" ? "Stopped"
    : t.state === "failed" ? why(t.error) : t.direction === "from" ? "Saved by this browser" : "On that computer";
}

/** Everything that moves or has moved, newest last. */
export function Transfers({ files, transfers }: { files: Files; transfers: Transfer[] }) {
  if (!transfers.length) return null;
  return (
    <div className="panel-body stack-sm transfers" aria-label="Transfers" role="group">
      {transfers.map((t) => (
        <div key={t.key} className="row transfer">
          <span className="grow break"><Icon name={t.files ? "folder" : t.direction === "from" ? "download" : "up"} size={16} /> <bdi>{t.name}</bdi></span>
          {t.state === "active" && <progress max={t.size || 1} value={t.done} aria-label={`${t.name}: ${fileSize(t.done)} of ${fileSize(t.size)}`} />}
          <span className={`small ${t.state === "failed" ? "bad" : "muted"}`}>{state(t)}</span>
          {(t.state === "active" || t.state === "waiting") && <IconButton icon="close" label={`Stop ${t.name}`} onClick={() => files.cancel(t.key)} />}
        </div>
      ))}
      {transfers.some((t) => t.state !== "active" && t.state !== "waiting") && <div><button type="button" className="link" onClick={() => files.clear()}>Clear finished</button></div>}
    </div>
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
