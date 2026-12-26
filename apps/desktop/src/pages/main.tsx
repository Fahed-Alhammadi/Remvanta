import { useEffect, useRef, useState } from "react";
import { addHere, permissionAsk, permissions, send, serviceRepair, serviceSwitch, useCore } from "../bridge";
import type { Permissions, Standing } from "../bridge";
import { Confirm, Switch, thisComputer } from "../ui";
import { view } from "./main-logic";
import type { Repair } from "./main-logic";

/** What the system allows the app, looked at again and again: the person answers in the system's own window. */
function usePermissions(): [Permissions | null, () => void] {
  const [held, setHeld] = useState<Permissions | null>(null);
  const look = () => void permissions().then(setHeld).catch(() => undefined);
  useEffect(() => {
    look();
    window.addEventListener("focus", look);
    const timer = window.setInterval(look, 5000);
    return () => { window.removeEventListener("focus", look); window.clearInterval(timer); };
  }, []);
  return [held, look];
}

/** The one button that helps, and what became of pressing it. */
function RepairPanel({ repair, standing, onAsked }: { repair: Repair; standing: Standing; onAsked: () => void }) {
  const { error } = useCore();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const pressed = useRef(false);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  // The core's answer comes as an event. One from before the press is not about it.
  const said = failed || (pressed.current && error?.message) || "";
  useEffect(() => { if (said) setBusy(false); }, [said]);
  // Until the page changes the button stays off, but not for ever.
  const settle = (ms: number) => { window.clearTimeout(timer.current); timer.current = window.setTimeout(() => setBusy(false), ms); };
  const press = () => {
    pressed.current = true;
    setBusy(true);
    setFailed("");
    const no = (why: unknown) => { setFailed(String(why)); setBusy(false); };
    if (repair.what === "service") serviceRepair().then(() => settle(10000), no);
    else if (repair.what === "again") addHere(standing.server, standing.access, standing.by_service).then(() => settle(10000), no);
    else if (repair.what === "screen" || repair.what === "control") permissionAsk(repair.what).then(() => { setBusy(false); onAsked(); }, no);
    else send({ cmd: "handover" }).then(() => settle(60000), no);
  };
  const administrator = repair.what === "service" || repair.what === "finish" || repair.what === "setup" || (repair.what === "again" && standing.by_service);
  return (
    <section className="panel repair" aria-label="What you can do">
      <p>{repair.why}</p>
      {said && <p className="banner danger" role="alert">{said}</p>}
      <button className="button primary" disabled={busy} onClick={press}>{busy && administrator ? "Waiting for the administrator…" : repair.label}</button>
    </section>
  );
}

/**
 * A switch that shows what was asked for until the answer is there. When an administrator
 * says no it goes back, and the reason is said.
 */
function SwitchRow({ title, on, byService, confirm, change, onFailed }: {
  title: string; on: boolean; byService: boolean; confirm: boolean; change: (on: boolean) => Promise<void>; onFailed: (why: string) => void;
}) {
  const [wanted, setWanted] = useState<boolean | null>(null);
  const [asking, setAsking] = useState(false);
  useEffect(() => { if (wanted === on) setWanted(null); }, [wanted, on]);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const set = (next: boolean) => {
    onFailed("");
    setWanted(next);
    window.clearTimeout(timer.current);
    // Done, but nothing changed: show again how it really stands.
    change(next).then(() => { timer.current = window.setTimeout(() => setWanted(null), 10000); }, (why) => { setWanted(null); onFailed(String(why)); });
  };
  return (
    <div className="row-plain">
      <span className="row-title">{title}{byService && wanted !== null && <span className="row-note" role="status">Waiting for the administrator…</span>}</span>
      <Switch label={title} checked={wanted ?? on} disabled={byService && wanted !== null} onChange={(next) => (next && confirm ? setAsking(true) : set(next))} />
      {asking && <Confirm title="Allow access to this computer?" action="Allow access" onClose={() => setAsking(false)} onConfirm={() => set(true)}
        text={`People your server allows can then see and use ${thisComputer} without anyone here saying yes.`} />}
    </div>
  );
}

/** The page of a computer that was added: how it stands, and what can be changed here. */
export function MainPage({ standing }: { standing: Standing }) {
  const [held, look] = usePermissions();
  const [failed, setFailed] = useState("");
  const page = view(standing, held, thisComputer);
  const change = (name: "access" | "files", on: boolean) => {
    if (standing.by_service) return serviceSwitch(name === "access" ? "unattended" : "files", on);
    return send({ cmd: name === "access" ? "set_unattended" : "set_files", enabled: on });
  };
  return (
    <div className="stack">
      <div className={`page-top standing ${page.tone}`} role="status">
        <h1 tabIndex={-1}>{page.title}</h1>
        {page.lead && <p className="muted">{page.lead}</p>}
      </div>
      {page.problem && <p className="banner danger" role="alert">{page.problem}</p>}
      {page.repair && <RepairPanel key={page.repair.what} repair={page.repair} standing={standing} onAsked={look} />}
      {page.rows.length > 0 && (
        <div className="panel rows">
          {page.rows.map((row) => row.name === "restart"
            ? <div className="row-plain" key={row.name}><span className="row-title">{row.title}</span><span className="row-value">{row.value}</span></div>
            : <SwitchRow key={row.name} title={row.title} on={row.on} byService={standing.by_service} onFailed={setFailed}
                confirm={row.name === "access" && !standing.by_service} change={(on) => change(row.name, on)} />)}
        </div>
      )}
      {failed && <p className="banner danger" role="alert">{failed}</p>}
      {page.notes.length > 0 && <div className="notes muted small">{page.notes.map((note) => <p key={note}>{note}</p>)}</div>}
    </div>
  );
}
