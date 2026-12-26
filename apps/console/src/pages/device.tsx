import { Fragment, useState } from "react";
import { api } from "../api";
import type { Device, Group, Page, Policy, Session } from "../api";
import { browserReach, capabilityNames, capabilityOrder, connectionNames, dateTime, duration, platformNames, relativeTime, serviceNote } from "../format";
import { useLoad } from "../hooks";
import { navigate, useTitle } from "../router";
import { useSession } from "../session";
import { Badge, Button, Confirm, CopyButton, DeviceStatusBadge, Dialog, Empty, Field, FormError, Link, LoadError, Menu, PageHead, RouteBadge, SessionStateBadge, StaleNote, useAction, useToast } from "../ui";
import { GatewayFields, gatewayBody, gatewayValues, portValid } from "./gatewayform";
import { MissingList, ReadyBadge, check } from "./readiness";

const permission: Record<string, ["success" | "warning" | "neutral", string, string]> = {
  granted: ["success", "check", "Allowed"],
  denied: ["warning", "alert", "Not allowed"],
  unsupported: ["neutral", "info", "Not supported"],
  unknown: ["neutral", "info", "Not reported"],
};

export function DeviceDetail({ id }: { id: string }) {
  const { isAdmin, user, info } = useSession();
  // An auditor reads the records and never connects. Whether anyone else may is decided by the server.
  const cannotReach = browserReach(window.isSecureContext, typeof RTCPeerConnection !== "undefined");
  const canReach = user.role !== "auditor" && !cannotReach;
  const toast = useToast();
  const device = useLoad(() => api.get<Device>(`/devices/${id}`), [id], 10000);
  const groups = useLoad(() => (isAdmin ? api.all<Group>("/groups") : Promise.resolve([] as Group[])), [isAdmin]);
  const sessions = useLoad(() => api.get<Page<Session>>(`/sessions?device_id=${id}&limit=10`), [id], 10000);
  const [editing, setEditing] = useState(false);
  const [revoking, setRevoking] = useState(false);
  const policies = useLoad(() => (isAdmin ? api.all<Policy>("/policies") : Promise.resolve([] as Policy[])), [isAdmin], 30000);
  const d = device.data;
  // Shown when both lists were answered. One that failed is said as "could not be checked".
  const asked = !groups.loading && !policies.loading;
  const checked = isAdmin && asked && d && !d.app_only ? check(d, info.version, groups.data ?? [], policies.data ?? []) : undefined;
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
  // A computer reached by RDP or VNC: the server connects to it, and nothing of ours runs there.
  const g = d.gateway;
  const kind = connectionNames[d.connection];

  return (
    <>
      <nav className="crumbs" aria-label="Breadcrumb"><Link to="/devices">Devices</Link><span aria-hidden="true">/</span><span>{d.name}</span></nav>
      <PageHead title={d.name} sub={<span className="row"><DeviceStatusBadge status={d.status} /><span>{g ? (d.status === "BUSY" ? "Someone is connected to it" : `Reached by ${kind} through this server`)
        : d.status === "OFFLINE" ? `Last seen ${relativeTime(d.last_seen_at).toLowerCase()}` : "Connected to this server"}</span></span>}>
        {g && user.role !== "auditor" && <Link to={`/devices/${id}/connect`} className="button primary">Connect</Link>}
        {!g && !d.app_only && canReach && d.status !== "OFFLINE" && <Link to={`/devices/${id}/connect`} className="button primary">{user.role !== "viewer" && d.control_from_browser ? "Connect" : "Watch"}</Link>}
        {!g && cannotReach && user.role !== "auditor" && <span className="muted small">{cannotReach}</span>}
        {isAdmin && <Button icon="edit" onClick={() => setEditing(true)}>Edit</Button>}
        {isAdmin && <Menu label="More actions" items={[{ label: g ? "Remove computer" : "Revoke device", icon: "revoke", danger: true, onSelect: () => setRevoking(true) }]} />}
      </PageHead>
      <StaleNote show={device.stale} retry={device.reload} />
      <div className="split">
        {g ? (
          <section className="panel" aria-labelledby="about">
            <div className="panel-head"><h2 id="about">About this computer</h2></div>
            <dl className="facts">
              <dt>Device ID</dt><dd><span className="mono">{d.id}</span><CopyButton value={d.id} label="Copy device ID" /></dd>
              <dt>Reached by</dt><dd>{kind}<span className="muted small">Your server connects to it. No app is installed there.</span></dd>
              <dt>Address</dt><dd><span className="mono">{g.host}:{g.port}</span><CopyButton value={`${g.host}:${g.port}`} label="Copy address" /></dd>
              <dt>Sign-in</dt><dd>{g.credentials === "stored" ? "Stored sealed on your server" : "Asked at each connection"}</dd>
              {d.connection === "rdp" && <><dt>Certificate</dt><dd>{g.ignore_certificate === false ? "Checked" : "Not checked"}
                {g.ignore_certificate !== false && <span className="muted small">The connection is encrypted, but your server does not check which computer answers. Fine on your own network.</span>}</dd></>}
              {g.domain && <><dt>Domain</dt><dd>{g.domain}</dd></>}
              {isAdmin && <><dt>Group</dt><dd>{group ? <Link to={`/devices?group=${group.id}`} className="link">{group.name}</Link> : ""}</dd></>}
              <dt>Added</dt><dd>{dateTime(d.created_at)}</dd>
            </dl>
          </section>
        ) : (
        <section className="panel" aria-labelledby="about">
          <div className="panel-head"><h2 id="about">About this device</h2></div>
          <dl className="facts">
            <dt>Device ID</dt><dd><span className="mono">{d.id}</span><CopyButton value={d.id} label="Copy device ID" /></dd>
            <dt>System</dt><dd>{platformNames[d.platform]}{d.os_version ? ` ${d.os_version}` : ""}</dd>
            <dt>App version</dt><dd>{d.agent_version || "Not reported"}</dd>
            {isAdmin && <><dt>Group</dt><dd>{group ? <Link to={`/devices?group=${group.id}`} className="link">{group.name}</Link> : ""}</dd></>}
            <dt>Last seen</dt><dd>{d.last_seen_at ? dateTime(d.last_seen_at) : "Never"}</dd>
            <dt>Enrolled</dt><dd>{dateTime(d.created_at)}</dd>
            {serviceNote(d) && <><dt>Remvanta service</dt><dd>{serviceNote(d)}</dd></>}
            <dt>Verification code</dt><dd><span className="mono">{d.verification_code}</span><CopyButton value={d.verification_code ?? ""} label="Copy verification code" />
              <span className="muted small">Compare it with the code the device shows to be sure it is the same computer.</span></dd>
            <dt>Key fingerprint</dt><dd><span className="mono">{d.key_fingerprint}</span><CopyButton value={d.key_fingerprint ?? ""} label="Copy key fingerprint" /></dd>
            <dt>Key storage</dt><dd>{d.key_protection === "hardware" ? "In the computer's secure hardware" : "In software on the computer"}</dd>
          </dl>
        </section>
        )}
        <div className="stack">
          {checked && (
            <section className="panel" aria-labelledby="reach">
              <div className="panel-head"><h2 id="reach" className="grow">With nobody there</h2><ReadyBadge checked={checked} /></div>
              {(checked.missing.length > 0 || checked.remarks.length > 0) && <div className="panel-body stack-sm"><MissingList checked={checked} /></div>}
            </section>
          )}
          {g ? (
            <section className="panel" aria-labelledby="how">
              <div className="panel-head"><h2 id="how">Who can connect</h2></div>
              <div className="panel-body stack-sm">
                <p>Nobody at this computer is asked before someone connects, and it shows no notice of ours.</p>
                <p className="muted">The people in its group may connect, when the group's policy allows unattended access. Each of them needs two-step sign-in and a fresh check that it is them. One person at a time. Every connection is in the audit log.</p>
                <p className="muted small">The computer does not report to your server, so this page cannot tell whether it is switched on. You find out when you connect.</p>
              </div>
            </section>
          ) : (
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
          )}
          <section className="panel" aria-labelledby="supports">
            <div className="panel-head"><h2 id="supports">What it supports</h2></div>
            <div className="panel-body stack-sm">
              {d.capabilities.length ? <div className="chips">{capabilityOrder.filter((c) => d.capabilities.includes(c)).map((c) => <Badge key={c}>{capabilityNames[c]}</Badge>)}</div>
                : <span className="muted">Not reported yet.</span>}
              <p className="muted small">{g ? "The group's policy and each person's place in the group decide what a session may actually use." : "The group's policy and the person at the device decide what a session may actually use."}</p>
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
        <Confirm title={g ? "Remove computer" : "Revoke device"} action={g ? "Remove computer" : "Revoke device"} danger onClose={() => setRevoking(false)}
          onConfirm={async () => { await api.delete(`/devices/${d.id}`); toast(`${d.name} ${g ? "removed" : "revoked"}`); navigate("/devices"); }}>
          {g ? <>Remove <strong>{d.name}</strong> and end its active session? Nobody can reach it through this server until it is added again. Nothing changes on the computer itself.</>
            : <>Revoke access for <strong>{d.name}</strong> and end its active sessions? It must be added and accepted again before anyone can reach it.
              {d.handover_from && " If the app on that PC is older than 0.11, it comes back in the list as a computer of its own."}</>}
        </Confirm>
      )}
    </>
  );
}

function EditDevice({ device, groups, onClose, onSaved }: { device: Device; groups: Group[]; onClose: () => void; onSaved: () => void }) {
  const [name, setName] = useState(device.name);
  const [group, setGroup] = useState(device.group_id);
  const [before] = useState(() => gatewayValues(device));
  const [values, setValues] = useState(before);
  const { busy, error, run } = useAction();
  // The stored sign-in belongs to the address it was stored for, so a new address needs a new one.
  const needsSignIn = device.gateway?.credentials === "stored" && values.signIn === "keep"
    && (values.host.trim() !== before.host || values.port !== before.port);
  const save = async () => {
    // Only what changed is sent: a new address or sign-in needs a fresh check that it is you, a new name does not.
    const body: Record<string, unknown> = { name: name.trim(), group_id: group };
    if (device.gateway) {
      Object.assign(body, gatewayBody(values, before));
      if (values.signIn === "store") body.credentials = { username: values.username.trim(), password: values.password };
      if (values.signIn === "ask" && device.gateway.credentials === "stored") body.credentials = { username: "", password: "" };
    }
    if (await run(async () => { await api.patch(`/devices/${device.id}`, body); })) {
      onSaved();
      onClose();
    }
  };
  return (
    <Dialog title="Edit device" size={device.gateway ? "wide" : undefined} onClose={onClose} onSubmit={() => void save()} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy}
        disabled={!name.trim() || (!!device.gateway && (needsSignIn || !values.host.trim() || !portValid(values) || (values.signIn === "store" && !values.password)))}>Save changes</Button></>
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
      {device.gateway && <GatewayFields values={values} onChange={setValues} error={error} editing />}
      {needsSignIn && <div className="banner warning" role="status"><span>The stored sign-in belongs to the old address. Store a new one for this address, or choose "Ask each time".</span></div>}
    </Dialog>
  );
}
