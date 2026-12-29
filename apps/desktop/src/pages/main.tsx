import { useEffect, useState } from "react";
import { addAgain, change, permissionAsk, permissions, serviceRepair, setUpService } from "../bridge";
import type { Permissions, Standing } from "../bridge";
import { busy, runsIn, sentence } from "../desk";
import type { Desk } from "../desk";
import { Confirm, Switch, thisComputer, useKeptFocus } from "../ui";
import { failure, view } from "./main-logic";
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

/** The one button that helps. */
function press(what: Repair["what"], look: () => void) {
  switch (what) {
    case "service": return serviceRepair();
    case "again": return addAgain(true);
    case "screen": case "control": return permissionAsk(what, look);
    default: return setUpService();
  }
}

/** A switch that shows what was asked for until it stands so. */
function SwitchRow({ title, on, off, note, confirm, onChange }: {
  title: string; on: boolean; off: boolean; note: string; confirm: boolean; onChange: (on: boolean) => void;
}) {
  const [asking, setAsking] = useState(false);
  return (
    <div className="row-plain">
      <span className="row-title">{title}<span className="row-note" role="status">{note}</span></span>
      <Switch label={title} checked={on} off={off} onChange={(next) => (next && confirm ? setAsking(true) : onChange(next))} />
      {asking && <Confirm title="Allow access to this computer?" action="Allow access" onClose={() => setAsking(false)} onConfirm={() => onChange(true)}
        text={`People your server allows can then see and use ${thisComputer} without anyone here saying yes.`} />}
    </div>
  );
}

/** The page of a computer that was added: how it stands, and what can be changed here. */
export function MainPage({ desk, standing }: { desk: Desk; standing: Standing }) {
  const [held, look] = usePermissions();
  const page = view(standing, held, thisComputer);
  const waits = busy(desk);
  // One sentence while something runs: in the row of its switch, else where the button was.
  const inRow = page.rows.some((row) => row.name !== "restart" && runsIn(desk, row.name) !== "");
  const running = inRow ? "" : sentence(desk);
  const repair = waits ? null : page.repair;
  const place = useKeptFocus<HTMLElement>(running || (repair?.what ?? ""));
  const { failed, problem, bySwitch } = failure(desk.failed, page.problem, thisComputer);
  const banner = failed && !waits && <p className="banner danger" role="alert">{failed}</p>;
  return (
    <div className="stack">
      <div className="panel standing-card">
        <div className={`page-top standing ${page.tone}`} role="status">
          <h1 tabIndex={-1}>{page.title}</h1>
          {page.lead && <p className="muted">{page.lead}</p>}
        </div>
      </div>
      {problem && <p className="banner danger" role="alert">{problem}</p>}
      {!bySwitch && banner}
      {(running || repair) && (
        <section className="panel repair kept" aria-label="What you can do" ref={place} tabIndex={-1}>
          <p role="status">{running || repair?.why}</p>
          {repair && <button className="button primary" onClick={() => press(repair.what, look)}>{repair.label}</button>}
        </section>
      )}
      {page.rows.length > 0 && (
        <div className="panel rows">
          {page.rows.map((row) => row.name === "restart"
            ? <div className="row-plain" key={row.name}><span className="row-title">{row.title}</span><span className="row-value">{row.value}</span></div>
            : <SwitchRow key={row.name} title={row.title} on={desk.wanted[row.name] ?? row.on} off={waits} note={runsIn(desk, row.name)}
                confirm={row.name === "access" && !standing.by_service} onChange={(on) => change(row.name, on)} />)}
        </div>
      )}
      {bySwitch && banner}
      {page.notes.length > 0 && <div className="notes muted small">{page.notes.map((note) => <p key={note}>{note}</p>)}</div>}
    </div>
  );
}
