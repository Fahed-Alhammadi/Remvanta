import { Fragment, useState } from "react";
import { api } from "../api";
import type { Device, Group, Page, Session } from "../api";
import { capabilityNames, capabilityOrder, dateTime, duration, platformNames, relativeTime } from "../format";
import { useLoad } from "../hooks";
import { navigate, useTitle } from "../router";
import { useSession } from "../session";
import { Badge, Button, Confirm, CopyButton, DeviceStatusBadge, Dialog, Empty, Field, FormError, Link, LoadError, Menu, PageHead, RouteBadge, SessionStateBadge, StaleNote, useAction, useToast } from "../ui";

const permission: Record<string, ["success" | "warning" | "neutral", string, string]> = {
  granted: ["success", "check", "Allowed"],
  denied: ["warning", "alert", "Not allowed"],
  unsupported: ["neutral", "info", "Not supported"],
  unknown: ["neutral", "info", "Not reported"],
};

export function DeviceDetail({ id }: { id: string }) {
  const { isAdmin, user } = useSession();
  // An auditor reads the records and never connects. Whether anyone else may is decided by the server.
  const canWatch = user.role !== "auditor" && typeof RTCPeerConnection !== "undefined" && window.isSecureContext;
  const toast = useToast();
  const device = useLoad(() => api.get<Device>(`/devices/${id}`), [id], 10000);
  const groups = useLoad(() => (isAdmin ? api.all<Group>("/groups") : Promise.resolve([] as Group[])), [isAdmin]);
  const sessions = useLoad(() => api.get<Page<Session>>(`/sessions?device_id=${id}&limit=10`), [id], 10000);
  const [editing, setEditing] = useState(false);
  const [revoking, setRevoking] = useState(false);
  const d = device.data;
  useTitle(d?.name ?? "Device");

  if (device.error && !d) {
    return (
      <>
        <nav className="crumbs" aria-label="Breadcrumb"><Link to="/devices">Devices</Link></nav>
        <div className="panel">
          {device.error.status === 404
            ? <Empty icon="monitor" title="No such device" action={<Link to="/devices" className="button secondary">Back to Devices</Link>}>It may have been revoked, or you may not have access to it.</Empty>
            : <LoadError error={device.error} retry={device.reload} />}
        </div>
      </>
    );
  }
  if (!d) return <div className="panel panel-body" aria-busy="true"><span className="skeleton w2" /></div>;
  const group = groups.data?.find((g) => g.id === d.group_id);
  const ready = d.readiness;

  return (
    <>
      <nav className="crumbs" aria-label="Breadcrumb"><Link to="/devices">Devices</Link><span aria-hidden="true">/</span><span>{d.name}</span></nav>
      <PageHead title={d.name} sub={<span className="row"><DeviceStatusBadge status={d.status} /><span>{d.status === "OFFLINE" ? `Last seen ${relativeTime(d.last_seen_at).toLowerCase()}` : "Connected to this server"}</span></span>}>
        {canWatch && d.status !== "OFFLINE" && <Link to={`/devices/${id}/watch`} className="button secondary">Watch</Link>}
        {isAdmin && <Button icon="edit" onClick={() => setEditing(true)}>Edit</Button>}
        {isAdmin && <Menu label="More actions" items={[{ label: "Revoke device", icon: "revoke", danger: true, onSelect: () => setRevoking(true) }]} />}
      </PageHead>
      <StaleNote show={device.stale} retry={device.reload} />
      <div className="split">
        <section className="panel" aria-labelledby="about">
          <div className="panel-head"><h2 id="about">About this device</h2></div>
          <dl className="facts">
            <dt>Device ID</dt><dd><span className="mono">{d.id}</span><CopyButton value={d.id} label="Copy device ID" /></dd>
            <dt>System</dt><dd>{platformNames[d.platform]}{d.os_version ? ` ${d.os_version}` : ""}</dd>
            <dt>App version</dt><dd>{d.agent_version || "Not reported"}</dd>
            {isAdmin && <><dt>Group</dt><dd>{group ? <Link to={`/devices?group=${group.id}`} className="link">{group.name}</Link> : ""}</dd></>}
            <dt>Last seen</dt><dd>{d.last_seen_at ? dateTime(d.last_seen_at) : "Never"}</dd>
            <dt>Enrolled</dt><dd>{dateTime(d.created_at)}</dd>
            <dt>Verification code</dt><dd><span className="mono">{d.verification_code}</span><CopyButton value={d.verification_code} label="Copy verification code" />
              <span className="muted small">Compare it with the code the device shows to be sure it is the same computer.</span></dd>
            <dt>Key fingerprint</dt><dd><span className="mono">{d.key_fingerprint}</span><CopyButton value={d.key_fingerprint} label="Copy key fingerprint" /></dd>
            <dt>Key storage</dt><dd>{d.key_protection === "hardware" ? "In the computer's secure hardware" : "In software on the computer"}</dd>
          </dl>
        </section>
        <div className="stack">
          <section className="panel" aria-labelledby="permissions">
            <div className="panel-head"><h2 id="permissions">Permissions on the device</h2></div>
            {ready ? (
              <dl className="facts">
                {([["Screen", ready.screen], ["Keyboard and mouse", ready.control], ["Audio", ready.audio]] as const).map(([label, state]) => {
                  const [tone, icon, text] = permission[state] ?? permission.unknown!;
                  return <Fragment key={label}><dt>{label}</dt><dd><Badge tone={tone} icon={icon}>{text}</Badge></dd></Fragment>;
                })}
              </dl>
            ) : <div className="panel-body muted">The device has not reported its permissions yet.</div>}
            {ready?.screen === "denied" && <div className="panel-body"><div className="banner warning"><span>Nobody can connect until screen recording is allowed in this computer's system settings.</span></div></div>}
          </section>
          <section className="panel" aria-labelledby="supports">
            <div className="panel-head"><h2 id="supports">What it supports</h2></div>
            <div className="panel-body stack-sm">
              {d.capabilities.length ? <div className="chips">{capabilityOrder.filter((c) => d.capabilities.includes(c)).map((c) => <Badge key={c}>{capabilityNames[c]}</Badge>)}</div>
                : <span className="muted">Not reported yet.</span>}
              <p className="muted small">The group's policy and the person at the device decide what a session may actually use.</p>
            </div>
          </section>
        </div>
      </div>
      <section className="panel" aria-labelledby="recent">
        <div className="panel-head"><h2 id="recent" className="grow">Recent sessions</h2><Link to={`/sessions?tab=history&device=${d.id}`} className="link">All for this device</Link></div>
        {sessions.error && !sessions.data ? <LoadError error={sessions.error} retry={sessions.reload} /> : sessions.data?.items.length === 0 ? (
          <Empty icon="activity" title="No sessions yet">Sessions with this device will be listed here.</Empty>
        ) : (
          <div className="table-wrap">
            <table className="cards">
              <thead><tr><th>User</th><th>Started</th><th>Duration</th><th>Route</th><th>State</th></tr></thead>
              <tbody>
                {(sessions.data?.items ?? []).map((s) => (
                  <tr key={s.id}>
                    <td><span className="primary-text">{(s.user_display_name || s.user_name)}</span></td>
                    <td data-label="Started" className="num">{dateTime(s.created_at)}</td>
                    <td data-label="Duration" className="num">{duration(s.connected_at, s.ended_at) || "Not connected"}</td>
                    <td data-label="Route"><RouteBadge route={s.route} /></td>
                    <td data-label="State"><SessionStateBadge state={s.state} /></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>
      {editing && <EditDevice device={d} groups={groups.data ?? []} onClose={() => setEditing(false)} onSaved={() => { device.reload(); toast("Changes saved"); }} />}
      {revoking && (
        <Confirm title="Revoke device" action="Revoke device" danger onClose={() => setRevoking(false)}
          onConfirm={async () => { await api.delete(`/devices/${d.id}`); toast(`${d.name} revoked`); navigate("/devices"); }}>
          Revoke access for <strong>{d.name}</strong> and end its active sessions? The computer must be enrolled again with a new code before anyone can reach it.
        </Confirm>
      )}
    </>
  );
}

function EditDevice({ device, groups, onClose, onSaved }: { device: Device; groups: Group[]; onClose: () => void; onSaved: () => void }) {
  const [name, setName] = useState(device.name);
  const [group, setGroup] = useState(device.group_id);
  const { busy, error, run } = useAction();
  const save = async () => {
    if (await run(async () => { await api.patch(`/devices/${device.id}`, { name: name.trim(), group_id: group }); })) {
      onSaved();
      onClose();
    }
  };
  return (
    <Dialog title="Edit device" onClose={onClose} onSubmit={() => void save()} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={!name.trim()}>Save changes</Button></>
    }>
      <FormError error={error} />
      <Field label="Name" error={error?.fields.name}>
        <input className="input" value={name} onChange={(e) => setName(e.target.value)} maxLength={128} required />
      </Field>
      <Field label="Group" hint="Moving a device changes who may connect to it." error={error?.fields.group_id}>
        <select className="select" value={group} onChange={(e) => setGroup(e.target.value)}>
          {groups.map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
        </select>
      </Field>
    </Dialog>
  );
}
