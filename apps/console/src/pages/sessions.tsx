import { useState } from "react";
import { api, query } from "../api";
import type { Page, Session } from "../api";
import { endText } from "../endtext";
import { capabilityNames, capabilityOrder, dateTime, duration, rangeStart, reasonLabel } from "../format";
import { usePaged } from "../hooks";
import { useQueryState } from "../router";
import { useSession } from "../session";
import { Badge, Button, Confirm, CopyButton, Dialog, Empty, Link, LoadError, MoreRows, PageHead, RouteBadge, SessionStateBadge, SkeletonRows, StaleNote, routes, sessionStateNames, useToast } from "../ui";

const live = ["REQUESTED", "AWAITING_APPROVAL", "AUTHORIZED", "NEGOTIATING", "CONNECTED", "RECONNECTING"];
const ranges: [string, string][] = [["today", "Today"], ["7d", "Last 7 days"], ["30d", "Last 30 days"], ["", "All time"]];

export function Sessions() {
  const { user, isAdmin } = useSession();
  const toast = useToast();
  const [params, setParams] = useQueryState();
  const tab = params.get("tab") === "history" ? "history" : "active";
  const range = params.get("range") ?? (tab === "history" ? "7d" : "");
  const state = params.get("state") ?? "";
  const route = params.get("route") ?? "";
  const device = params.get("device") ?? "";
  const [detail, setDetail] = useState<Session>();
  const [ending, setEnding] = useState<Session>();

  const list = usePaged((cursor) => api.get<Page<Session>>("/sessions" + query(tab === "active"
    ? { active: true, limit: 25, cursor }
    : { active: false, from: rangeStart(range), state, route, device_id: device, limit: 25, cursor })), [tab, range, state, route, device], tab === "active" ? 5000 : 0);
  const canEnd = (s: Session) => live.includes(s.state) && (isAdmin || s.user_id === user.id);
  const filtered = tab === "history" && !!(state || route || device || range !== "7d");
  const columns = tab === "active" ? 7 : 6;

  return (
    <>
      <PageHead title="Sessions" sub={user.role === "technician" || user.role === "viewer" ? "Your own sessions." : "Every session with a device of this server."} />
      <StaleNote show={list.stale} retry={list.reload} />
      <div className="panel">
        <div className="tabs" role="tablist" aria-label="Sessions">
          <button type="button" role="tab" aria-selected={tab === "active"} onClick={() => setParams({ tab: "", state: "", route: "", range: "", device: "" })}>Active</button>
          <button type="button" role="tab" aria-selected={tab === "history"} onClick={() => setParams({ tab: "history" })}>History</button>
        </div>
        {tab === "history" && (
          <div className="filters">
            <select className="select auto" aria-label="Time range" value={range} onChange={(e) => setParams({ range: e.target.value || "all" })}>
              {ranges.map(([v, label]) => <option key={label} value={v || "all"}>{label}</option>)}
            </select>
            <select className="select auto" aria-label="State" value={state} onChange={(e) => setParams({ state: e.target.value })}>
              <option value="">All states</option>
              {sessionStateNames.filter(([v]) => !live.includes(v)).map(([v, label]) => <option key={v} value={v}>{label}</option>)}
            </select>
            <select className="select auto" aria-label="Route" value={route} onChange={(e) => setParams({ route: e.target.value })}>
              <option value="">All routes</option>{(["direct", "relay", "server"] as const).map((r) => <option key={r} value={r}>{routes[r][0]}</option>)}
            </select>
            {device && <Badge>One device only</Badge>}
            {filtered && <button type="button" className="link" onClick={() => setParams({ state: "", route: "", range: "", device: "" })}>Clear filters</button>}
          </div>
        )}
        {list.error && !list.items ? <LoadError error={list.error} retry={list.reload} /> : list.items?.length === 0 ? (
          tab === "active" ? <Empty icon="activity" title="No active sessions">A session appears here from the moment someone asks to connect.</Empty>
            : filtered ? <Empty icon="search" title="No matching sessions" action={<Button onClick={() => setParams({ state: "", route: "", range: "", device: "" })}>Clear filters</Button>} />
            : <Empty icon="clock" title="No sessions yet">Finished sessions from the last 7 days are listed here.</Empty>
        ) : (
          <div className="table-wrap">
            <table className="cards" aria-busy={list.loading}>
              <thead><tr><th>Device</th><th>User</th><th>Started</th><th>Duration</th><th>Route</th><th>State</th>{tab === "active" && <th className="actions"><span className="sr-only">Actions</span></th>}</tr></thead>
              <tbody>
                {!list.items ? <SkeletonRows columns={columns} /> : list.items.map((s) => (
                  <tr key={s.id}>
                    <td><button type="button" className="link plain primary-text" onClick={() => setDetail(s)}>{s.device_name}</button></td>
                    <td data-label="User">{(s.user_display_name || s.user_name)}</td>
                    <td data-label="Started" className="num">{dateTime(s.created_at)}</td>
                    <td data-label="Duration" className="num">{duration(s.connected_at, s.ended_at) || "Not connected"}</td>
                    <td data-label="Route"><RouteBadge route={s.route} /></td>
                    <td data-label="State"><div className="chips"><SessionStateBadge state={s.state} />{s.unattended && <Badge tone="warning" title="Nobody at the device answered. Its own switch and the policy allowed it.">Unattended</Badge>}</div></td>
                    {tab === "active" && <td className="actions">{canEnd(s) && <Button compact variant="danger-quiet" icon="stop" onClick={() => setEnding(s)}>End</Button>}</td>}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <MoreRows list={list} />
      </div>
      {detail && <SessionDetail session={detail} onClose={() => setDetail(undefined)} showAudit={isAdmin || user.role === "auditor"} />}
      {ending && (
        <Confirm title="End session" action="End session" danger onClose={() => setEnding(undefined)}
          onConfirm={async () => { await api.post(`/sessions/${ending.id}/end`); list.reload(); toast("Session ended"); }}>
          End the session between <strong>{(ending.user_display_name || ending.user_name)}</strong> and <strong>{ending.device_name}</strong>? Both sides stop at once.
        </Confirm>
      )}
    </>
  );
}

function Caps({ list }: { list: string[] }) {
  if (!list.length) return <span className="muted">None</span>;
  return <div className="chips">{capabilityOrder.filter((c) => list.includes(c)).map((c) => <Badge key={c}>{capabilityNames[c]}</Badge>)}</div>;
}

function SessionDetail({ session: s, onClose, showAudit }: { session: Session; onClose: () => void; showAudit: boolean }) {
  return (
    <Dialog size="wide" title="Session details" onClose={onClose} footer={<Button variant="primary" onClick={onClose}>Close</Button>}>
      <dl className="facts">
        <dt>State</dt><dd><SessionStateBadge state={s.state} />{s.end_reason && <span className="muted">{reasonLabel(s.end_reason)}</span>}</dd>
        {s.end_detail && <><dt>Why</dt><dd>{endText(s.end_reason, s.end_detail)}</dd></>}
        <dt>User</dt><dd>{(s.user_display_name || s.user_name)}</dd>
        <dt>Device</dt><dd><Link to={`/devices/${s.device_id}`} className="link">{s.device_name}</Link></dd>
        <dt>Connected from</dt><dd>{s.controller_device_name}{s.controller_platform === "browser" && <Badge>Web browser, view only</Badge>}</dd>
        <dt>Asked for</dt><dd><Caps list={s.requested_capabilities} /></dd>
        <dt>Approved</dt><dd><Caps list={s.granted_capabilities} /></dd>
        <dt>Route</dt><dd><RouteBadge route={s.route} /></dd>
        <dt>Requested</dt><dd className="num">{dateTime(s.created_at)}</dd>
        <dt>Approved at</dt><dd className="num">{dateTime(s.authorized_at) || "Not approved"}</dd>
        <dt>Connected at</dt><dd className="num">{dateTime(s.connected_at) || "Not connected"}</dd>
        <dt>Ended</dt><dd className="num">{dateTime(s.ended_at) || "Still open"}</dd>
        <dt>Duration</dt><dd className="num">{duration(s.connected_at, s.ended_at) || "Not connected"}</dd>
        <dt>Session ID</dt><dd><span className="mono">{s.id}</span><CopyButton value={s.id} label="Copy session ID" /></dd>
      </dl>
      <p className="muted small">Remvanta keeps these facts about a session. It never records the screen, keys, clipboard or files.{showAudit && " The audit log has every step."}</p>
    </Dialog>
  );
}
