import { useEffect, useRef, useState } from "react";
import { api, query } from "../api";
import type { ApiError, Device, Enrollment, Group, Page } from "../api";
import { browserReach, connectionNames, downloads, platformNames, relativeTime, suggestedDownload } from "../format";
import { useDebounced, useLoad, usePaged } from "../hooks";
import type { Loaded } from "../hooks";
import { Icon } from "../icons";
import { navigate, useQueryState } from "../router";
import { useSession } from "../session";
import { Button, CopyButton, DeviceStatusBadge, Dialog, Empty, Field, FormError, Link, LoadError, MoreRows, PageHead, SearchField, Segmented, SkeletonRows, StaleNote, deviceStatusNames, useAction, useToast } from "../ui";
import { GatewayFields, gatewayBody, gatewayValues, portValid } from "./gatewayform";
import { useReadiness } from "./readiness";
import type { Checked } from "./readiness";

export function Devices() {
  const { isAdmin, user } = useSession();
  const [params, setParams] = useQueryState();
  const [search, setSearch] = useState(params.get("q") ?? "");
  const q = useDebounced(search);
  const status = params.get("status") ?? "";
  const group = params.get("group") ?? "";
  const [adding, setAdding] = useState(false);
  const cannotReach = browserReach(window.isSecureContext, typeof RTCPeerConnection !== "undefined");
  useEffect(() => {
    if (q !== (params.get("q") ?? "")) setParams({ q });
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [q]);

  // Only owners and admins may list groups; other roles see devices without the group column.
  const groups = useLoad(() => (isAdmin ? api.all<Group>("/groups") : Promise.resolve([] as Group[])), [isAdmin]);
  const groupName = new Map((groups.data ?? []).map((g) => [g.id, g.name]));
  const list = usePaged((cursor) => api.get<Page<Device>>("/devices" + query({ q, status, group_id: group, limit: 25, cursor })), [q, status, group], 10000);
  const readiness = useReadiness(30000);
  const filtered = !!(q || status || group);
  const clear = () => { setSearch(""); setParams({ q: "", status: "", group: "" }); };
  const columns = isAdmin ? 5 : 4;

  return (
    <>
      <PageHead title="Devices" sub="Computers you can reach through this server.">
        {isAdmin && <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>Add device</Button>}
      </PageHead>
      <StaleNote show={list.stale || readiness.stale} retry={() => { list.reload(); readiness.reload(); }} />
      {cannotReach && user.role !== "auditor" && <div className="banner warning" role="note">{cannotReach}</div>}
      {isAdmin && <ReadyLine readiness={readiness} />}
      <div className="panel">
        <div className="filters">
          <SearchField value={search} onChange={setSearch} label="Search device name" />
          {isAdmin && (
            <select className="select auto" aria-label="Group" value={group} onChange={(e) => setParams({ group: e.target.value })}>
              <option value="">All groups</option>
              {(groups.data ?? []).map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
            </select>
          )}
          <select className="select auto" aria-label="Status" value={status} onChange={(e) => setParams({ status: e.target.value })}>
            <option value="">All statuses</option>
            {deviceStatusNames.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
          </select>
        </div>
        {list.error && !list.items ? <LoadError error={list.error} retry={list.reload} /> : list.items?.length === 0 ? (
          filtered ? <Empty icon="search" title="No matching devices" action={<Button onClick={clear}>Clear filters</Button>} />
            : isAdmin ? <Empty icon="monitor" title="No devices yet" action={<Button variant="primary" icon="plus" onClick={() => setAdding(true)}>Add device</Button>}>Add a computer to reach it from anywhere.</Empty>
            : <Empty icon="monitor" title="No devices yet">Ask an owner or admin to add you to a group of devices.</Empty>
        ) : (
          <div className="table-wrap">
            <table className="cards" aria-busy={list.loading}>
              <thead><tr><th>Device</th>{isAdmin && <th>Group</th>}<th>Status</th><th>Last seen</th><th className="actions"><span className="sr-only">Open</span></th></tr></thead>
              <tbody>
                {!list.items ? <SkeletonRows columns={columns} /> : list.items.map((d) => (
                  <tr key={d.id}>
                    <td>
                      <div className="cell-main">
                        <span className="tile"><Icon name={d.platform === "macos" ? "laptop" : "monitor"} /></span>
                        <div className="grow">
                          <Link to={`/devices/${d.id}`} className="link plain primary-text">{d.name}</Link>
                          <div className="muted small">{d.gateway ? `${connectionNames[d.connection]} to ${d.gateway.host}` : `${platformNames[d.platform]}${d.os_version ? ` ${d.os_version}` : ""}`}</div>
                          {user.role !== "auditor" && <div className="muted small">{d.app_only ? "App only: nobody connects to it" : asked(d)}</div>}
                        </div>
                      </div>
                    </td>
                    {isAdmin && <td data-label="Group">{groupName.get(d.group_id) ?? ""}</td>}
                    <td data-label="Status"><DeviceStatusBadge status={d.status} /></td>
                    <td data-label="Last seen" className="num">{d.gateway ? <span className="muted">Not reported</span> : d.status === "OFFLINE" ? relativeTime(d.last_seen_at) : "Just now"}</td>
                    <td className="actions">
                      <span className="row end">
                        {d.gateway && user.role !== "auditor" && <Link to={`/devices/${d.id}/connect`} className="button primary compact">Connect</Link>}
                        {!d.gateway && !d.app_only && user.role !== "auditor" && d.status !== "OFFLINE" && !cannotReach && (
                          <Link to={`/devices/${d.id}/connect`} className="button primary compact">{user.role !== "viewer" && d.control_from_browser ? "Connect" : "Watch"}</Link>
                        )}
                        <Link to={`/devices/${d.id}`} className="button secondary compact">Details</Link>
                      </span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <MoreRows list={list} />
      </div>
      {adding && <AddDevice onClose={() => { setAdding(false); list.reload(); readiness.reload(); }} />}
    </>
  );
}

/** Above the list: whether every computer can be reached with nobody there. It keeps its place while it is being worked out, so the rows below do not jump. */
function ReadyLine({ readiness }: { readiness: Loaded<Checked[]> }) {
  const all = readiness.data;
  if (all?.length === 0) return null;
  const lacking = all?.filter((c) => c.missing.length > 0).length ?? 0;
  return (
    <div className="banner info" role="note" aria-busy={!all && !readiness.error}>
      <Icon name={all && !lacking ? "check" : "info"} />
      <span className="grow">{!all ? (readiness.error ? "Could not check which computers are ready to be reached with nobody there." : "Checking which computers are ready…")
        : lacking === 0 ? "All computers are ready to be reached with nobody there."
        : `${lacking} of ${all.length} ${all.length === 1 ? "computer is" : "computers are"} not ready to be reached with nobody there.`}</span>
      {!all ? readiness.error && <button type="button" className="link" onClick={readiness.reload}>Try again</button>
        : <Link to="/readiness" className="link">{lacking ? "See what is missing" : "Details"}</Link>}
    </div>
  );
}

type Kind = "app" | "gateway";
const kinds: [Kind, string][] = [["app", "Install the Remvanta app"], ["gateway", "By RDP or VNC"]];

/**
 * Adds a computer that runs nothing of ours: the server reaches it by RDP or VNC. It asks
 * for the address and, if it is to be stored, the sign-in.
 */
function AddGateway({ groups, groupsError, onKind, onClose }: { groups: Group[]; groupsError: ApiError | undefined; onKind: (k: Kind) => void; onClose: () => void }) {
  const [name, setName] = useState("");
  const [group, setGroup] = useState("");
  const [values, setValues] = useState(gatewayValues);
  const { busy, error, run } = useAction();
  const toast = useToast();
  useEffect(() => {
    if (!group && groups[0]) setGroup(groups[0].id);
  }, [groups, group]);
  const add = () => run(async () => {
    const stored = values.signIn === "store";
    const made = await api.post<Device>("/devices", {
      name: name.trim(), group_id: group, connection: values.connection, ...gatewayBody(values),
      ...(stored ? { username: values.username.trim(), password: values.password } : {}),
    });
    toast(`${made.name} added`);
    onClose();
    navigate(`/devices/${made.id}`);
  });
  const ready = !!name.trim() && !!group && !!values.host.trim() && portValid(values) && (values.signIn !== "store" || !!values.password);
  return (
    <Dialog title="Add device" size="wide" onClose={onClose} onSubmit={() => void add()} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={!ready}>Add computer</Button></>
    }>
      <div><Segmented label="How the computer is reached" value="gateway" options={kinds} onChange={onKind} /></div>
      <p className="muted">
        Nothing is installed on that computer. Your server connects to it with Remote Desktop (RDP) or VNC and shows it in the browser.
        Nobody there is asked first: who may connect is decided by its group, and each person needs two-step sign-in.
      </p>
      <FormError error={error ?? groupsError} />
      <div className="cap-grid">
        <Field label="Name" error={error?.fields.name}>
          <input className="input" value={name} onChange={(e) => setName(e.target.value)} maxLength={128} required data-autofocus />
        </Field>
        <Field label="Group" error={error?.fields.group_id}>
          <select className="select" value={group} onChange={(e) => setGroup(e.target.value)} required>
            {groups.map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
          </select>
        </Field>
      </div>
      <Field label="Type" error={error?.fields.connection}>
        <select className="select" value={values.connection} onChange={(e) => setValues({ ...values, connection: e.target.value as "rdp" | "vnc" })}>
          <option value="rdp">RDP: Windows Remote Desktop, or xrdp on Linux</option>
          <option value="vnc">VNC: a VNC server, or Screen Sharing on a Mac</option>
        </select>
      </Field>
      <GatewayFields values={values} onChange={setValues} error={error} />
    </Dialog>
  );
}

/**
 * Adds a computer. With the Remvanta app: makes a one-time enrollment code that the person
 * types into the app on that computer. By RDP or VNC: see AddGateway.
 */
/** Whether someone at the computer is asked before a connection, in a few words. */
export function asked(d: Device): string {
  return d.gateway || (d.unattended_allowed && d.unattended_enabled) ? "Nobody is asked" : "Someone there is asked";
}

export function AddDevice({ onClose }: { onClose: () => void }) {
  const { info } = useSession();
  const toast = useToast();
  const groups = useLoad(() => api.all<Group>("/groups"), []);
  const [kind, setKind] = useState<Kind>("app");
  const [group, setGroup] = useState("");
  const [made, setMade] = useState<Enrollment>();
  const [now, setNow] = useState(Date.now());
  // The computers the group had when the line was made: one more means the line was used.
  const known = useRef<Set<string>>(new Set());
  const { busy, error, run } = useAction();
  useEffect(() => {
    if (!group && groups.data?.[0]) setGroup(groups.data[0].id);
  }, [groups.data, group]);
  useEffect(() => {
    if (!made) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [made]);
  const inGroup = () => api.all<Device>("/devices" + query({ group_id: group }));
  const create = () => run(async () => {
    known.current = new Set((await inGroup()).map((d) => d.id));
    setMade(await api.post<Enrollment>("/enrollments", { group_id: group }));
    setNow(Date.now());
  });
  // While the line is shown, look for the computer it adds, and close when it is there.
  useEffect(() => {
    if (!made) return;
    let over = false;
    const timer = window.setInterval(() => {
      void inGroup().then((list) => {
        const added = list.find((d) => !known.current.has(d.id));
        if (!added || over) return;
        over = true;
        toast(`${added.name} was added`);
        onClose();
      }, () => {});
    }, 3000);
    return () => { over = true; window.clearInterval(timer); };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [made]);

  if (kind === "gateway") return <AddGateway groups={groups.data ?? []} groupsError={groups.error} onKind={setKind} onClose={onClose} />;
  const left = made ? Math.max(0, Math.round((new Date(made.expires_at).getTime() - now) / 1000)) : 0;
  const suggested = suggestedDownload(navigator.userAgent);
  const line = made?.join_line ?? "";
  return (
    <Dialog title="Add device" size="wide" onClose={onClose} onSubmit={() => { if (!made) void create(); }} footer={
      made ? <Button variant="primary" onClick={onClose}>Done</Button>
        : <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={!group}>Show the line</Button></>
    }>
      <div><Segmented label="How the computer is reached" value="app" options={kinds} onChange={setKind} /></div>
      <FormError error={error ?? groups.error} />
      <div className="stack-sm">
        <h3>1. Install Remvanta on that computer</h3>
        <div className="row-wrap">
          {downloads(info.version).map((d) => (
            <a key={d.system} className={`button ${d.system === suggested ? "primary" : "secondary"} compact`} href={d.href} target="_blank" rel="noreferrer">
              <Icon name="download" />{d.label}
            </a>
          ))}
        </div>
        {suggested && <p className="muted small">This browser runs on {downloads(info.version).find((d) => d.system === suggested)!.label.split(" (")[0]}, so that download is marked.</p>}
      </div>
      <div className="stack-sm">
        <h3>2. Choose its group</h3>
        <Field label="Group" hint="Everyone in this group can connect to the computer, with nobody there being asked when the group's policy allows that.">
          <select className="select" value={group} onChange={(e) => { setGroup(e.target.value); setMade(undefined); }} required>
            {(groups.data ?? []).map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
          </select>
        </Field>
      </div>
      <div className="stack-sm">
        <h3>3. Paste this line into the app</h3>
        {!made ? <p className="muted">The line holds this server's address and a code that works once.</p> : left === 0 ? (
          <>
            <div className="banner warning" role="alert"><Icon name="clock" /><span>The line expired. It can no longer be used.</span></div>
            <div><Button busy={busy} onClick={() => void create()}>Show a new line</Button></div>
          </>
        ) : (
          <>
            <div className="secret"><span className="value long grow" data-testid="join-line">{line}</span><CopyButton value={line} label="Copy line" /></div>
            <p className="muted" role="timer">Works once. Expires in <span className="num">{Math.floor(left / 60)}:{String(left % 60).padStart(2, "0")}</span>. This window closes by itself when the computer is added.</p>
          </>
        )}
      </div>
    </Dialog>
  );
}
