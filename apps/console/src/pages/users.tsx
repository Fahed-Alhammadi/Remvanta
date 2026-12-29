import { useState } from "react";
import { api } from "../api";
import { Avatar } from "../avatar";
import type { Role, User } from "../api";
import { dateTime, relativeTime } from "../format";
import { useLoad } from "../hooks";
import { displayName, roleHelp, roleNames, useSession } from "../session";
import { Badge, Button, Confirm, CopyButton, Dialog, Empty, Field, FormError, Link, LoadError, Menu, PageHead, SearchField, Segmented, SkeletonRows, StaleNote, useAction, useToast } from "../ui";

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
  const [open, setOpen] = useState<{ what: "edit" | "link" | "toggle" | "delete"; user: User }>();
  // Also after an error: somebody else may have changed or deleted the person meanwhile.
  const close = () => { setOpen(undefined); users.reload(); };
  const needle = search.trim().toLowerCase();
  const shown = (users.data ?? []).filter((u) => (!role || u.role === role) && (!status || u.status === status)
    && (!needle || [u.username, u.email ?? "", u.display_name ?? ""].some((v) => v.toLowerCase().includes(needle))));
  const mayChange = (u: User) => u.id !== me.id && (me.role === "owner" || u.role !== "owner");
  const clear = () => { setSearch(""); setRole(""); setStatus(""); };

  return (
    <>
      <PageHead title="Users" sub="People who can sign in to this server. Edit them, set their role, or give them a new link.">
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
                  const lapsed = u.status === "invited" && !(u.invitation_expires_at && Date.parse(u.invitation_expires_at) > Date.now());
                  const [tone, icon, label] = lapsed ? ["warning", "alert", "Needs a new link"] as const : statusBadge[u.status];
                  return (
                    <tr key={u.id}>
                      <td><div className="row"><Avatar user={u} /><div><span className="primary-text">{displayName(u)}{u.id === me.id && <span className="muted"> (you)</span>}</span><div className="muted small">{u.username}{u.email ? `, ${u.email}` : ""}</div></div></div></td>
                      <td data-label="Role">{roleNames[u.role]}</td>
                      <td data-label="Status"><Badge tone={tone} icon={icon}>{label}</Badge></td>
                      <td data-label="Two-step">{u.mfa_enabled ? "On" : "Off"}</td>
                      <td data-label="Last active" className="num" title={dateTime(u.last_active_at)}>{relativeTime(u.last_active_at)}</td>
                      <td className="actions">
                        {u.id === me.id && <Link to="/account" className="button secondary compact">Your account</Link>}
                        {mayChange(u) && <div className="row">
                          <Button compact icon="edit" aria-label={`Edit ${displayName(u)}`} onClick={() => setOpen({ what: "edit", user: u })}>Edit</Button>
                          <Menu label={`Actions for ${displayName(u)}`} items={[
                            ...(u.status === "disabled" ? [] : [{ label: u.status === "invited" ? "New invitation link" : "New password link", icon: "link", onSelect: () => setOpen({ what: "link", user: u }) }]),
                            ...(u.status === "active" ? [{ label: "Disable account", icon: "failed", danger: true, onSelect: () => setOpen({ what: "toggle", user: u }) }] : []),
                            ...(u.status === "disabled" ? [{ label: "Enable account", icon: "check", onSelect: () => setOpen({ what: "toggle", user: u }) }] : []),
                            { label: "Delete user", icon: "trash", danger: true, onSelect: () => setOpen({ what: "delete", user: u }) },
                          ]} />
                        </div>}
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
      {open?.what === "edit" && <EditUser user={open.user} onClose={close} onSaved={(saved) => {
        toast("Changes saved");
        if (saved.role === "owner" && open.user.role !== "owner" && saved.status === "invited") setOpen({ what: "link", user: saved });
        else close();
        users.reload();
      }} />}
      {open?.what === "link" && <NewLink user={open.user} onClose={close} />}
      {open?.what === "toggle" && (open.user.status === "disabled" ? (
        <Confirm title="Enable account" action="Enable account" onClose={close}
          onConfirm={async () => { await api.patch(`/users/${open.user.id}`, { status: "active" }); toast("Account enabled"); }}>
          Let <strong>{displayName(open.user)}</strong> sign in again?
        </Confirm>
      ) : (
        <Confirm title="Disable account" action="Disable account" danger onClose={close}
          onConfirm={async () => { await api.patch(`/users/${open.user.id}`, { status: "disabled" }); toast("Account disabled"); }}>
          Disable <strong>{displayName(open.user)}</strong>? They are signed out everywhere and their active sessions end now. Nothing is deleted.
        </Confirm>
      ))}
      {open?.what === "delete" && (
        <Confirm title="Delete this user?" action="Delete user" danger onClose={close}
          onConfirm={async () => { await api.delete(`/users/${open.user.id}`); recheck(); toast("User deleted"); }}>
          <p><strong>{displayName(open.user)}</strong> ({open.user.username}) {open.user.status === "invited" ? "can no longer use the invitation." : "is signed out everywhere, active sessions end now, and the account is gone for good."}</p>
          <p>Computers stay added. Past sessions and the audit log keep the username. You can invite somebody with the same username again. They then have to be added to their groups again.</p>
          {open.user.status === "active" && <p>To keep somebody out only for a while, disable the account instead.</p>}
        </Confirm>
      )}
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

interface MadeLink { user: User; kind: "invitation" | "password"; token: string; expires_at: string; emailed: boolean; email_problem?: string }
type Way = "email" | "link";

/** How the link reaches the person, and what they do with it. Without a mail server there is one way, so nothing to choose. */
function WaySelect({ kind, way, onChange, email }: { kind: MadeLink["kind"]; way: Way; onChange: (w: Way) => void; email: string }) {
  const { info, user: me } = useSession();
  const sends = info.sends_email === true;
  const steps = kind === "invitation" ? "open it, choose a password, and sign in with the username" : "open it and choose a new password";
  return (
    <div className="field">
      <span className="label">How they get in</span>
      {sends && <Segmented<Way> label="How they get in" value={way} onChange={onChange} options={[["email", "Send by email"], ["link", "Give me a link"]]} />}
      <p className="muted small">
        {sends && way === "email"
          ? <>The server sends a link to {email.trim() ? <strong>{email.trim()}</strong> : "their email address"}. They {steps}.</>
          : <>You get a private link in the next step. Send it to them yourself, for example in a chat. They {steps}.</>}
        {" "}It works once, for 24 hours.
        {!sends && me.role === "owner" && " This server can send it by email when you set a mail server under Settings, Email."}
      </p>
    </div>
  );
}

function LinkDialog({ link, onClose }: { link: MadeLink; onClose: () => void }) {
  const invitation = link.kind === "invitation";
  const url = `${window.location.origin}/${invitation ? `invite#${link.token}/${link.user.username}` : `new-password#${link.token}`}`;
  return (
    <Dialog title={invitation ? "Invitation link" : "New password link"} onClose={onClose} footer={<Button variant="primary" onClick={onClose}>Done</Button>}>
      {link.emailed
        ? <p>The link went to <strong>{link.user.email}</strong>. You can also send it yourself.</p>
        : <p>Copy this link and send it to <strong>{displayName(link.user)}</strong> yourself, for example in a chat.</p>}
      {link.email_problem && <div className="banner warning" role="alert"><span>It could not be sent by email. {link.email_problem}</span></div>}
      <div className="secret"><span className="value long grow" data-testid={`${link.kind}-link`}>{url}</span><CopyButton value={url} label={`Copy ${link.kind} link`} /></div>
      <ol className="steps small">
        <li>They open the link and choose {invitation ? "a password" : "a new password"}.</li>
        <li>They sign in with the username <strong>{link.user.username}</strong>{link.user.email ? " or their email address" : ""} and that password.</li>
      </ol>
      <p className="muted">It works once, until {dateTime(link.expires_at)}, and is shown only now. If it gets lost, make a new one in this person's menu on the Users page.{invitation ? "" : " Their second step stays as it is."}</p>
    </Dialog>
  );
}

function Invite({ onClose }: { onClose: () => void }) {
  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [first, setFirst] = useState("");
  const [last, setLast] = useState("");
  const [way, setWay] = useState<Way>(useSession().info.sends_email === true ? "email" : "link");
  const [role, setRole] = useState<Role>("technician");
  const [made, setMade] = useState<MadeLink>();
  const { busy, error, run } = useAction();
  const invite = () => run(async () => {
    const { invitation_token: token, ...rest } = await api.post<Omit<MadeLink, "token" | "kind"> & { invitation_token: string }>("/users", {
      username: username.trim().toLowerCase(), role, ...(email.trim() ? { email: email.trim() } : {}), first_name: first, last_name: last, send_email: way === "email",
    });
    setMade({ ...rest, token, kind: "invitation" });
  });
  if (made) return <LinkDialog link={made} onClose={onClose} />;
  return (
    <Dialog title="Invite user" onClose={onClose} onSubmit={() => void invite()} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={username.trim().length < 2 || (way === "email" && !email.trim())}>{way === "email" ? "Send invitation" : "Create invitation link"}</Button></>
    }>
      <FormError error={error} />
      <Field label="Username" hint="They sign in with it. Lowercase letters, digits, dots, dashes and underscores. It cannot be changed later." error={error?.fields.username}>
        <input className="input" value={username} onChange={(e) => setUsername(e.target.value)} maxLength={63} autoCapitalize="none" spellCheck={false} required />
      </Field>
      <div className="form-grid">
        <Field label="First name (optional)" error={error?.fields.first_name}><input className="input" value={first} onChange={(e) => setFirst(e.target.value)} maxLength={64} /></Field>
        <Field label="Last name (optional)" error={error?.fields.last_name}><input className="input" value={last} onChange={(e) => setLast(e.target.value)} maxLength={64} /></Field>
      </div>
      <Field label={way === "email" ? "Email" : "Email (optional)"} hint="They can also sign in with it." error={error?.fields.email}>
        <input className="input" type="email" value={email} onChange={(e) => setEmail(e.target.value)} maxLength={254} required={way === "email"} />
      </Field>
      <RoleSelect value={role} onChange={setRole} />
      {(role === "technician" || role === "viewer") && <p className="muted small">After inviting, add them to a group so they can see its devices.</p>}
      <WaySelect kind="invitation" way={way} onChange={setWay} email={email} />
    </Dialog>
  );
}

/** A new link for somebody whose invitation got lost or ran out, or who forgot the password. */
function NewLink({ user, onClose }: { user: User; onClose: () => void }) {
  const kind = user.status === "invited" ? "invitation" : "password";
  const mails = useSession().info.sends_email === true && !!user.email;
  const [way, setWay] = useState<Way>(mails ? "email" : "link");
  const [made, setMade] = useState<MadeLink>();
  const { busy, error, run } = useAction();
  if (made) return <LinkDialog link={made} onClose={onClose} />;
  return (
    <Dialog title={kind === "invitation" ? "New invitation link" : "New password link"} onClose={onClose}
      onSubmit={() => void run(async () => setMade(await api.post<MadeLink>(`/users/${user.id}/link`, { send_email: way === "email" })))} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy}>{way === "email" ? "Send link" : "Create link"}</Button></>
    }>
      <FormError error={error} />
      <p>For <strong>{displayName(user)}</strong>. {kind === "invitation" ? "The invitation link from before stops working." : "Their old password works until they use the link. Then they are signed out everywhere."}</p>
      {mails ? <WaySelect kind={kind} way={way} onChange={setWay} email={user.email!} />
        : <p className="muted small">You get a private link in the next step. Send it to them yourself, for example in a chat. It works once, for 24 hours.</p>}
    </Dialog>
  );
}

function EditUser({ user, onClose, onSaved }: { user: User; onClose: () => void; onSaved: (saved: User) => void }) {
  const [first, setFirst] = useState(user.first_name ?? "");
  const [last, setLast] = useState(user.last_name ?? "");
  const [email, setEmail] = useState(user.email ?? "");
  const [role, setRole] = useState<Role>(user.role);
  const { busy, error, run } = useAction();
  const moved = email.trim() !== (user.email ?? "");
  const promoted = role === "owner" && user.role !== "owner";
  // Only what changed: a new role signs the person out, and a new address ends the open links.
  const change = {
    ...(first.trim() !== (user.first_name ?? "") ? { first_name: first } : {}), ...(last.trim() !== (user.last_name ?? "") ? { last_name: last } : {}),
    ...(moved || promoted ? { email: email.trim() } : {}), ...(role !== user.role ? { role } : {}),
  };
  const save = async () => {
    await run(async () => onSaved(await api.patch<User>(`/users/${user.id}`, change)));
  };
  return (
    <Dialog title={`Edit ${displayName(user)}`} onClose={onClose} onSubmit={() => void save()} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={Object.keys(change).length === 0}>Save changes</Button></>
    }>
      <FormError error={error} />
      <p className="muted small">Username <strong>{user.username}</strong>. It cannot be changed.</p>
      <div className="form-grid">
        <Field label="First name" error={error?.fields.first_name}><input className="input" value={first} onChange={(e) => setFirst(e.target.value)} maxLength={64} /></Field>
        <Field label="Last name" error={error?.fields.last_name}><input className="input" value={last} onChange={(e) => setLast(e.target.value)} maxLength={64} /></Field>
      </div>
      <Field label="Email" hint="They can also sign in with it." error={error?.fields.email}>
        <input className="input" type="email" value={email} onChange={(e) => setEmail(e.target.value)} maxLength={254} />
      </Field>
      {(moved || role !== user.role) && !promoted && user.status === "invited" && <div className="banner warning"><span>With this change the invitation link from before stops working. Make a new one afterwards.</span></div>}
      <RoleSelect value={role} onChange={setRole} />
      {promoted && <div className="banner warning"><span>An owner can do everything here, so they start fresh: their password, passkeys and second step are removed, and you give them a new invitation link next. Check that the email address above is really theirs.</span></div>}
      {role !== user.role && !promoted && user.status === "active" && <div className="banner warning"><span>Changing the role signs them out and ends their active sessions.</span></div>}
    </Dialog>
  );
}
