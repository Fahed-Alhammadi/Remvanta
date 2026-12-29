import { api } from "../api";
import type { Overview, Page, Session } from "../api";
import { useLoad } from "../hooks";
import { Icon } from "../icons";
import { useSession } from "../session";
import { Badge, Button, Empty, Link, LoadError, PageHead, RouteBadge, SessionStateBadge, SkeletonRows, StaleNote } from "../ui";
import { AddDevice } from "./devices";
import { useState } from "react";

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** How the sessions of now go. Only what there is. */
export const ways = (s: Overview["sessions"]) => ([[s.direct, "direct"], [s.relay, "through the relay"], [s.server, "through the server"]] as const)
  .filter(([n]) => n > 0).map(([n, how]) => `${n} ${how}`).join(", ");

/** Compact Tahoe circular progress ring for Overview fleet status. */
function RingGauge({ value, total, color }: { value: number; total: number; color: string }) {
  const r = 21;
  const c = 2 * Math.PI * r;
  const ratio = total > 0 ? Math.max(0, Math.min(1, value / total)) : 0;
  return (
    <svg className="ring-gauge" width="54" height="54" viewBox="0 0 54 54" aria-hidden="true">
      <circle className="ring-track" cx="27" cy="27" r={r} />
      <circle className="ring-fill" cx="27" cy="27" r={r} stroke={color} strokeDasharray={c} strokeDashoffset={c * (1 - ratio)} transform="rotate(-90 27 27)" />
    </svg>
  );
}

export function OverviewPage() {
  const { user, info, isAdmin } = useSession();
  const [adding, setAdding] = useState(false);
  const overview = useLoad(() => api.get<Overview>("/overview"), [], 10000);
  const sessions = useLoad(() => api.get<Page<Session>>("/sessions?active=true&limit=10"), [], 10000);
  const seesDevices = user.role !== "auditor";
  const o = overview.data;

  const totalDevices = o ? o.devices.online + o.devices.busy + o.devices.offline + o.devices.needs_permission : 0;
  const reachableDevices = o ? o.devices.online + o.devices.busy : 0;

  const counts: { label: string; value: number; sub: string; icon: string; tone: string; ring?: { value: number; total: number; color: string }; to?: string }[] = o ? [
    { label: "Online", value: o.devices.online, sub: o.devices.busy ? `${plural(o.devices.busy, "more is", "more are")} in a session` : "Ready for a session", icon: "monitor", tone: "green", ring: { value: reachableDevices, total: totalDevices || 1, color: "var(--success-dot)" }, to: seesDevices ? "/devices?status=ONLINE" : undefined },
    { label: "Offline", value: o.devices.offline, sub: "Not connected to this server", icon: "clock", tone: "slate", to: seesDevices ? "/devices?status=OFFLINE" : undefined },
    { label: "Active sessions", value: o.sessions.active, sub: o.sessions.waiting ? `${plural(o.sessions.waiting, "request", "requests")} waiting for approval`
      : ways(o.sessions) || "Nobody is connected", icon: "activity", tone: "blue", to: "/sessions" },
    { label: "Needs attention", value: o.devices.needs_permission, sub: o.devices.needs_permission ? "Screen permission is missing" : "No permission problems", icon: "alert", tone: o.devices.needs_permission > 0 ? "amber" : "cyan", to: seesDevices ? "/devices?status=NEEDS_PERMISSION" : undefined },
  ] : [];

  return (
    <>
      <PageHead title="Overview" sub="Your computers and who is connected to them right now.">
        {isAdmin && <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>Add device</Button>}
      </PageHead>
      <StaleNote show={overview.stale || sessions.stale} retry={() => { overview.reload(); sessions.reload(); }} />
      {o && (
        <div className="triage-strip" role="status">
          {o.health && (
            <>
              <span className={`triage-item ${o.health.relay === "ok" ? "ok" : "warn"}`}>
                <Icon name={o.health.relay === "ok" ? "check" : "alert"} size={15} />{o.health.relay === "ok" ? "All server systems healthy" : "Relay not reachable"}
              </span>
              <span className="triage-sep" aria-hidden="true">·</span>
            </>
          )}
          <span className="triage-item num"><strong>{reachableDevices}/{totalDevices}</strong> computers online</span>
          {o.devices.needs_permission > 0 && (
            <>
              <span className="triage-sep" aria-hidden="true">·</span>
              {seesDevices ? <Link to="/devices?status=NEEDS_PERMISSION" className="triage-item warn">{plural(o.devices.needs_permission, "device needs", "devices need")} screen permission →</Link>
                : <span className="triage-item warn">{plural(o.devices.needs_permission, "device needs", "devices need")} screen permission</span>}
            </>
          )}
        </div>
      )}
      {overview.error && !o ? <div className="panel"><LoadError error={overview.error} retry={overview.reload} /></div> : (
        <div className="counts" aria-busy={overview.loading}>
          {o ? counts.map((c) => {
            const body = (
              <>
                <div className="count-head">
                  <span className="label">{c.label}</span>
                  <span className={`squircle sm ${c.tone}`}><Icon name={c.icon} size={15} /></span>
                </div>
                <div className="count-main">
                  {c.ring && <RingGauge value={c.ring.value} total={c.ring.total} color={c.ring.color} />}
                  <div className="grow">
                    <span className="value">{c.value}</span>
                    <div className="sub">{c.sub}</div>
                  </div>
                </div>
              </>
            );
            return c.to ? <Link key={c.label} to={c.to} className="panel count">{body}</Link> : <div key={c.label} className="panel count">{body}</div>;
          }) : [0, 1, 2, 3].map((i) => <div key={i} className="panel count" aria-hidden="true"><span className="skeleton w1" /><span className="value">&nbsp;</span><span className="skeleton w2" /></div>)}
        </div>
      )}
      <div className={o?.health ? "split" : undefined}>
        <section className="panel" aria-labelledby="active-sessions">
          <div className="panel-head"><h2 id="active-sessions" className="grow">Active sessions</h2><Link to="/sessions" className="link">All sessions</Link></div>
          {sessions.error && !sessions.data ? <LoadError error={sessions.error} retry={sessions.reload} /> : sessions.data?.items.length === 0 ? (
            <Empty icon="activity" title="No active sessions">A session appears here from the moment someone asks to connect.</Empty>
          ) : (
            <div className="table-wrap">
              <table className="cards">
                <thead><tr><th>Device</th><th>User</th><th>Route</th><th>State</th></tr></thead>
                <tbody>
                  {!sessions.data ? <SkeletonRows columns={4} rows={2} /> : sessions.data.items.map((s) => (
                    <tr key={s.id}>
                      <td><span className="primary-text">{s.device_name}</span></td>
                      <td data-label="User">{(s.user_display_name || s.user_name)}</td>
                      <td data-label="Route"><RouteBadge route={s.route} /></td>
                      <td data-label="State"><SessionStateBadge state={s.state} /></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </section>
        {o?.health && (
          <section className="panel" aria-labelledby="health">
            <div className="panel-head"><h2 id="health">Server health</h2></div>
            <ul className="health">
              <li><span className="squircle md blue"><Icon name="server" size={16} /></span><span className="grow"><h3>Server</h3><span className="muted small">Version {info.version}</span></span><Badge tone="success" icon="check">Working</Badge></li>
              <li><span className="squircle md purple"><Icon name="layers" size={16} /></span><span className="grow"><h3>Database</h3><span className="muted small">Answers requests</span></span><Badge tone="success" icon="check">Working</Badge></li>
              <li><span className="squircle md cyan"><Icon name="activity" size={16} /></span><span className="grow"><h3>Relay</h3><span className="muted small">For sessions that cannot connect directly</span></span>
                {o.health.relay === "ok" ? <Badge tone="success" icon="check">Working</Badge> : <Badge tone="danger" icon="failed">Not reachable</Badge>}</li>
            </ul>
          </section>
        )}
      </div>
      {adding && <AddDevice onClose={() => setAdding(false)} />}
    </>
  );
}
