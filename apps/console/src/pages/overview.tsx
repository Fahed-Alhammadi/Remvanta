import { api } from "../api";
import type { Overview, Page, Session } from "../api";
import { useLoad } from "../hooks";
import { Icon } from "../icons";
import { useSession } from "../session";
import { Badge, Button, Empty, Link, LoadError, PageHead, RouteBadge, SessionStateBadge, SkeletonRows, StaleNote } from "../ui";
import { AddDevice } from "./devices";
import { useState } from "react";

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function OverviewPage() {
  const { user, info, isAdmin } = useSession();
  const [adding, setAdding] = useState(false);
  const overview = useLoad(() => api.get<Overview>("/overview"), [], 10000);
  const sessions = useLoad(() => api.get<Page<Session>>("/sessions?active=true&limit=10"), [], 10000);
  const seesDevices = user.role !== "auditor";
  const o = overview.data;

  const counts: { label: string; value: number; sub: string; to?: string }[] = o ? [
    { label: "Online", value: o.devices.online, sub: o.devices.busy ? `${plural(o.devices.busy, "more is", "more are")} in a session` : "Ready for a session", to: seesDevices ? "/devices?status=ONLINE" : undefined },
    { label: "Offline", value: o.devices.offline, sub: "Not connected to this server", to: seesDevices ? "/devices?status=OFFLINE" : undefined },
    { label: "Active sessions", value: o.sessions.active, sub: o.sessions.waiting ? `${plural(o.sessions.waiting, "request", "requests")} waiting for approval`
      : o.sessions.direct + o.sessions.relay ? `${o.sessions.direct} direct, ${o.sessions.relay} relayed` : "Nobody is connected", to: "/sessions" },
    { label: "Needs attention", value: o.devices.needs_permission, sub: o.devices.needs_permission ? "Screen permission is missing" : "No permission problems", to: seesDevices ? "/devices?status=NEEDS_PERMISSION" : undefined },
  ] : [];
  // Computers reached by RDP or VNC report nothing, so they are neither online nor offline.
  if (o?.devices.gateway) counts.splice(2, 0, { label: "Through server", value: o.devices.gateway, sub: "Reached by RDP or VNC", to: seesDevices ? "/devices?status=GATEWAY" : undefined });

  return (
    <>
      <PageHead title="Overview" sub="Your computers and who is connected to them right now.">
        {isAdmin && <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>Add device</Button>}
      </PageHead>
      <StaleNote show={overview.stale || sessions.stale} retry={() => { overview.reload(); sessions.reload(); }} />
      {overview.error && !o ? <div className="panel"><LoadError error={overview.error} retry={overview.reload} /></div> : (
        <div className={`counts${counts.length > 4 ? " five" : ""}`} aria-busy={overview.loading}>
          {o ? counts.map((c) => {
            const body = <><span className="label">{c.label}</span><span className="value">{c.value}</span><span className="sub">{c.sub}</span></>;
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
              <li><Icon name="server" /><span className="grow"><h3>Server</h3><span className="muted small">Version {info.version}</span></span><Badge tone="success" icon="check">Working</Badge></li>
              <li><Icon name="layers" /><span className="grow"><h3>Database</h3><span className="muted small">Answers requests</span></span><Badge tone="success" icon="check">Working</Badge></li>
              <li><Icon name="activity" /><span className="grow"><h3>Relay</h3><span className="muted small">For sessions that cannot connect directly</span></span>
                {o.health.relay === "ok" ? <Badge tone="success" icon="check">Working</Badge> : <Badge tone="danger" icon="failed">Not reachable</Badge>}</li>
            </ul>
          </section>
        )}
      </div>
      {adding && <AddDevice onClose={() => setAdding(false)} />}
    </>
  );
}
