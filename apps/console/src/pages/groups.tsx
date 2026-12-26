import { useEffect, useState } from "react";
import { api } from "../api";
import type { Capability, Group, GroupMember, Policy, User } from "../api";
import { capabilityNames, capabilityOrder } from "../format";
import { useLoad } from "../hooks";
import { displayName, roleNames, useSession } from "../session";
import { Button, Check, Confirm, Dialog, Empty, Field, FormError, Link, LoadError, Menu, PageHead, SearchField, SkeletonRows, StaleNote, useAction, useToast } from "../ui";

export function Groups() {
  const toast = useToast();
  const { recheck } = useSession();
  const groups = useLoad(() => api.all<Group>("/groups"), []);
  const policies = useLoad(() => api.all<Policy>("/policies"), []);
  const [search, setSearch] = useState("");
  const [editing, setEditing] = useState<Group | "new">();
  const [members, setMembers] = useState<Group>();
  const [deleting, setDeleting] = useState<Group>();
  const policyName = new Map((policies.data ?? []).map((p) => [p.id, p.name]));
  const shown = (groups.data ?? []).filter((g) => g.name.toLowerCase().includes(search.trim().toLowerCase()));

  return (
    <>
      <PageHead title="Groups" sub="A group holds devices, the people who may use them, and one policy.">
        <Button variant="primary" icon="plus" onClick={() => setEditing("new")}>New group</Button>
      </PageHead>
      <StaleNote show={groups.stale} retry={groups.reload} />
      <div className="panel">
        <div className="filters"><SearchField value={search} onChange={setSearch} label="Search group name" /></div>
        {groups.error && !groups.data ? <LoadError error={groups.error} retry={groups.reload} /> : groups.data && shown.length === 0 ? (
          <Empty icon="search" title="No matching groups" action={<Button onClick={() => setSearch("")}>Clear search</Button>} />
        ) : (
          <div className="table-wrap">
            <table className="cards">
              <thead><tr><th>Group</th><th>Devices</th><th>Members</th><th>Policy</th><th className="actions"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {!groups.data ? <SkeletonRows columns={5} /> : shown.map((g) => (
                  <tr key={g.id}>
                    <td><span className="primary-text">{g.name}</span>{g.description && <div className="muted small">{g.description}</div>}</td>
                    <td data-label="Devices" className="num"><Link to={`/devices?group=${g.id}`} className="link">{g.device_count}</Link></td>
                    <td data-label="Members" className="num"><button type="button" className="link" onClick={() => setMembers(g)}>{g.member_count}</button></td>
                    <td data-label="Policy">{policyName.get(g.policy_id) ?? ""}</td>
                    <td className="actions">
                      <Menu label={`Actions for ${g.name}`} items={[
                        { label: "Edit group", icon: "edit", onSelect: () => setEditing(g) },
                        { label: "Manage members", icon: "users", onSelect: () => setMembers(g) },
                        { label: "Delete group", icon: "trash", danger: true, disabled: g.device_count > 0 && "Move or revoke this group's devices first.", onSelect: () => setDeleting(g) },
                      ]} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
      {editing && <EditGroup group={editing === "new" ? undefined : editing} policies={policies.data ?? []} onClose={() => setEditing(undefined)}
        onSaved={(created) => { groups.reload(); recheck(); toast(created ? "Group created" : "Changes saved"); }} />}
      {members && <Members group={members} onClose={() => setMembers(undefined)} onSaved={() => { groups.reload(); toast("Members saved"); }} />}
      {deleting && (
        <Confirm title="Delete group" action="Delete group" danger onClose={() => setDeleting(undefined)}
          onConfirm={async () => { await api.delete(`/groups/${deleting.id}`); groups.reload(); recheck(); toast("Group deleted"); }}>
          Delete <strong>{deleting.name}</strong>? Its members lose nothing else, but the group cannot be brought back.
        </Confirm>
      )}
    </>
  );
}

function EditGroup({ group, policies, onClose, onSaved }: { group?: Group; policies: Policy[]; onClose: () => void; onSaved: (created: boolean) => void }) {
  const [name, setName] = useState(group?.name ?? "");
  const [description, setDescription] = useState(group?.description ?? "");
  const [policy, setPolicy] = useState(group?.policy_id ?? "");
  const { busy, error, run } = useAction();
  useEffect(() => {
    if (!policy && policies[0]) setPolicy((policies.find((p) => p.name === "Standard" || p.name === "Restricted") ?? policies[0]).id);
  }, [policies, policy]);
  const save = async () => {
    const body = { name: name.trim(), description: description.trim(), policy_id: policy };
    if (await run(async () => { await (group ? api.patch(`/groups/${group.id}`, body) : api.post("/groups", body)); })) {
      onSaved(!group);
      onClose();
    }
  };
  return (
    <Dialog title={group ? "Edit group" : "New group"} onClose={onClose} onSubmit={() => void save()} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={!name.trim() || !policy}>{group ? "Save changes" : "Create group"}</Button></>
    }>
      <FormError error={error} />
      <Field label="Name" error={error?.fields.name}><input className="input" value={name} onChange={(e) => setName(e.target.value)} maxLength={64} required /></Field>
      <Field label="Description (optional)" error={error?.fields.description}><input className="input" value={description} onChange={(e) => setDescription(e.target.value)} maxLength={256} /></Field>
      <Field label="Policy" hint={group ? "Changing the policy ends this group's active sessions." : "The most a session with these devices may be allowed to do."} error={error?.fields.policy_id}>
        <select className="select" value={policy} onChange={(e) => setPolicy(e.target.value)}>
          {policies.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
      </Field>
    </Dialog>
  );
}

/** Who may use the group's devices, and what each person may ask for. */
function Members({ group, onClose, onSaved }: { group: Group; onClose: () => void; onSaved: () => void }) {
  const loaded = useLoad(async () => {
    const [members, users] = await Promise.all([api.get<{ items: GroupMember[] }>(`/groups/${group.id}/members`), api.all<User>("/users")]);
    return { members: members.items, users };
  }, [group.id]);
  const [members, setMembers] = useState<GroupMember[]>();
  const [adding, setAdding] = useState("");
  const { busy, error, run } = useAction();
  useEffect(() => { if (loaded.data && !members) setMembers(loaded.data.members); }, [loaded.data, members]);
  const users = new Map((loaded.data?.users ?? []).map((u) => [u.id, u]));
  const candidates = (loaded.data?.users ?? []).filter((u) => u.status !== "disabled" && u.role !== "auditor" && !members?.some((m) => m.user_id === u.id));
  const toggle = (id: string, cap: Capability, on: boolean) =>
    setMembers((list) => list?.map((m) => (m.user_id === id ? { ...m, capabilities: on ? [...m.capabilities, cap] : m.capabilities.filter((c) => c !== cap) } : m)));
  const save = async () => {
    if (await run(async () => { await api.put(`/groups/${group.id}/members`, { items: members }); })) {
      onSaved();
      onClose();
    }
  };
  return (
    <Dialog size="side" title={`Members of ${group.name}`} onClose={onClose} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" busy={busy} disabled={!members} onClick={() => void save()}>Save members</Button></>
    }>
      <p className="muted">Owners and admins reach every device and are not listed here. A member gets the boxes ticked below, never more than the group's policy allows. Removing someone or unticking a box ends their active sessions here.</p>
      <FormError error={error ?? loaded.error} />
      {members && (
        <>
          <div className="row">
            <select className="select" aria-label="User to add" value={adding} onChange={(e) => setAdding(e.target.value)}>
              <option value="">Choose a user to add</option>
              {candidates.map((u) => <option key={u.id} value={u.id}>{displayName(u)} ({roleNames[u.role]})</option>)}
            </select>
            <Button icon="plus" disabled={!adding} onClick={() => { setMembers([...members, { user_id: adding, capabilities: ["view"] }]); setAdding(""); }}>Add</Button>
          </div>
          {members.length === 0 ? <Empty icon="users" title="No members yet">Add a user to let them see this group's devices.</Empty> : (
            <div>
              {members.map((m) => {
                const u = users.get(m.user_id);
                const viewer = u?.role === "viewer";
                return (
                  <div key={m.user_id} className="member">
                    <div className="row">
                      <div className="grow"><h3>{u ? displayName(u) : "Unknown user"}</h3><span className="muted small">{u ? roleNames[u.role] : ""}{viewer ? ". Viewers only ever view." : ""}</span></div>
                      <Button compact variant="danger-quiet" onClick={() => setMembers(members.filter((x) => x.user_id !== m.user_id))}>Remove</Button>
                    </div>
                    <div className="cap-grid">
                      {capabilityOrder.map((c) => (
                        <Check key={c} label={capabilityNames[c]!} checked={m.capabilities.includes(c)} disabled={viewer && c !== "view"} onChange={(on) => toggle(m.user_id, c, on)} />
                      ))}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </>
      )}
    </Dialog>
  );
}
