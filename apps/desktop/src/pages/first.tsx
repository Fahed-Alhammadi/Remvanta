import type { FormEvent } from "react";
import { addAgain, addHere, answer, typed } from "../bridge";
import type { Standing } from "../bridge";
import { busy, notAdded, sentence } from "../desk";
import type { Desk } from "../desk";
import { onWindows, thisComputer, useKeptFocus } from "../ui";
import { addService, administratorAsks, hostOf } from "./main-logic";

function Code({ code }: { code: string }) {
  return <p className="asking-code mono" aria-label={`Code ${code}`}>{code}</p>;
}

/** The page while this computer waits for the yes on the server's web page. */
export function Waiting({ desk, standing }: { desk: Desk; standing: Standing }) {
  const asking = standing.asking ?? { server: standing.server, code: "" };
  const stop = () => answer({ cmd: "stop_asking" });
  const failed = desk.failed?.what === "answer" && <p className="banner danger" role="alert">{desk.failed.text}</p>;
  if (asking.confirm && !standing.by_service) {
    return (
      <section className="stack" aria-label="Compare the code">
        <div className="stack" role="alert">
          <div className="page-top"><h1 tabIndex={-1}>Did you accept {thisComputer}?</h1>
            <p>The server says yes, but its address has no https, so somebody else on the network could have answered. Did you accept {thisComputer} on the web page, with this code?</p></div>
          <Code code={asking.code} />
        </div>
        {failed}
        <div className="row end">
          <button className="button secondary" type="button" onClick={stop}>No</button>
          <button className="button primary" type="button" onClick={() => answer({ cmd: "confirm_asking", code: asking.code })}>Yes, the same code</button>
        </div>
      </section>
    );
  }
  return (
    <section className="stack" aria-label="Waiting to be accepted">
      <div className="stack" role="status">
        <div className="page-top"><h1 tabIndex={-1}>Waiting for you to accept {thisComputer}</h1>
          {asking.code
            ? <p>Open <strong className="break">{hostOf(asking.server)}</strong> in a browser and accept {thisComputer}. Accept it only when the web page shows the same code:</p>
            : <p className="muted">Asking {hostOf(asking.server)}…</p>}</div>
        {asking.code && <Code code={asking.code} />}
      </div>
      {asking.code && <p className="muted small">{standing.by_service ? "It waits 15 minutes, then it stops by itself." : "It waits 15 minutes."}</p>}
      {failed}
      {/* The service's request belongs to the administrator: a button here could not stop it. */}
      {!standing.by_service && <div className="row end"><button className="button secondary" type="button" onClick={stop}>Cancel</button></div>}
    </section>
  );
}

/** The first page: the server's address adds this computer, once it is accepted there. Also for one that was removed. */
export function First({ desk, standing }: { desk: Desk; standing: Standing }) {
  const { form } = desk;
  const text = form.address ?? standing.server;
  const removed = standing.kind === "removed";
  const { unattended } = form;
  // A service that is here already asks itself, whatever is ticked.
  const service = standing.by_service || addService(standing.can_have_service, unattended, form.service);
  const waits = busy(desk);
  const said = notAdded(desk, thisComputer);
  const place = useKeptFocus<HTMLDivElement>(String(waits));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (text.trim()) addHere(text.trim(), unattended, service);
  };
  return (
    <form className="stack" onSubmit={submit}>
      <div className="page-top">
        <img className="first-icon" src="/icon.png" alt="" width="56" height="56" />
        <h1 tabIndex={-1}>Add {thisComputer} to Remvanta</h1>
        <p className="muted">Type the address of your server. Then accept {thisComputer} on the server's web page.</p>
      </div>
      <div className="panel first-card">
        <label className="field">
          <span className="label">Your server's address</span>
          <input className="input mono" autoFocus spellCheck={false} autoComplete="off" autoCapitalize="off" placeholder="https://remote.example.com"
            readOnly={waits} value={text} onChange={(e) => typed({ address: e.target.value })} />
        </label>
        <div className="stack-sm">
          <label className={`check ${waits ? "disabled" : ""}`}>
            <input type="checkbox" checked={unattended} aria-disabled={waits || undefined} onChange={(e) => { if (!waits) typed({ unattended: e.target.checked }); }} />
            <span>It can be reached when nobody is here</span>
          </label>
          {standing.by_service ? <p className="muted small">The service on {thisComputer} asks the server. {administratorAsks(onWindows)}</p>
            : standing.can_have_service && (
              <div className={`check ${unattended && !waits ? "" : "disabled"}`}>
                <input id="with-service" type="checkbox" checked={service} disabled={!unattended} aria-disabled={waits || undefined} aria-describedby="with-service-hint"
                  onChange={(e) => { if (!waits) typed({ service: e.target.checked }); }} />
                <span className="check-text"><label htmlFor="with-service">Also after a restart and when locked</label>
                  <span className="muted small" id="with-service-hint">{administratorAsks(onWindows)}</span></span>
              </div>
            )}
        </div>
        {standing.not_told && !said && !waits && <p className="banner warning" role="status">{thisComputer.charAt(0).toUpperCase() + thisComputer.slice(1)} was removed here, but its server could not be told. Remove its entry on the server's web page too.</p>}
        {said && !waits && <p className="banner danger" role="alert">{said}</p>}
        <div className="row end kept" ref={place} tabIndex={-1}>
          <span role="status" className="muted small grow">{sentence(desk)}</span>
          {!waits && removed && <button className="button secondary" type="button" onClick={() => addAgain(false)}>Cancel</button>}
          {!waits && <button className="button primary" type="submit" disabled={!text.trim()}>Connect</button>}
        </div>
      </div>
    </form>
  );
}
