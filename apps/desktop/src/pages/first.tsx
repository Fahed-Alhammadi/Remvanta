import { ServicePanel } from "./thiscomputer";
import { useEffect, useState } from "react";
import type { FormEvent } from "react";
import { appInfo, send, useCore } from "../bridge";
import { firstCommand, firstTexts } from "./first-logic";

const thisComputer = navigator.userAgent.includes("Mac") ? "this Mac" : navigator.userAgent.includes("Windows") ? "this PC" : "this computer";

/** The first page: one line from the console adds this computer. */
export function First({ onWithout }: { onWithout: () => void }) {
  const { error } = useCore();
  const [text, setText] = useState("");
  const [unattended, setUnattended] = useState(true);
  const [busy, setBusy] = useState(false);
  // Where the system service makes this PC reachable, the app only needs the server.
  const [service, setService] = useState(false);
  useEffect(() => { void appInfo().then((info) => setService(info.service)); }, []);
  const texts = firstTexts(service, thisComputer);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const command = firstCommand(text, unattended);
    if (!command) return;
    setBusy(true);
    void send(command);
  };
  const failed = busy && error;
  return (
    <main className="first">
      <form className="panel first-card" onSubmit={submit}>
        <h1>{texts.title}</h1>
        <p className="muted">{texts.lead}</p>
        <label className="field">
          <span className="label">{texts.label}</span>
          <input className="input mono" autoFocus spellCheck={false} autoComplete="off" placeholder={texts.placeholder}
            value={text} onChange={(e) => { setText(e.target.value); setBusy(false); }} aria-describedby="first-hint" />
        </label>
        {texts.switchShown && (
          <label className="check">
            <input type="checkbox" checked={unattended} onChange={(e) => setUnattended(e.target.checked)} />
            <span>People in this computer's group can connect when nobody is here</span>
          </label>
        )}
        <p id="first-hint" className="muted small">{texts.hint}</p>
        {failed && <p className="banner danger" role="alert">{error.message}</p>}
        <div className="row end">
          <button className="button secondary" type="button" onClick={onWithout}>Use without a server</button>
          <button className="button primary" type="submit" disabled={!text.trim() || (busy && !error)}>{busy && !error ? "Adding" : "Continue"}</button>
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
