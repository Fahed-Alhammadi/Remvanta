import { useState } from "react";
import type { FormEvent } from "react";
import { send, useCore } from "../bridge";
import { firstCommand } from "./first-logic";

const thisComputer = navigator.userAgent.includes("Mac") ? "this Mac" : navigator.userAgent.includes("Windows") ? "this PC" : "this computer";

/** The first page: one line from the console adds this computer. */
export function First() {
  const { error } = useCore();
  const [text, setText] = useState("");
  const [unattended, setUnattended] = useState(true);
  const [busy, setBusy] = useState(false);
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
        <h1>Add {thisComputer} to Remvanta</h1>
        <p className="muted">In your Remvanta console choose Add device, press Show the line, copy the line and paste it here.</p>
        <label className="field">
          <span className="label">Line from the console</span>
          <input className="input mono" autoFocus spellCheck={false} autoComplete="off" placeholder="https://remote.example.com#ABCD-EFGH-2345-QRST-UVWX"
            value={text} onChange={(e) => { setText(e.target.value); setBusy(false); }} aria-describedby="first-hint" />
        </label>
        <label className="check">
          <input type="checkbox" checked={unattended} onChange={(e) => setUnattended(e.target.checked)} />
          <span>People in this computer's group can connect when nobody is here</span>
        </label>
        <p id="first-hint" className="muted small">You can change this later under This computer. To only use other computers from here, type just the server's address.</p>
        {failed && <p className="banner danger" role="alert">{error.message}</p>}
        <div className="row end">
          <button className="button primary" type="submit" disabled={!text.trim() || (busy && !error)}>{busy && !error ? "Adding" : "Continue"}</button>
        </div>
      </form>
    </main>
  );
}
