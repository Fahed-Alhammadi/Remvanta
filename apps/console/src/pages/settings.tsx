import { api } from "../api";
import type { Overview } from "../api";
import { useLoad } from "../hooks";
import { useSession } from "../session";
import { Badge, PageHead } from "../ui";

/** What this server is. These values are set where the server is installed, so they are read-only here. */
export function Settings() {
  const { info } = useSession();
  const overview = useLoad(() => api.get<Overview>("/overview"), []);
  const relay = overview.data?.health?.relay;
  return (
    <>
      <PageHead title="Settings" sub="How this server is set up." />
      <section className="panel" aria-labelledby="general">
        <div className="panel-head"><h2 id="general">General</h2></div>
        <dl className="facts">
          <dt>Organization</dt><dd>{info.organization}<span className="muted small">Set with REMVANTA_ORGANIZATION in the server's .env file.</span></dd>
          <dt>Address</dt><dd className="mono">{window.location.origin}</dd>
          <dt>Server version</dt><dd className="num">{info.version}</dd>
          <dt>Protocol</dt><dd className="num">Version {info.protocol}. Apps need version {info.min_supported_protocol} or newer.</dd>
          <dt>Two-step sign-in</dt><dd>Required for owners and admins.</dd>
          <dt>Relay</dt><dd>{relay === "ok" ? <Badge tone="success" icon="check">Working</Badge> : relay ? <Badge tone="danger" icon="failed">Not reachable</Badge> : <span className="muted">Checking</span>}
            <span className="muted small">Carries sessions that cannot connect directly. It never sees their content.</span></dd>
        </dl>
      </section>
    </>
  );
}
