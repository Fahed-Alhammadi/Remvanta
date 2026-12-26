import { useEffect, useState } from "react";
import type { FormEvent } from "react";
import type { Asking } from "../core";
import { addHere, send, useCore } from "../bridge";
import type { Standing } from "../bridge";
import { onWindows, thisComputer } from "../ui";
import { addService, administratorAsks, hostOf } from "./main-logic";

function Code({ code }: { code: string }) {
  return <p className="asking-code mono" aria-label={`Code ${code}`}>{code}</p>;
}

/** The page while this computer waits for the yes on the server's web page. */
export function Waiting({ standing, asking }: { standing: Standing; asking: Asking }) {
  const stop = () => void send({ cmd: "stop_asking" });
  if (asking.confirm && !standing.by_service) {
    return (
      <section className="stack" aria-label="Compare the code">
        <div className="page-top"><h1 tabIndex={-1}>Did you accept {thisComputer}?</h1>
          <p>The server says yes, but its address has no https, so somebody else on the network could have answered. Did you accept {thisComputer} on the web page, with this code?</p></div>
        <Code code={asking.code} />
        <div className="row end">
          <button className="button secondary" type="button" onClick={stop}>No</button>
          <button className="button primary" type="button" onClick={() => void send({ cmd: "confirm_asking", code: asking.code })}>Yes, the same code</button>
        </div>
      </section>
    );
  }
  return (
    <section className="stack" aria-label="Waiting to be accepted">
      <div className="page-top" role="status"><h1 tabIndex={-1}>Waiting for you to accept {thisComputer}</h1>
        {asking.code
          ? <p>Open <strong className="break">{hostOf(asking.server)}</strong> in a browser and accept {thisComputer}. Accept it only when the web page shows the same code:</p>
          : <p className="muted">Asking {hostOf(asking.server)}…</p>}</div>
      {asking.code && <Code code={asking.code} />}
      {asking.code && <p className="muted small">{standing.by_service ? "It waits 15 minutes, then it stops by itself." : "It waits 15 minutes."}</p>}
      {/* The service's request belongs to the administrator: a button here could not stop it. */}
      {!standing.by_service && <div className="row end"><button className="button secondary" type="button" onClick={stop}>Cancel</button></div>}
    </section>
  );
}

/** The first page: the server's address adds this computer, once it is accepted there. */
export function First({ standing }: { standing: Standing }) {
  const { error } = useCore();
  // Until something is typed the field shows the last server this computer knew.
  const [typed, setTyped] = useState<string | null>(null);
  const [unattended, setUnattended] = useState(true);
  const [service, setService] = useState(true);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const text = typed ?? standing.server;
  const withService = addService(standing.can_have_service, unattended, service);
  // The core says only later that a server did not answer.
  const said = failed || error?.message || "";
  useEffect(() => { if (said) setBusy(false); }, [said]);
  // Asking has begun and the page changes in a moment. If it never does, the person can press again.
  const [begun, setBegun] = useState(false);
  useEffect(() => {
    if (!begun) return;
    const timer = window.setTimeout(() => { setBegun(false); setBusy(false); }, 20000);
    return () => window.clearTimeout(timer);
  }, [begun]);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!text.trim() || busy) return;
    setBusy(true);
    setFailed("");
    setBegun(false);
    addHere(text.trim(), unattended, withService).then(() => setBegun(true), (why) => setFailed(String(why)));
  };
  return (
    <form className="stack" onSubmit={submit}>
      <div className="page-top">
        <img className="first-icon" src="/icon.png" alt="" width="56" height="56" />
        <h1 tabIndex={-1}>Add {thisComputer} to Remvanta</h1>
        <p className="muted">Type the address of your server. Then accept {thisComputer} on the server's web page.</p>
      </div>
      <label className="field">
        <span className="label">Your server's address</span>
        <input className="input mono" autoFocus spellCheck={false} autoComplete="off" autoCapitalize="off" placeholder="https://remote.example.com"
          value={text} onChange={(e) => { setTyped(e.target.value); setFailed(""); }} />
      </label>
      <div className="stack-sm">
        <label className="check">
          <input type="checkbox" checked={unattended} onChange={(e) => setUnattended(e.target.checked)} />
          <span>It can be reached when nobody is here</span>
        </label>
        {standing.can_have_service && (
          <div className={`check ${unattended ? "" : "disabled"}`}>
            <input id="with-service" type="checkbox" checked={withService} disabled={!unattended} aria-describedby="with-service-hint" onChange={(e) => setService(e.target.checked)} />
            <span className="check-text"><label htmlFor="with-service">Also after a restart and when locked</label>
              <span className="muted small" id="with-service-hint">{administratorAsks(onWindows)}</span></span>
          </div>
        )}
      </div>
      {said ? <p className="banner danger" role="alert">{said}</p>
        : standing.problem && !busy && <p className="banner danger" role="alert">{thisComputer.replace("t", "T")} was not added: {standing.problem}</p>}
      <div className="row end">
        <button className="button primary" type="submit" disabled={!text.trim() || busy}>{busy ? "Asking" : "Connect"}</button>
      </div>
    </form>
  );
}
