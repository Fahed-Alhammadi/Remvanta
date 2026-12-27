import { useState } from "react";
import { api } from "../api";
import { Avatar } from "../avatar";
import type { Role, User } from "../api";
import { dateTime, relativeTime } from "../format";
import { useLoad } from "../hooks";
import { displayName, roleHelp, roleNames, useSession } from "../session";
import { Badge, Button, Confirm, CopyButton, Dialog, Empty, Field, FormError, LoadError, Menu, PageHead, SearchField, SkeletonRows, StaleNote, useAction, useToast } from "../ui";

const roles: Role[] = ["owner", "admin", "technician", "viewer", "auditor"];
const statusBadge = { active: ["success", "check", "Active"], invited: ["info", "clock", "Invited"], disabled: ["offline", "failed", "Disabled"] } as const;

export function Users() {
  const { user: me, recheck } = useSession();
  const toast = useToast();
  const users = useLoad(() => api.all<User>("/users"), []);
  const [search, setSearch] = useState("");
  const [role, setRole] = useState("");
  const [status, setStatus] = useState("");
  const [inviting, setInviting] = useState(false);
  const [changing, setChanging] = useState<User>();
  const [toggling, setToggling] = useState<User>();
  const needle = search.trim().toLowerCase();
  const shown = (users.data ?? []).filter((u) => (!role || u.role === role) && (!status || u.status === status)
    && (!needle || [u.username, u.email ?? "", u.display_name ?? ""].some((v) => v.toLowerCase().includes(needle))));
  const mayChange = (u: User) => u.id !== me.id && (me.role === "owner" || u.role !== "owner");
  const clear = () => { setSearch(""); setRole(""); setStatus(""); };

  return (
    <>
      <PageHead title="Users" sub="People who can sign in to this server.">
        <Button variant="primary" icon="plus" onClick={() => setInviting(true)}>Invite user</Button>
      </PageHead>
      <StaleNote show={users.stale} retry={users.reload} />
      <div className="panel">
        <div className="filters">
          <SearchField value={search} onChange={setSearch} label="Search name, username or email" />
          <select className="select auto" aria-label="Role" value={role} onChange={(e) => setRole(e.target.value)}>
            <option value="">All roles</option>{roles.map((r) => <option key={r} value={r}>{roleNames[r]}</option>)}
          </select>
          <select className="select auto" aria-label="Status" value={status} onChange={(e) => setStatus(e.target.value)}>
            <option value="">All statuses</option><option value="active">Active</option><option value="invited">Invited</option><option value="disabled">Disabled</option>
          </select>
        </div>
        {users.error && !users.data ? <LoadError error={users.error} retry={users.reload} /> : users.data && shown.length === 0 ? (
          <Empty icon="search" title="No matching users" action={<Button onClick={clear}>Clear filters</Button>} />
        ) : (
          <div className="table-wrap">
            <table className="cards">
              <thead><tr><th>User</th><th>Role</th><th>Status</th><th>Two-step</th><th>Last active</th><th className="actions"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {!users.data ? <SkeletonRows columns={6} /> : shown.map((u) => {
                  const [tone, icon, label] = statusBadge[u.status];
                  return (
                    <tr key={u.id}>
                      <td><div className="row"><Avatar user={u} /><div><span className="primary-text">{displayName(u)}{u.id === me.id && <span className="muted"> (you)</span>}</span><div className="muted small">{u.username}{u.email ? `, ${u.email}` : ""}</div></div></div></td>
                      <td data-label="Role">{roleNames[u.role]}</td>
                      <td data-label="Status"><Badge tone={tone} icon={icon}>{label}</Badge></td>
                      <td data-label="Two-step">{u.mfa_enabled ? "On" : "Off"}</td>
                      <td data-label="Last active" className="num" title={dateTime(u.last_active_at)}>{relativeTime(u.last_active_at)}</td>
                      <td className="actions">
                        {mayChange(u) && <Menu label={`Actions for ${displayName(u)}`} items={[
                          { label: "Change role", icon: "edit", onSelect: () => setChanging(u) },
                          u.status === "disabled"
                            ? { label: "Enable account", icon: "check", onSelect: () => setToggling(u) }
                            : { label: "Disable account", icon: "failed", danger: true, disabled: u.status === "invited" && "This user has not accepted the invitation yet.", onSelect: () => setToggling(u) },
                        ]} />}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>
      {inviting && <Invite onClose={() => { setInviting(false); users.reload(); recheck(); }} />}
      {changing && <ChangeRole user={changing} onClose={() => setChanging(undefined)} onSaved={() => { users.reload(); toast("Role changed"); }} />}
      {toggling && (toggling.status === "disabled" ? (
        <Confirm title="Enable account" action="Enable account" onClose={() => setToggling(undefined)}
          onConfirm={async () => { await api.patch(`/users/${toggling.id}`, { status: "active" }); users.reload(); toast("Account enabled"); }}>
          Let <strong>{displayName(toggling)}</strong> sign in again?
        </Confirm>
      ) : (
        <Confirm title="Disable account" action="Disable account" danger onClose={() => setToggling(undefined)}
          onConfirm={async () => { await api.patch(`/users/${toggling.id}`, { status: "disabled" }); users.reload(); toast("Account disabled"); }}>
          Disable <strong>{displayName(toggling)}</strong>? They are signed out everywhere and their active sessions end now. Nothing is deleted.
        </Confirm>
      ))}
    </>
  );
}

function RoleSelect({ value, onChange }: { value: Role; onChange: (r: Role) => void }) {
  const { user: me } = useSession();
  return (
    <Field label="Role" hint={roleHelp[value]}>
      <select className="select" value={value} onChange={(e) => onChange(e.target.value as Role)}>
        {roles.filter((r) => r !== "owner" || me.role === "owner").map((r) => <option key={r} value={r}>{roleNames[r]}</option>)}
      </select>
    </Field>
  );
}

function Invite({ onClose }: { onClose: () => void }) {
  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [first, setFirst] = useState("");
  const [last, setLast] = useState("");
  const sends = useSession().info.sends_email === true;
  const [role, setRole] = useState<Role>("technician");
  const [made, setMade] = useState<{ user: User; invitation_token: string; expires_at: string; emailed: boolean; email_problem?: string }>();
  const { busy, error, run } = useAction();
  const invite = () => run(async () => {
    setMade(await api.post("/users", { username: username.trim().toLowerCase(), role, ...(email.trim() ? { email: email.trim() } : {}), first_name: first, last_name: last }));
  });
  if (made) {
    const link = `${window.location.origin}/invite#${made.invitation_token}`;
    return (
      <Dialog title="Invitation created" onClose={onClose} footer={<Button variant="primary" onClick={onClose}>Done</Button>}>
        {made.emailed
          ? <p>The link went to <strong>{made.user.email}</strong>. You can also send it yourself. They open it and choose a password.</p>
          : <p>Send this link to <strong>{displayName(made.user)}</strong> yourself. They open it and choose a password.</p>}
        {made.email_problem && <div className="banner warning" role="alert"><span>It could not be sent by email. {made.email_problem}</span></div>}
        <div className="secret"><span className="value long grow" data-testid="invitation-link">{link}</span><CopyButton value={link} label="Copy invitation link" /></div>
        <p className="muted">Works once, until {dateTime(made.expires_at)}. It is shown only now. Their username is <strong>{made.user.username}</strong>.</p>
      </Dialog>
    );
  }
  return (
    <Dialog title="Invite user" onClose={onClose} onSubmit={() => void invite()} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={username.trim().length < 2}>Invite user</Button></>
    }>
      <FormError error={error} />
      <Field label="Username" hint="Lowercase letters, digits, dots, dashes and underscores." error={error?.fields.username}>
        <input className="input" value={username} onChange={(e) => setUsername(e.target.value)} maxLength={63} autoCapitalize="none" spellCheck={false} required />
      </Field>
      <div className="form-grid">
        <Field label="First name (optional)" error={error?.fields.first_name}><input className="input" value={first} onChange={(e) => setFirst(e.target.value)} maxLength={64} /></Field>
        <Field label="Last name (optional)" error={error?.fields.last_name}><input className="input" value={last} onChange={(e) => setLast(e.target.value)} maxLength={64} /></Field>
      </div>
      <Field label="Email (optional)" hint={sends ? "The invitation is sent there. They can also sign in with it." : "They can sign in with it instead of the username."} error={error?.fields.email}>
        <input className="input" type="email" value={email} onChange={(e) => setEmail(e.target.value)} maxLength={254} />
      </Field>
      <RoleSelect value={role} onChange={setRole} />
      {(role === "technician" || role === "viewer") && <p className="muted small">After inviting, add them to a group so they can see its devices.</p>}
    </Dialog>
  );
}

function ChangeRole({ user, onClose, onSaved }: { user: User; onClose: () => void; onSaved: () => void }) {
  const [role, setRole] = useState<Role>(user.role);
  const { busy, error, run } = useAction();
  const save = async () => {
    if (await run(async () => { await api.patch(`/users/${user.id}`, { role }); })) {
      onSaved();
      onClose();
    }
  };
  return (
    <Dialog title={`Change role of ${displayName(user)}`} onClose={onClose} onSubmit={() => void save()} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={role === user.role}>Save changes</Button></>
    }>
      <FormError error={error} />
      <RoleSelect value={role} onChange={setRole} />
      <div className="banner warning"><span>Changing the role signs them out and ends their active sessions.</span></div>
    </Dialog>
  );
}
