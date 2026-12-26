import { useState } from "react";
import { api } from "../api";
import type { Device, Group, JoinRequest, Settings } from "../api";
import { platformNames, relativeTime } from "../format";
import { useLoad } from "../hooks";
import type { Loaded } from "../hooks";
import { Button, Field, FormError, useAction, useToast } from "../ui";

export interface Joins { items: JoinRequest[]; allowed: boolean; address: string }

/** The computers that ask to be added. For owners and admins. `adding`: the window for adding one is open, which makes room for it on the server. */
export function useJoins(wanted: boolean, refreshMs: number, adding = false): Loaded<Joins> {
  return useLoad(() => (wanted ? api.get<Joins>(`/join-requests${adding ? "?adding=true" : ""}`) : Promise.resolve({ items: [], allowed: true, address: "" })), [wanted], refreshMs);
}

/** One computer that asks. The answer is for the code that was shown here, so another request can never get it. */
export function JoinCard({ request: r, groups, onDone }: { request: JoinRequest; groups: Group[]; onDone: (added?: Device) => void }) {
  const [group, setGroup] = useState("");
  const accept = useAction();
  const reject = useAction();
  const toast = useToast();
  const chosen = group || groups[0]?.id;
  const system = [platformNames[r.platform], r.os_version].filter(Boolean).join(" · ");
  return (
    <section className="panel panel-body stack-sm join" aria-label={`${r.name} wants to join`}>
      <p className="muted small">New computer. It calls itself:</p>
      <div className="row-wrap">
        <div className="grow">
          <h2 className="break">{r.name}</h2>
          <p className="muted small break">{system} · Remvanta {r.agent_version}</p>
          <p className="muted small break">From {r.through_proxy ? "a computer behind your proxy" : r.ip} · {relativeTime(r.created_at)}</p>
          {r.through_proxy && <p className="muted small">To see its address here, set REMVANTA_TRUSTED_PROXIES on the server.</p>}
        </div>
        <div className="join-code"><span className="muted small">Code</span><strong className="mono" data-testid="join-code">{r.code}</strong></div>
      </div>
      <p>Accept it only when the computer shows the same code. Its name and system are only what it says about itself.</p>
      {groups.length > 1 && (
        <Field label="Group">
          <select className="select" value={chosen} onChange={(e) => setGroup(e.target.value)}>
            {groups.map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
          </select>
        </Field>
      )}
      <FormError error={accept.error ?? reject.error} />
      <div className="row end">
        <Button busy={reject.busy} disabled={accept.busy} onClick={() => void reject.run(async () => {
          await api.post(`/join-requests/${r.id}/reject`, { code: r.code });
          toast(`${r.name} was rejected`);
          onDone();
        })}>Reject</Button>
        <Button variant="primary" busy={accept.busy} disabled={reject.busy} onClick={() => void accept.run(async () => {
          const added = await api.post<Device>(`/join-requests/${r.id}/accept`, { code: r.code, ...(chosen ? { group_id: chosen } : {}) });
          toast(`${added.name} was added`);
          onDone(added);
        })}>Accept</Button>
      </div>
    </section>
  );
}

/** Said where new computers may not ask, with the switch that lets them. */
export function JoinsOff({ onChanged }: { onChanged: () => void }) {
  const { busy, error, run } = useAction();
  return (
    <div className="stack-sm">
      <FormError error={error} />
      <div className="banner warning" role="note">
        <span className="grow">New computers may not ask to be added right now.</span>
        <Button compact busy={busy} onClick={() => void run(async () => {
          const { devices } = await api.get<Settings>("/settings");
          await api.put("/settings/devices", { allow_requests: true }, { "If-Match": String(devices.revision) });
          onChanged();
        })}>Allow new computers to ask</Button>
      </div>
    </div>
  );
}
