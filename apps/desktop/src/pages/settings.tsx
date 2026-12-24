import { useEffect, useState } from "react";
import { Icon } from "../../../console/src/icons";
import { appInfo, appSet, openLink, send, showLog, updateCheck, updateInstall, useCore } from "../bridge";
import type { AppInfo } from "../bridge";
import { hasNotices, license, news, notices } from "../legal";
import { aboutSections, changelog, updateView, updateHint } from "./settings-logic";

type Page = "" | "account" | "about" | "news" | "license" | "notices";

function Tile({ icon, tone }: { icon: string; tone: string }) {
  return <span className={`tile ${tone}`}><Icon name={icon} size={16} /></span>;
}

function Back({ to, onBack, title }: { to: string; onBack: () => void; title: string }) {
  return <header className="sub-head"><button className="button secondary compact" onClick={onBack} aria-label={`Back to ${to}`}>‹ {to}</button><h1>{title}</h1></header>;
}

function Switch({ label, checked, onChange }: { label: string; checked: boolean; onChange: (on: boolean) => void }) {
  return <input type="checkbox" role="switch" className="switch" aria-label={label} checked={checked} onChange={(e) => onChange(e.target.checked)} />;
}

/** Everything about the person's sign-in on their server. */
function Account({ onBack }: { onBack: () => void }) {
  const { state } = useCore();
  const user = state?.signed_in ? state.user : null;
  return (
    <section className="page narrow">
      <Back to="Settings" onBack={onBack} title="Account" />
      <div className="panel card">
        {user ? <>
          <div className="setting"><span className="setting-title">Name</span><span className="setting-value">{user.display_name || user.username}</span></div>
          <div className="setting"><span className="setting-title">User name</span><span className="setting-value">{user.username}</span></div>
          {user.role && <div className="setting"><span className="setting-title">Role</span><span className="setting-value">{user.role}</span></div>}
        </> : <div className="setting"><span className="setting-title">Not signed in</span></div>}
        <div className="setting"><span className="setting-title">Server</span><span className="setting-value">{state?.server}</span></div>
      </div>
      <p className="muted small">Your account lives on your server. An admin of the server changes or removes it in the web console.</p>
      <p>{user ? <button className="button secondary" onClick={() => void send({ cmd: "sign_out" })}>Sign out</button>
        : <button className="button primary" onClick={() => void send({ cmd: "sign_in" })}>Sign in</button>}</p>
    </section>
  );
}

function Text({ title, text, onBack }: { title: string; text: string; onBack: () => void }) {
  return <section className="page narrow"><Back to="About" onBack={onBack} title={title} /><pre className="panel legal" tabIndex={0}>{text}</pre></section>;
}

function Notices({ onBack }: { onBack: () => void }) {
  const [text, setText] = useState("");
  useEffect(() => { void notices().then(setText); }, []);
  return <Text title="Third-party licenses" text={text} onBack={onBack} />;
}

/** Bold between two pairs of stars; everything else as it is. */
function Line({ text }: { text: string }) {
  return <>{text.split("**").map((part, index) => (index % 2 ? <strong key={index}>{part}</strong> : part))}</>;
}

function News({ onBack }: { onBack: () => void }) {
  return (
    <section className="page narrow">
      <Back to="About" onBack={onBack} title="What's new" />
      <div className="news">
        {changelog(news).map((block, index) => block.kind === "heading" ? <h2 key={index}>{block.text}</h2>
          : block.kind === "paragraph" ? <p key={index}><Line text={block.text} /></p>
          : <ul key={index}>{block.items.map((item, at) => <li key={at}><Line text={item} /></li>)}</ul>)}
      </div>
    </section>
  );
}

function About({ info, go }: { info: AppInfo; go: (page: Page) => void }) {
  const [copied, setCopied] = useState(false);
  const copy = () => void navigator.clipboard.writeText(info.version).then(() => { setCopied(true); window.setTimeout(() => setCopied(false), 2000); });
  return (
    <section className="page narrow">
      <Back to="Settings" onBack={() => go("")} title={`About ${info.name}`} />
      <div className="brand-panel">
        <img className="brand-icon" src="/icon.png" alt="" width="72" height="72" />
        <p className="brand-name">{info.name}</p>
        <p className="brand-tag">Remote desktop for your own computers</p>
        <button className="brand-version" onClick={copy} aria-label={`Version ${info.version}. Copy it`}>Version {info.version}</button>
        <span className="sr-only" role="status">{copied ? "Version copied" : ""}</span>
        <p className="brand-by">{copied ? "Version copied" : "Developed by Fahed Alhammadi"}</p>
      </div>
      {aboutSections({ notices: hasNotices }).map((section) => (
        <div key={section.title}>
          <h2 className="section-title">{section.title}</h2>
          <div className="panel rows">
            {section.rows.map((row) => (
              <button key={row.title} className="row-button" onClick={() => (row.link ? openLink(row.link) : go(row.page!))}>
                <span className="row-icon"><Icon name={row.icon} size={18} /></span>
                <span className="row-title">{row.title}</span>
                {row.detail && <span className="muted">{row.detail}</span>}
                <span className="row-end" aria-hidden="true">{row.link ? "↗" : "›"}</span>
                {row.link && <span className="sr-only">, opens in your browser</span>}
              </button>
            ))}
          </div>
        </div>
      ))}
      <p className="about-foot">© {new Date().getFullYear()} Fahed Alhammadi</p>
    </section>
  );
}

export function Settings() {
  const core = useCore();
  const [page, setPage] = useState<Page>("");
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => { void appInfo().then(setInfo); }, []);
  // Each page opens at its top, wherever the one before was scrolled to.
  useEffect(() => { document.querySelector(".frame-page")?.scrollTo(0, 0); window.scrollTo(0, 0); }, [page]);
  if (!info || !core.state) return null;
  if (page === "account") return <Account onBack={() => setPage("")} />;
  if (page === "about") return <About info={info} go={setPage} />;
  if (page === "news") return <News onBack={() => setPage("about")} />;
  if (page === "license") return <Text title="Software license" text={license} onBack={() => setPage("about")} />;
  if (page === "notices") return <Notices onBack={() => setPage("about")} />;

  const set = (name: "automatic_updates" | "start_with_computer" | "install_updates_alone", on: boolean) => { setInfo({ ...info, [name]: on }); void appSet(name, on).catch(() => void appInfo().then(setInfo)); };
  const user = core.state.signed_in ? core.state.user : null;
  const name = user?.display_name || user?.username || "Not signed in";
  const update = updateView(core.update);
  return (
    <section className="page narrow">
      <h1>Settings</h1>
{core.state.server && (
              <button className="panel account-card" onClick={() => setPage("account")} aria-label={`Account: ${name}`}>
        <span className="avatar" aria-hidden="true">{user ? name.slice(0, 1).toUpperCase() : "?"}</span>
        <span className="account-text"><strong>{name}</strong><span className="muted small">{[user?.username, core.state.server].filter(Boolean).join(" · ")}</span></span>
        <span className="row-end" aria-hidden="true">›</span>
      </button>
      )}

      {info.can_start_with_computer && (
        <div className="panel rows">
          <label className="row-plain"><Tile icon="monitor" tone="blue" /><span className="row-title">Start {info.name} when I sign in to this computer</span>
            <Switch label={`Start ${info.name} when I sign in to this computer`} checked={info.start_with_computer} onChange={(on) => set("start_with_computer", on)} /></label>
        </div>
      )}
      {info.can_start_with_computer && !info.start_with_computer && <p className="muted small">Off: after a restart nobody can connect to this computer until you open {info.name} yourself.</p>}

      <div className="panel rows">
        <label className="row-plain"><Tile icon="refresh" tone="green" /><span className="row-title">Update automatically</span>
          <Switch label="Update automatically" checked={info.automatic_updates} onChange={(on) => set("automatic_updates", on)} /></label>
        {info.automatic_updates && (
          <label className="row-plain"><Tile icon="download" tone="green" /><span className="row-title">Install updates without asking</span>
            <Switch label="Install updates without asking" checked={info.install_updates_alone} onChange={(on) => set("install_updates_alone", on)} /></label>
        )}
        <div className="row-plain"><Tile icon="download" tone="grey" />
          <span className="row-title">Version {info.version}{update.text && <span className={`row-note ${update.bad ? "bad" : ""}`} role="status">{update.text}</span>}</span>
          {update.action === "check" && <button className="button secondary compact" onClick={updateCheck}>Check for updates</button>}
          {update.action === "restart" && <button className="button primary compact" onClick={updateInstall}>Restart to update</button>}
          {update.action === "retry" && <button className="button secondary compact" onClick={updateInstall}>Try it again</button>}
          {update.action === "download" && <button className="button secondary compact" onClick={() => openLink("releases")}>Open the download page</button>}
        </div>
      </div>
      <p className="muted small">{updateHint(info.name, info.automatic_updates, info.install_updates_alone)}</p>

      <div className="panel rows">
        <button className="row-button" onClick={showLog}><Tile icon="clipboard" tone="grey" /><span className="row-title">Show log file</span><span className="row-end" aria-hidden="true">↗</span></button>
      </div>
      <div className="panel rows">
        <button className="row-button" onClick={() => setPage("about")}><Tile icon="info" tone="dark" /><span className="row-title">About {info.name}</span><span className="row-end" aria-hidden="true">›</span></button>
      </div>
    </section>
  );
}
