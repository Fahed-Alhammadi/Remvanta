import { useEffect, useRef, useState } from "react";
import { Icon } from "../../../console/src/icons";
import { appInfo, appSet, openLink, quit, removeHere, showLog, updateCheck, updateInstall, useCore, useDesk } from "../bridge";
import type { AppInfo } from "../bridge";
import { busy, sentence } from "../desk";
import { hasNotices, license, news, notices } from "../legal";
import { Confirm, mainPage, Switch, thisComputer } from "../ui";
import { aboutSections, canRemove, changelog, pieces, quitText, removeText, updateView, updateHint } from "./settings-logic";

type Page = "" | "about" | "news" | "license" | "notices";

function Tile({ icon, tone }: { icon: string; tone: string }) {
  return <span className={`tile ${tone}`}><Icon name={icon} size={16} /></span>;
}

/** The top of each page behind the main one. The keyboard and a screen reader follow to its title. */
function Back({ to, onBack, title }: { to: string; onBack: () => void; title: string }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus({ preventScroll: true }), []);
  return <header className="sub-head"><button className="button secondary compact" onClick={onBack} aria-label={`Back to ${to}`}>‹ {to}</button><h1 ref={heading} tabIndex={-1}>{title}</h1></header>;
}

function Text({ title, text, onBack }: { title: string; text: string; onBack: () => void }) {
  return <section className="page narrow"><Back to="About" onBack={onBack} title={title} /><pre className="panel legal" tabIndex={0}>{text}</pre></section>;
}

function Notices({ onBack }: { onBack: () => void }) {
  const [text, setText] = useState("");
  useEffect(() => { void notices().then(setText); }, []);
  return <Text title="Third-party licenses" text={text} onBack={onBack} />;
}

function Line({ text }: { text: string }) {
  return <>{pieces(text).map((piece, index) => (piece.bold ? <strong key={index}>{piece.text}</strong>
    : piece.guide ? <button key={index} className="link" onClick={() => openLink(piece.guide!)}>{piece.text}<span className="sr-only">, opens in your browser</span></button>
    : piece.text))}</>;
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

function About({ info, back, onBack, go }: { info: AppInfo; back: string; onBack: () => void; go: (page: Page) => void }) {
  const [copied, setCopied] = useState(false);
  const copy = () => void navigator.clipboard.writeText(info.version).then(() => { setCopied(true); window.setTimeout(() => setCopied(false), 2000); });
  return (
    <section className="page narrow">
      <Back to={back} onBack={onBack} title={`About ${info.name}`} />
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

/** Settings, and About behind it. `about`: the main page opened About itself, and Back leads there again. */
export function Settings({ about, onBack }: { about?: boolean; onBack: () => void }) {
  const core = useCore();
  const desk = useDesk();
  const { standing } = desk;
  const [page, setPage] = useState<Page>(about ? "about" : "");
  const [asking, setAsking] = useState<"" | "remove" | "quit">("");
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => { void appInfo().then(setInfo); }, []);
  // Each page opens at its top, wherever the one before was scrolled to.
  useEffect(() => { window.scrollTo(0, 0); }, [page]);
  if (!info) return null;
  if (page === "about") return <About info={info} back={about ? mainPage : "Settings"} onBack={about ? onBack : () => setPage("")} go={setPage} />;
  if (page === "news") return <News onBack={() => setPage("about")} />;
  if (page === "license") return <Text title="Software license" text={license} onBack={() => setPage("about")} />;
  if (page === "notices") return <Notices onBack={() => setPage("about")} />;

  const set = (name: "automatic_updates" | "start_with_computer" | "install_updates_alone", on: boolean) => { setInfo({ ...info, [name]: on }); void appSet(name, on).catch(() => void appInfo().then(setInfo)); };
  const byService = standing?.by_service === true;
  const own = canRemove(standing, core.state?.enrolled === true);
  const update = updateView(core.update);
  return (
    <section className="page narrow">
      <Back to={mainPage} onBack={onBack} title="Settings" />

      {info.can_start_with_computer && (
        <div className="panel rows">
          <label className="row-plain"><Tile icon="monitor" tone="blue" /><span className="row-title">Start {info.name} when I sign in to this computer</span>
            <Switch label={`Start ${info.name} when I sign in to this computer`} checked={info.start_with_computer} onChange={(on) => set("start_with_computer", on)} /></label>
        </div>
      )}
      {info.can_start_with_computer && !info.start_with_computer && !byService && <p className="muted small">Off: after a restart nobody can connect to this computer until you open {info.name} yourself.</p>}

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
      <p className="muted small">{updateHint(info.name, info.automatic_updates, info.install_updates_alone)}{byService && standing.kind !== "service_stopped" && standing.service_version && ` The service on ${thisComputer} runs version ${standing.service_version} and updates itself.`}</p>

      {standing?.verification_code && <>
        <div className="panel rows">
          <div className="row-plain"><Tile icon="shield" tone="blue" /><span className="row-title">Verification code</span><code>{standing.verification_code}</code></div>
        </div>
        <p className="muted small">Your server's web page shows the same code for {thisComputer}. If it shows another one, it is not {thisComputer}.</p>
      </>}

      <div className="panel rows">
        <button className="row-button" onClick={showLog}><Tile icon="clipboard" tone="grey" /><span className="row-title">Show log file</span><span className="row-end" aria-hidden="true">↗</span></button>
      </div>
      <div className="panel rows">
        {own && !busy(desk) && <button className="row-button" onClick={() => setAsking("remove")}><Tile icon="trash" tone="grey" /><span className="row-title">Remove this computer</span></button>}
        <button className="row-button" onClick={() => setAsking("quit")}><Tile icon="stop" tone="grey" /><span className="row-title">Quit {info.name}</span></button>
        <div role="status">{busy(desk) && <p className="row-plain muted">{sentence(desk)}</p>}</div>
      </div>
      <div className="panel rows">
        <button className="row-button" onClick={() => setPage("about")}><Tile icon="info" tone="dark" /><span className="row-title">About {info.name}</span><span className="row-end" aria-hidden="true">›</span></button>
      </div>

      {asking === "remove" && standing && <Confirm title="Remove this computer?" action="Remove" danger onClose={() => setAsking("")} text={removeText(thisComputer, standing)}
        onConfirm={() => { removeHere(); onBack(); }} />}
      {asking === "quit" && <Confirm title={`Quit ${info.name}?`} action="Quit" onClose={() => setAsking("")}
        text={quitText(info.name, thisComputer, standing, info.can_start_with_computer && info.start_with_computer)} onConfirm={quit} />}
    </section>
  );
}
