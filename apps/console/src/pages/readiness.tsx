import { api } from "../api";
import type { Device, Group, Policy } from "../api";
import { platformNames } from "../format";
import { useLoad } from "../hooks";
import { listed, missing, remarks } from "../readiness";
import type { Missing } from "../readiness";
import { useSession } from "../session";
import { Badge, Empty, Link, LoadError, PageHead, StaleNote } from "../ui";
import { AllowFullControl, lackingPolicies } from "./fullcontrol";

export interface Checked { device: Device; missing: Missing[]; remarks: string[]; policy?: Policy }

/** One computer against the policy of its group. */
export function check(device: Device, appVersion: string, groups: Group[], policies: Policy[]): Checked {
  const group = groups.find((g) => g.id === device.group_id);
  const policy = policies.find((p) => p.id === group?.policy_id);
  return { device, missing: missing(device, { appVersion, policy }), remarks: remarks(device), policy };
}

/** Every computer with what it lacks. For owners and admins: the policies are part of it, and nobody else may read them. */
export function useReadiness(refreshMs: number) {
  const { info, isAdmin } = useSession();
  return useLoad(async (): Promise<Checked[]> => {
    if (!isAdmin) return [];
    const [devices, groups, policies] = await Promise.all([api.all<Device>("/devices"), api.all<Group>("/groups"), api.all<Policy>("/policies")]);
    return listed(devices).map((device) => check(device, info.apps?.[device.platform] ?? "", groups, policies));
  }, [isAdmin, JSON.stringify(info.apps)], refreshMs);
}

/** What one computer lacks, and where that is put right. */
export function MissingList({ checked }: { checked: Checked }) {
  return (
    <>
      {checked.missing.length > 0 && (
        <ul className="lacks">
          {checked.missing.map((m) => (
            <li key={m.code}>
              <span className="primary-text">{m.title}</span>
              <span className="muted small">{m.fix}{m.on === "server" && m.code !== "rule_unknown" && <> <Link to="/policies" className="link">Policies</Link></>}</span>
            </li>
          ))}
        </ul>
      )}
      {checked.remarks.map((r) => <p key={r} className="muted small">{r}</p>)}
    </>
  );
}

export function ReadyBadge({ checked }: { checked: Checked }) {
  const n = checked.missing.length;
  return n === 0 ? <Badge tone="success" icon="check">Ready</Badge> : <Badge tone="warning" icon="alert">{n === 1 ? "1 thing to do" : `${n} things to do`}</Badge>;
}

export function Readiness() {
  const list = useReadiness(10000);
  const all = list.data;
  const ready = all?.filter((c) => c.missing.length === 0).length ?? 0;
  // What needs a person comes first.
  const sorted = [...(all ?? [])].sort((a, b) => Number(!a.missing.length) - Number(!b.missing.length) || a.device.name.localeCompare(b.device.name));
  return (
    <>
      <nav className="crumbs" aria-label="Breadcrumb"><Link to="/devices">Devices</Link><span aria-hidden="true">/</span><span>Ready to be reached</span></nav>
      <PageHead title="Ready to be reached" sub={all?.length ? `${ready} of ${all.length} ${all.length === 1 ? "computer" : "computers"} can be used from here with nobody there, as far as this server knows.` : "Which computers can be used from here with nobody there."} />
      <StaleNote show={list.stale} retry={list.reload} />
      <AllowFullControl policies={lackingPolicies(all ?? [])} reload={list.reload} />
      {list.error && !all ? <div className="panel"><LoadError error={list.error} retry={list.reload} /></div>
        : !all ? <div className="panel panel-body" aria-busy="true"><span className="skeleton w2" /></div>
        : all.length === 0 ? <div className="panel"><Empty icon="monitor" title="No devices yet" action={<Link to="/devices" className="button secondary">Go to Devices</Link>}>Add a computer first.</Empty></div>
        : sorted.map((c) => (
          <section key={c.device.id} className="panel panel-body stack-sm" aria-label={c.device.name}>
            <div className="row row-wrap">
              <h2 className="grow break"><Link to={`/devices/${c.device.id}`} className="link plain">{c.device.name}</Link></h2>
              <span className="muted small">{platformNames[c.device.platform]}</span>
              <ReadyBadge checked={c} />
            </div>
            <MissingList checked={c} />
          </section>
        ))}
      <p className="muted small">Repair the computers while you can still go to them. The list changes by itself about half a minute after a change. It cannot see everything: try a restart and the lock screen once on each computer.</p>
    </>
  );
}
