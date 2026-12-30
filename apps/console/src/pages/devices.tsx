import { useEffect, useState } from "react";
import { api, query } from "../api";
import type { Device, Group, Page } from "../api";
import { browserReach, downloads, platformNames, relativeTime, showsScreens, suggestedDownload } from "../format";
import { ConnectLink } from "../sessionwindow";
import { useDebounced, useLoad, usePaged } from "../hooks";
import type { Loaded } from "../hooks";
import { Icon } from "../icons";
import { useQueryState } from "../router";
import { useSession } from "../session";
import { Button, CopyButton, DeviceStatusBadge, Dialog, Empty, FormError, Link, LoadError, MoreRows, PageHead, SearchField, SkeletonRows, StaleNote, deviceStatusNames } from "../ui";
import { AllowFullControl, lackingPolicies } from "./fullcontrol";
import { JoinCard, JoinsOff, useJoins } from "./joins";
import { useReadiness } from "./readiness";
import type { Checked } from "./readiness";

export function Devices() {
  const { isAdmin, simple, user } = useSession();
  const [params, setParams] = useQueryState();
  const [search, setSearch] = useState(params.get("q") ?? "");
  const q = useDebounced(search);
  // A bookmark may name a status that is gone. The server would refuse it.
  const status = deviceStatusNames.find(([v]) => v === params.get("status"))?.[0] ?? "";
  const group = params.get("group") ?? "";
  const [adding, setAdding] = useState(false);
  const cannotReach = browserReach(window.isSecureContext, showsScreens());
  useEffect(() => {
    if (q !== (params.get("q") ?? "")) setParams({ q });
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [q]);

  // Only owners and admins may list groups; other roles see devices without the group column.
  const groups = useLoad(() => (isAdmin ? api.all<Group>("/groups") : Promise.resolve([] as Group[])), [isAdmin]);
  const groupName = new Map((groups.data ?? []).map((g) => [g.id, g.name]));
  const list = usePaged((cursor) => api.get<Page<Device>>("/devices" + query({ q, status, group_id: group, limit: 25, cursor })), [q, status, group], 10000);
  const readiness = useReadiness(30000);
  // Not while the window for adding is open: it shows them itself, and this list starts afresh after it.
  const joins = useJoins(isAdmin && !adding, 5000);
  const filtered = !!(q || status || group);
  const clear = () => { setSearch(""); setParams({ q: "", status: "", group: "" }); };
  const groupsShown = isAdmin && !simple;
  const columns = groupsShown ? 5 : 4;

  return (
    <>
      <PageHead title="Devices" sub="Computers you can reach through this server.">
        {isAdmin && <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>Add device</Button>}
      </PageHead>
      <StaleNote show={list.stale || readiness.stale} retry={() => { list.reload(); readiness.reload(); }} />
      {cannotReach && user.role !== "auditor" && <div className="banner warning" role="note">{cannotReach}</div>}
      {joins.data?.items.map((r) => <JoinCard key={r.id} request={r} groups={groups.data ?? []} onDone={() => { joins.reload(); list.reload(); readiness.reload(); }} />)}
      <div className="advisories">
        {isAdmin && <ReadyLine readiness={readiness} />}
        <AllowFullControl policies={lackingPolicies(readiness.data ?? [])} reload={readiness.reload} />
      </div>
      <div className="panel">
        <div className="filters">
          <SearchField value={search} onChange={setSearch} label="Search device name" />
          {groupsShown && (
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
              <thead><tr><th>Device</th>{groupsShown && <th>Group</th>}<th>Status</th><th>Last seen</th><th className="actions"><span className="sr-only">Open</span></th></tr></thead>
              <tbody>
                {!list.items ? <SkeletonRows columns={columns} /> : list.items.map((d) => (
                  <tr key={d.id}>
                    <td>
                      <div className="cell-main">
                        <span className={`tile os-${d.platform}`}>
                          <Icon name={d.platform === "macos" ? "apple" : d.platform === "windows" ? "windows" : d.platform === "linux" ? "linux" : "monitor"} />
                          <span className={`tile-dot${d.status === "ONLINE" ? " online" : d.status !== "OFFLINE" ? " busy" : ""}`} aria-hidden="true" />
                        </span>
                        <div className="grow">
                          <Link to={`/devices/${d.id}`} className="link plain primary-text">{d.name}</Link>
                          <div className="muted small">{platformNames[d.platform]}{d.os_version ? ` ${d.os_version}` : ""}</div>
                          {user.role !== "auditor" && <div className="muted small">{asked(d)}</div>}
                        </div>
                      </div>
                    </td>
                    {groupsShown && <td data-label="Group">{groupName.get(d.group_id) ?? ""}</td>}
                    <td data-label="Status"><DeviceStatusBadge status={d.status} /></td>
                    <td data-label="Last seen" className="num">{d.status === "OFFLINE" ? relativeTime(d.last_seen_at) : "Just now"}</td>
                    <td className="actions">
                      <span className="row end">
                        {user.role !== "auditor" && d.status !== "OFFLINE" && !cannotReach && (
                          <ConnectLink id={d.id} className="button primary compact">{user.role !== "viewer" && d.control_from_browser ? "Connect" : "Watch"}</ConnectLink>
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

/** Whether someone at the computer is asked before a connection, in a few words. */
export function asked(d: Device): string {
  return d.unattended_allowed && d.unattended_enabled ? "Nobody is asked" : "Someone there is asked";
}

/** Adds a computer: install the app there, type this server's address into it, and accept it here. */
export function AddDevice({ onClose }: { onClose: () => void }) {
  const { info } = useSession();
  const groups = useLoad(() => api.all<Group>("/groups"), []);
  const joins = useJoins(true, 2000, true);
  const suggested = suggestedDownload(navigator.userAgent);
  // The address the server is known by, which may be another than the one this browser uses.
  const address = joins.data?.address || window.location.origin;
  const onlyHere = /^https?:\/\/(localhost|127\.|\[::1\])/.test(address);
  return (
    <Dialog title="Add device" size="wide" onClose={onClose} footer={<Button onClick={onClose}>Close</Button>}>
      <FormError error={groups.error ?? (joins.data ? undefined : joins.error)} />
      <div className="stack-sm">
        <h3>1. Install Remvanta on that computer</h3>
        <div className="row-wrap">
          {downloads(info.app_version).map((d) => (
            <a key={d.system} className={`button ${d.system === suggested ? "primary" : "secondary"} compact`} href={d.href} target="_blank" rel="noreferrer">
              <Icon name="download" />{d.label}
            </a>
          ))}
        </div>
        {suggested && <p className="muted small">This browser runs on {downloads(info.app_version).find((d) => d.system === suggested)!.label.split(" (")[0]}, so that download is marked.</p>}
      </div>
      <div className="stack-sm">
        <h3>2. Type this address there</h3>
        <div className="secret"><span className="value long grow" data-testid="server-address">{address}</span><CopyButton value={address} label="Copy address" /></div>
        {onlyHere && <p className="muted small">Other computers cannot use this address: it means "this computer". Open this page by the server's real address.</p>}
      </div>
      <div className="stack-sm">
        <h3>3. Accept it here</h3>
        {joins.data?.allowed === false && <JoinsOff onChanged={joins.reload} />}
        {joins.data?.items.map((r) => <JoinCard key={r.id} request={r} groups={groups.data ?? []} onDone={(added) => { joins.reload(); if (added) onClose(); }} />)}
        {joins.data?.allowed !== false && !joins.data?.items.length && <p className="muted" role="status">Waiting for the computer to ask. It shows up here by itself.</p>}
      </div>
    </Dialog>
  );
}
