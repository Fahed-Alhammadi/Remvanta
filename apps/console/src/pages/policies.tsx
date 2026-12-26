import { useState } from "react";
import { api } from "../api";
import type { Capability, Policy, PolicyInput } from "../api";
import { capabilityNames, capabilityOrder } from "../format";
import { useLoad } from "../hooks";
import { Badge, Button, Check, Dialog, Empty, Field, FormError, LoadError, PageHead, SkeletonRows, StaleNote, useAction, useToast } from "../ui";

const capabilityHelp: Record<Capability, string> = {
  view: "See the screen. Every session includes this.",
  control: "Use the keyboard and mouse.",
  clipboard: "Copy and paste text between the two computers.",
  files: "Send files to the computer.",
  browse: "Look at its disk, fetch files and choose where one is saved: everything the person signed in there may open. Needs control and sending files as well.",
  audio: "Hear the computer's sound.",
  restart: "Restart the computer and reconnect.",
};

export function Policies() {
  const toast = useToast();
  const policies = useLoad(() => api.all<Policy>("/policies"), []);
  const [editing, setEditing] = useState<Policy | "new">();
  return (
    <>
      <PageHead title="Policies" sub="A policy is the most a session may be allowed. The person at the device can always approve less.">
        <Button variant="primary" icon="plus" onClick={() => setEditing("new")}>New policy</Button>
      </PageHead>
      <StaleNote show={policies.stale} retry={policies.reload} />
      <div className="panel">
        {policies.error && !policies.data ? <LoadError error={policies.error} retry={policies.reload} /> : policies.data?.length === 0 ? (
          <Empty icon="shield" title="No policies yet" action={<Button variant="primary" icon="plus" onClick={() => setEditing("new")}>New policy</Button>} />
        ) : (
          <div className="table-wrap">
            <table className="cards">
              <thead><tr><th>Policy</th><th>Allows</th><th>Longest session</th><th>Groups</th><th>Revision</th><th className="actions"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {!policies.data ? <SkeletonRows columns={6} rows={2} /> : policies.data.map((p) => (
                  <tr key={p.id}>
                    <td><span className="primary-text">{p.name}</span></td>
                    <td data-label="Allows"><div className="chips">{capabilityOrder.filter((c) => p.allowed_capabilities.includes(c)).map((c) => <Badge key={c}>{capabilityNames[c]}</Badge>)}{p.unattended_allowed && <Badge tone="warning">Unattended</Badge>}</div></td>
                    <td data-label="Longest session" className="num">{Math.round(p.max_session_seconds / 60)} min</td>
                    <td data-label="Groups" className="num">{p.group_count}</td>
                    <td data-label="Revision" className="num">{p.revision}</td>
                    <td className="actions"><Button compact icon="edit" onClick={() => setEditing(p)}>Edit</Button></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
      {editing && <EditPolicy policy={editing === "new" ? undefined : editing} onClose={() => setEditing(undefined)}
        onSaved={(created) => { policies.reload(); toast(created ? "Policy created" : "Policy saved"); }} onStale={policies.reload} />}
    </>
  );
}

function EditPolicy({ policy, onClose, onSaved, onStale }: { policy?: Policy; onClose: () => void; onSaved: (created: boolean) => void; onStale: () => void }) {
  const [name, setName] = useState(policy?.name ?? "");
  const [caps, setCaps] = useState<Capability[]>(policy?.allowed_capabilities ?? ["view"]);
  const [minutes, setMinutes] = useState(String(Math.round((policy?.max_session_seconds ?? 28800) / 60)));
  const [timeout, setAnswerTime] = useState(String(policy?.approval_timeout_seconds ?? 60));
  const [unattended, setUnattended] = useState(policy?.unattended_allowed ?? false);
  const [unattendedClipboard, setUnattendedClipboard] = useState(policy?.unattended_clipboard_allowed ?? true);
  const [confirming, setConfirming] = useState(false);
  const { busy, error, run } = useAction();
  const m = Number(minutes);
  const t = Number(timeout);
  const minutesBad = !Number.isInteger(m) || m < 1 || m > 480;
  const timeoutBad = !Number.isInteger(t) || t < 15 || t > 60;

  const save = async () => {
    // Unattended access from a browser is not built yet, so that setting stays as it is.
    const body: PolicyInput = {
      name: name.trim(), allowed_capabilities: capabilityOrder.filter((c) => caps.includes(c)),
      unattended_allowed: unattended, browser_unattended_allowed: policy?.browser_unattended_allowed ?? false,
      unattended_clipboard_allowed: unattendedClipboard,
      max_session_seconds: m * 60, approval_timeout_seconds: t,
    };
    const ok = await run(async () => {
      await (policy ? api.patch(`/policies/${policy.id}`, body, { "If-Match": String(policy.revision) }) : api.post("/policies", body));
    });
    setConfirming(false);
    if (ok) {
      onSaved(!policy);
      onClose();
    }
  };
  const submit = () => {
    if (policy && policy.group_count > 0) setConfirming(true);
    else void save();
  };

  return (
    <Dialog size="wide" title={policy ? `Edit ${policy.name}` : "New policy"} onClose={onClose} onSubmit={submit} footer={
      confirming ? (
        <><span className="grow">This policy may end active sessions. Save it?</span><Button onClick={() => setConfirming(false)} autoFocus>Cancel</Button><Button variant="primary" busy={busy} onClick={() => void save()}>Save changes</Button></>
      ) : (
        <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" busy={busy} disabled={!name.trim() || minutesBad || timeoutBad}>{policy ? "Save changes" : "Create policy"}</Button></>
      )
    }>
      <FormError error={error} />
      {error?.code === "CHANGED" && <Button icon="refresh" onClick={() => { onStale(); onClose(); }}>Close and reload</Button>}
      <Field label="Name" error={error?.fields.name}><input className="input" value={name} onChange={(e) => setName(e.target.value)} maxLength={64} required /></Field>
      <fieldset className="stack-sm fieldset">
        <legend className="label">A session may</legend>
        {capabilityOrder.map((c) => (
          <Check key={c} label={capabilityNames[c]!} hint={capabilityHelp[c]} checked={caps.includes(c)} disabled={c === "view"}
            onChange={(on) => setCaps(on ? [...caps, c] : caps.filter((x) => x !== c))} />
        ))}
      </fieldset>
      <fieldset className="stack-sm fieldset">
        <legend className="label">Unattended access</legend>
        <Check label="Allow sessions that nobody at the device answers"
          hint="Computers reached by RDP or VNC need this, because nobody there is asked. For a computer with the Remvanta app it also has to be turned on at that computer, by someone sitting at it. The person who connects always needs two-step sign-in."
          checked={unattended} onChange={setUnattended} />
        <Check label="Let those sessions use the clipboard"
          hint="On by default. Nobody is at the device to see its clipboard being read. Turn this off to keep the clipboard for sessions a person approves. It only matters when the clipboard is allowed above."
          checked={unattendedClipboard} disabled={!unattended || !caps.includes("clipboard")} onChange={setUnattendedClipboard} />
      </fieldset>
      <div className="cap-grid">
        <Field label="Longest session, in minutes" hint="1 to 480. The session ends when the time is up." error={minutesBad ? "A whole number from 1 to 480." : error?.fields.max_session_seconds}>
          <input className="input num" inputMode="numeric" value={minutes} onChange={(e) => setMinutes(e.target.value)} aria-invalid={minutesBad} />
        </Field>
        <Field label="Time to answer a request, in seconds" hint="15 to 60. No answer means no." error={timeoutBad ? "A whole number from 15 to 60." : error?.fields.approval_timeout_seconds}>
          <input className="input num" inputMode="numeric" value={timeout} onChange={(e) => setAnswerTime(e.target.value)} aria-invalid={timeoutBad} />
        </Field>
      </div>
      {policy && <p className="muted small">Revision {policy.revision}, used by {policy.group_count} {policy.group_count === 1 ? "group" : "groups"}. Saving makes a new revision.</p>}
    </Dialog>
  );
}
