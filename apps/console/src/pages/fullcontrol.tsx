import { useId, useState } from "react";
import { api } from "../api";
import type { Policy } from "../api";
import { useSession } from "../session";
import { fullControl, fullControlLacks } from "../simple";
import { Button, Dialog, FormError, useAction, useToast } from "../ui";
import type { Checked } from "./readiness";

const TITLE = "Allow full control of your computers";

/** The policies of these computers that lack something, each once. */
export function lackingPolicies(checked: Checked[]): Policy[] {
  const used = new Map(checked.flatMap((c) => (c.policy ? [[c.policy.id, c.policy] as const] : [])));
  return [...used.values()].filter((p) => fullControlLacks(p).length > 0).sort((a, b) => a.name.localeCompare(b.name));
}

/** "a", "a and b", "a, b and c". */
function sentence(words: string[]): string {
  return words.length < 2 ? words.join("") : `${words.slice(0, -1).join(", ")} and ${words.at(-1)}`;
}

/** For each policy that lacks something: what it does not allow, and one button that allows it. */
export function AllowFullControl({ policies, reload }: { policies: Policy[]; reload: () => void }) {
  return policies.map((p) => <OnePolicy key={p.id} policy={p} reload={reload} />);
}

function OnePolicy({ policy, reload }: { policy: Policy; reload: () => void }) {
  const [asking, setAsking] = useState(false);
  const about = useId();
  return (
    <>
      <div className="banner info allow" role="note">
        <span className="grow" id={about}>The policy "{policy.name}" does not allow: {sentence(fullControlLacks(policy))}.</span>
        <Button compact aria-describedby={about} onClick={() => setAsking(true)}>{TITLE}</Button>
      </div>
      {asking && <Ask policy={policy} reload={reload} onClose={() => setAsking(false)} />}
    </>
  );
}

function Ask({ policy: p, reload, onClose }: { policy: Policy; reload: () => void; onClose: () => void }) {
  const { recheck } = useSession();
  const toast = useToast();
  const { busy, error, run } = useAction();
  const allow = async () => {
    const done = await run(async () => { await api.patch(`/policies/${p.id}`, fullControl(p), { "If-Match": String(p.revision) }); });
    // Also after a refusal: when someone else changed the policy, this window then says what it lacks now, and the person decides again.
    reload();
    if (!done) return;
    recheck();
    toast(`"${p.name}" allows full control`);
    onClose();
  };
  return (
    <Dialog title={TITLE} onClose={onClose} footer={
      <><Button onClick={onClose} data-autofocus>Cancel</Button><Button variant="primary" busy={busy} onClick={() => void allow()}>Allow</Button></>
    }>
      <FormError error={error} />
      <p>This changes the policy "{p.name}" and nothing else. It allows: {fullControlLacks(p).join(", ")}. Open sessions end.</p>
      <p>It cannot turn on "Allow access to this computer": that switch is on the computer itself.</p>
    </Dialog>
  );
}
