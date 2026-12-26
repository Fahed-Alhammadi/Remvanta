import { ServicePanel } from "./thiscomputer";
import { useEffect, useState } from "react";
import type { FormEvent } from "react";
import type { Asking } from "../core";
import { appInfo, send, useCore } from "../bridge";
import { firstCommand, firstTexts } from "./first-logic";

const thisComputer = navigator.userAgent.includes("Mac") ? "this Mac" : navigator.userAgent.includes("Windows") ? "this PC" : "this computer";

/** While a computer waits for the yes on the server's web page: the code to compare there. */
export function AskingCode({ asking, thisComputer }: { asking: Asking; thisComputer: string }) {
  return (
    <div role="status">
      {asking.code ? (
        <>
          <p>Open <strong>{asking.server}</strong> in a browser and accept {thisComputer}. Accept it only when the web page shows the same code:</p>
          <p className="asking-code mono" aria-label={`Code ${asking.code}`}>{asking.code}</p>
          <p className="muted small">It waits 15 minutes.</p>
        </>
      ) : <p className="muted">Asking {asking.server}…</p>}
    </div>
  );
}

/** The page while this app waits for that yes. */
export function Waiting({ asking, thisComputer }: { asking: Asking; thisComputer: string }) {
  const stop = () => void send({ cmd: "stop_asking" });
  if (asking.confirm) {
    return (
      <section className="panel first-card" aria-label="Compare the code">
        <h1>Did you accept {thisComputer}?</h1>
        <p>The server says yes, but its address has no https, so somebody else on the network could have answered. Did you accept {thisComputer} on the web page, with this code?</p>
        <p className="asking-code mono" aria-label={`Code ${asking.code}`}>{asking.code}</p>
        <div className="row end">
          <button className="button secondary" type="button" onClick={stop}>No</button>
          <button className="button primary" type="button" onClick={() => void send({ cmd: "confirm_asking", code: asking.code })}>Yes, the same code</button>
        </div>
      </section>
    );
  }
  return (
    <section className="panel first-card" aria-label="Waiting to be accepted">
      <h1>Waiting for you to accept {thisComputer}</h1>
      <AskingCode asking={asking} thisComputer={thisComputer} />
      <div className="row end"><button className="button secondary" type="button" onClick={stop}>Cancel</button></div>
    </section>
  );
}

/** A server is chosen but this computer is not added to it, for example after it was removed: it can ask again. */
export function AskAgain({ server }: { server: string }) {
  const { error, state } = useCore();
  const [unattended, setUnattended] = useState(true);
  const [busy, setBusy] = useState(false);
  if (state?.asking) return <Waiting asking={state.asking} thisComputer={thisComputer} />;
  return (
    <section className="panel card" aria-label="Add this computer">
      <p>Add {thisComputer} to <strong>{server}</strong>, so that you can reach it from there. You accept it on the server's web page.</p>
      <label className="check">
        <input type="checkbox" checked={unattended} onChange={(e) => setUnattended(e.target.checked)} />
        <span>It can be reached when nobody is here</span>
      </label>
      {busy && error && <p className="banner danger" role="alert">{error.message}</p>}
      <div className="row end">
        <button className="button secondary" type="button" onClick={() => void send({ cmd: "forget_server" })}>Use another server</button>
        <button className="button primary" type="button" disabled={busy && !error} onClick={() => { setBusy(true); void send({ cmd: "ask_to_join", server, name: "", unattended }); }}>Connect</button>
      </div>
    </section>
  );
}

/** The first page: the server's address adds this computer, once it is accepted there. */
export function First({ onWithout }: { onWithout: () => void }) {
  const { error, state } = useCore();
  const asking = state?.asking;
  const [text, setText] = useState("");
  const [unattended, setUnattended] = useState(true);
  const [busy, setBusy] = useState(false);
  // Where the system service makes this PC reachable, the app only needs the server.
  const [service, setService] = useState(false);
  useEffect(() => { void appInfo().then((info) => setService(info.service)); }, []);
  const texts = firstTexts(service, thisComputer);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const command = firstCommand(text, unattended, service);
    if (!command) return;
    setBusy(true);
    void send(command);
  };
  const failed = busy && error;
  if (asking) return <main className="first"><Waiting asking={asking} thisComputer={thisComputer} /></main>;
  return (
    <main className="first">
      <form className="panel first-card" onSubmit={submit}>
        <h1>{texts.title}</h1>
        <p className="muted">{texts.lead}</p>
        <label className="field">
          <span className="label">{texts.label}</span>
          <input className="input mono" autoFocus spellCheck={false} autoComplete="off" placeholder={texts.placeholder}
            value={text} onChange={(e) => { setText(e.target.value); setBusy(false); }} />
        </label>
        {texts.switchShown && (
          <label className="check">
            <input type="checkbox" checked={unattended} onChange={(e) => setUnattended(e.target.checked)} />
            <span>It can be reached when nobody is here</span>
          </label>
        )}
        {failed && <p className="banner danger" role="alert">{error.message}</p>}
        <div className="row end">
          <button className="button secondary" type="button" onClick={onWithout}>Use without a server</button>
          <button className="button primary" type="submit" disabled={!text.trim() || (busy && !error)}>{busy && !error ? "Asking" : "Connect"}</button>
        </div>
      </form>
      {service && (
        <section className="panel first-card" aria-label="The Remvanta service on this PC">
          <h2>This PC</h2>
          <ServicePanel />
        </section>
      )}
    </main>
  );
}
