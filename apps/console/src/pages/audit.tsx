import { Fragment, useState } from "react";
import { api, query } from "../api";
import type { AuditEvent, Page, User } from "../api";
import { dateTime, eventLabel, filesNote, rangeStart } from "../format";
import { useLoad, usePaged } from "../hooks";
import { Icon } from "../icons";
import { useQueryState } from "../router";
import { displayName, useSession } from "../session";
import { Badge, Button, Check, CopyButton, Dialog, Empty, LoadError, MoreRows, PageHead, SkeletonRows, StaleNote } from "../ui";

const events = [
  "auth.login", "auth.mfa", "auth.step_up", "auth.reset_link", "auth.reset", "account.mfa_enabled", "account.password_changed", "account.name_changed", "account.email_changed",
  "viewer.registered", "session.requested", "session.unattended", "session.approved", "session.clipboard", "session.file", "session.declined", "session.connected", "session.ended", "session.expired", "session.failed", "session.revoked",
  "device.enrolled", "device.updated", "device.revoked", "device.left", "enrollment.created",
  "group.created", "group.updated", "group.deleted", "group.members_changed", "policy.created", "policy.updated",
  "user.invited", "user.invitation_accepted", "user.updated", "user.invitation_link", "user.password_link", "user.deleted", "audit.exported", "backup.created", "backup.deleted", "owner.created", "owner.reset_link", "owner.reset",
];
const ranges: [string, string][] = [["today", "Today"], ["7d", "Last 7 days"], ["30d", "Last 30 days"], ["all", "All time"]];
const outcomes = { success: ["success", "check", "Success"], failure: ["danger", "failed", "Failed"], denied: ["warning", "alert", "Denied"] } as const;

export function Audit() {
  const { isAdmin, simple } = useSession();
  const [params, setParams] = useQueryState();
  const range = params.get("range") ?? "7d";
  const event = params.get("event") ?? "";
  const outcome = params.get("outcome") ?? "";
  const actor = params.get("actor") ?? "";
  const [utc, setUtc] = useState(false);
  const [detail, setDetail] = useState<AuditEvent>();
  // Auditors may read the log but not the user list, so only owners and admins get the user filter.
  const users = useLoad(() => (isAdmin ? api.all<User>("/users") : Promise.resolve([] as User[])), [isAdmin]);
  const filters = { from: rangeStart(range), event, outcome, actor_id: actor };
  const list = usePaged((cursor) => api.get<Page<AuditEvent>>("/audit" + query({ ...filters, limit: 50, cursor })), [range, event, outcome, actor]);
  const filtered = !!(event || outcome || actor || range !== "7d");
  const clear = () => setParams({ range: "", event: "", outcome: "", actor: "" });

  return (
    <>
      <PageHead title="Audit log" sub="Who did what, and when. Never what was on a screen. An export holds the 10,000 newest matching events; its last line says so when older ones were left out.">
        <a className="button secondary" href={"/api/v1/audit/export" + query(filters)} download><Icon name="download" />Export CSV</a>
      </PageHead>
      <StaleNote show={list.stale} retry={list.reload} />
      <div className="panel">
        <div className="filters">
          <select className="select auto" aria-label="Time range" value={range} onChange={(e) => setParams({ range: e.target.value })}>
            {ranges.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
          </select>
          <select className="select auto" aria-label="Event" value={event} onChange={(e) => setParams({ event: e.target.value })}>
            <option value="">All events</option>
            {events.map((v) => <option key={v} value={v}>{eventLabel(v)}</option>)}
          </select>
          <select className="select auto" aria-label="Outcome" value={outcome} onChange={(e) => setParams({ outcome: e.target.value })}>
            <option value="">All outcomes</option><option value="success">Success</option><option value="failure">Failed</option><option value="denied">Denied</option>
          </select>
          {isAdmin && !simple && (
            <select className="select auto" aria-label="User" value={actor} onChange={(e) => setParams({ actor: e.target.value })}>
              <option value="">All users</option>
              {(users.data ?? []).map((u) => <option key={u.id} value={u.id}>{displayName(u)}</option>)}
            </select>
          )}
          <span className="right"><Check label="Show times in UTC" checked={utc} onChange={setUtc} /></span>
        </div>
        {list.error && !list.items ? <LoadError error={list.error} retry={list.reload} /> : list.items?.length === 0 ? (
          <Empty icon="search" title="No matching events" action={filtered ? <Button onClick={clear}>Clear filters</Button> : undefined} />
        ) : (
          <div className="table-wrap">
            <table className="cards" aria-busy={list.loading}>
              <thead><tr><th>Time</th><th>Event</th><th>User</th><th>Device</th><th>Outcome</th></tr></thead>
              <tbody>
                {!list.items ? <SkeletonRows columns={5} rows={6} /> : list.items.map((e) => {
                  const [tone, icon, label] = outcomes[e.outcome];
                  return (
                    <tr key={e.id}>
                      <td className="num">{dateTime(e.occurred_at, utc)}</td>
                      <td data-label="Event"><button type="button" className="link plain" onClick={() => setDetail(e)}>{eventLabel(e.event)}</button>{filesNote(e.metadata) && <span className="muted"> {filesNote(e.metadata)}</span>}</td>
                      <td data-label="User">{e.actor_name ?? ""}</td>
                      <td data-label="Device">{e.device_name ?? ""}</td>
                      <td data-label="Outcome"><Badge tone={tone} icon={icon}>{label}</Badge></td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
        <MoreRows list={list} />
      </div>
      {detail && (
        <Dialog size="wide" title={eventLabel(detail.event)} onClose={() => setDetail(undefined)} footer={<Button variant="primary" onClick={() => setDetail(undefined)}>Close</Button>}>
          <dl className="facts">
            <dt>Time</dt><dd className="num">{dateTime(detail.occurred_at, true)}</dd>
            <dt>Event</dt><dd className="mono">{detail.event}</dd>
            <dt>Outcome</dt><dd><Badge tone={outcomes[detail.outcome][0]} icon={outcomes[detail.outcome][1]}>{outcomes[detail.outcome][2]}</Badge></dd>
            {detail.actor_name && <><dt>User</dt><dd>{detail.actor_name}<span className="mono muted">{detail.actor_id}</span></dd></>}
            {detail.device_name && <><dt>Device</dt><dd>{detail.device_name}<span className="mono muted">{detail.device_id}</span></dd></>}
            {detail.session_id && <><dt>Session ID</dt><dd><span className="mono">{detail.session_id}</span><CopyButton value={detail.session_id} label="Copy session ID" /></dd></>}
            {Object.entries(detail.metadata ?? {}).map(([k, v]) => <Fragment key={k}><dt>{eventLabel(k)}</dt><dd>{v}</dd></Fragment>)}
          </dl>
        </Dialog>
      )}
    </>
  );
}
