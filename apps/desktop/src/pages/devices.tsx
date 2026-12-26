import { useEffect, useRef, useState } from "react";
import { send, useCore } from "../bridge";
import type { Known } from "../core";
import { ByAddress, FoundNearby, SavedForm, useCalls } from "./direct";
import type { Calls } from "./direct";
import { asked, connectCommand, entries, EXTRAS, others, statusText, way } from "./devices-logic";
import type { Entry } from "./devices-logic";

const EVERYTHING: ReadonlySet<string> = new Set(EXTRAS.map((extra) => extra.capability));
const SYSTEMS: Record<string, string> = { windows: "Windows", macos: "Mac", linux: "Linux" };

function Row({ entry, online, calls, onChange }: { entry: Entry; online: boolean; calls: Calls; onChange: (saved: Known) => void }) {
  const { device, saved, name } = entry;
  const how = way(entry, online);
  const connect = (everything: boolean) => {
    if (how === "server" && device) void send(connectCommand(device, everything ? EVERYTHING : new Set(), saved));
    else if (how === "address" && saved) calls.call(saved.address, saved, everything, "");
  };
  const off = !how || (how === "address" && calls.calling);
  const tone = how === "address" || !device ? "off" : device.status === "ONLINE" ? "good" : device.status === "BUSY" ? "busy" : "off";
  return (
    <li className="device">
      <span className="device-main">
        <strong>{name}</strong>
        <span className="muted small">{[SYSTEMS[(device ?? saved)?.platform ?? ""], how === "server" && device ? asked(device) : "", saved?.address].filter(Boolean).join(" · ")}</span>
      </span>
      <span className={`status ${tone}`}>{how === "address" || !device ? "By address" : statusText(device)}</span>
      <span className="row end">
        {saved && <button className="button secondary compact" onClick={() => onChange(saved)} aria-label={`Change ${name}`}>Change…</button>}
        <button className="button secondary compact" disabled={off} onClick={() => connect(false)} aria-label={`View ${name} only`}>View only</button>
        <button className="button primary compact" disabled={off} onClick={() => connect(true)} aria-label={`Connect to ${name}`}>Connect</button>
      </span>
    </li>
  );
}

/** The other computers, each once: those of the person's server, and the ones reached by their address. */
export function Devices() {
  const core = useCore();
  const { state, direct } = core;
  const calls = useCalls();
  const [changing, setChanging] = useState("");
  const enrolled = state?.enrolled === true;
  const signedIn = enrolled && state?.signed_in === true;
  const online = state?.online === true;
  // The list is asked for when the page opens and then kept fresh: a computer that comes on shows up by itself. Never
  // while the server is away or an answer is due: the core waits for each answer, and a call by address would wait too.
  const due = useRef(false);
  useEffect(() => { due.current = false; }, [core.devices]);
  useEffect(() => { if (core.error) due.current = false; }, [core.error]);
  useEffect(() => {
    if (!signedIn || !online) return;
    const ask = () => {
      if (due.current) return;
      due.current = true;
      void send({ cmd: "devices" });
    };
    due.current = false;
    ask();
    const timer = window.setInterval(ask, 10000);
    return () => window.clearInterval(timer);
  }, [signedIn, online]);
  if (!state) return null;
  const listed = signedIn && core.devicesLoaded ? others(core.devices, state.device_id) : [];
  const list = entries(listed, direct?.saved ?? []);
  const changed = list.find((entry) => entry.saved?.device_id === changing);
  return (
    <section className="page">
      <h1>Computers</h1>
      {enrolled && !signedIn && <SignIn />}
      {signedIn && core.error && !core.error.session_id && <p className="banner danger" role="alert">{core.error.message}</p>}
      {signedIn && !core.devicesLoaded && <p className="muted">{online ? "Loading" : "Your server cannot be reached right now."}</p>}
      {list.length > 0 && (
        <ul className="panel devices">
          {list.map((entry) => <Row key={entry.key} entry={entry} online={online} calls={calls} onChange={(saved) => setChanging(changing === saved.device_id ? "" : saved.device_id)} />)}
        </ul>
      )}
      {changed?.saved && <SavedForm key={changing} computer={changed.saved} all={changed.all} onClose={() => setChanging("")} />}
      {signedIn && core.devicesLoaded && listed.length === 0 && (
        <div className="panel card empty-note">
          <p><strong>No other computers on your server yet</strong></p>
          <p className="muted">Add a computer in the web console of your server: Devices, Add device. It shows up here once it is added.</p>
        </div>
      )}
      {signedIn && <p className="muted small">A computer reached by RDP or VNC opens from the web console, not from this app.</p>}
      {direct && <FoundNearby calls={calls} />}
      {direct && <ByAddress direct={direct} calls={calls} />}
    </section>
  );
}

function SignIn() {
  const core = useCore();
  return (
    <div className="panel card signin">
      <p>Sign in to {core.state?.organization || "your server"} to see the computers you can use.</p>
      <p className="muted small">Signing in happens in your browser, on your server's own page. This app never sees your password.</p>
      {core.signInUrl && <p className="banner info" role="status">Finish signing in in your browser. This page changes by itself when you are done.</p>}
      {core.error && <p className="banner danger" role="alert">{core.error.message}</p>}
      <div className="row end"><button className="button primary" onClick={() => void send({ cmd: "sign_in" })}>{core.signInUrl ? "Open the sign-in page again" : "Sign in"}</button></div>
    </div>
  );
}
