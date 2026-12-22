import { useEffect, useState } from "react";
import type { FormEvent } from "react";
import { appInfo, permissionAsk, permissions, quit, send, serviceSetUp, serviceStatus, serviceSwitch, useCore } from "../bridge";
import { administratorAsks, permissionRows, serviceView, takeOver } from "./thiscomputer-logic";
import type { Permissions, ServiceStatus } from "./thiscomputer-logic";
import type { State } from "../core";
import { Confirm, Row, Switch } from "../ui";
import { DirectHost, ServiceDirectHost } from "./direct";

/** A server is chosen but this computer is not added: add it with a one-time code. */
function AddWithCode({ state }: { state: State }) {
  const { error } = useCore();
  const [name, setName] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    void send({ cmd: "enroll", code: code.trim(), name: name.trim() });
  };
  return (
    <form className="panel card" onSubmit={submit}>
      <p>Add this computer to {state.organization || "your server"} so that you can reach it, and so that it can connect to your other computers.</p>
      <label className="field"><span className="label">Name of this computer</span>
        <input className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="Leave empty to use this computer's own name" /></label>
      <label className="field"><span className="label">One-time code</span>
        <input className="input mono" value={code} onChange={(e) => { setCode(e.target.value); setBusy(false); }} placeholder="XXXX-XXXX-XXXX-XXXX-XXXX" spellCheck={false} autoComplete="off" /></label>
      <p className="muted small">An admin of your server makes the code in the web console: Devices, Add device.</p>
      {busy && error && <p className="banner danger" role="alert">{error.message}</p>}
      <div className="row end">
        <button className="button secondary" type="button" onClick={() => void send({ cmd: "forget_server" })}>Use another server</button>
        <button className="button primary" type="submit" disabled={!code.trim() || (busy && !error)}>Add with code</button>
      </div>
    </form>
  );
}

/**
 * What the system must allow before this computer can be shared. The system's own
 * question appears only when the person presses Allow here.
 */
function SystemPermissions() {
  const [held, setHeld] = useState<Permissions | null>(null);
  useEffect(() => {
    const look = () => void permissions().then(setHeld).catch(() => undefined);
    look();
    // The person answers in the system's own window: look again when they come back.
    window.addEventListener("focus", look);
    const timer = window.setInterval(look, 5000);
    return () => { window.removeEventListener("focus", look); window.clearInterval(timer); };
  }, []);
  const rows = held ? permissionRows(held) : [];
  if (rows.length === 0) return null;
  return (
    <>
      <h2>What this computer's system must allow</h2>
      <div className="panel card">
        {rows.map((row) => (
          <Row key={row.name} title={row.title}>
            <span className={`status ${row.allowed ? "good" : "off"}`}>{row.allowed ? "Allowed" : "Not allowed"}</span>
            {!row.allowed && <> <button className="button secondary compact" aria-label={`Allow ${row.title}`} onClick={() => void permissionAsk(row.name).then(() => permissions()).then(setHeld)}>Allow…</button></>}
          </Row>
        ))}
      </div>
      {rows.filter((row) => !row.allowed).map((row) => <p key={row.name} className="muted small">{row.title}: {row.why}</p>)}
      {rows.some((row) => !row.allowed) && held?.system === "macos" && <p className="muted small">macOS may ask you to quit and open Remvanta again after you allow screen recording.</p>}
    </>
  );
}

/** The system this app runs on, as far as the service cares: only Windows and Linux have one. */
const thisSystem = navigator.userAgent.includes("Windows") ? "windows" : "linux";

/** On a PC the system service makes reachable: what the service says, and its one switch. */
export function ServicePanel() {
  const [status, setStatus] = useState<ServiceStatus | null>(null);
  const [failed, setFailed] = useState("");
  useEffect(() => {
    const look = () => void serviceStatus().then(setStatus).catch(() => undefined);
    look();
    const timer = window.setInterval(look, 3000);
    return () => window.clearInterval(timer);
  }, []);
  const view = serviceView(status);
  const change = (on: boolean) => { setFailed(""); void serviceSwitch(on).catch((error) => setFailed(String(error))); };
  return (
    <>
      <p className="muted">{view.lead}</p>
      {view.rows.length > 0 && (
        <div className="panel card">
          {view.rows.map((row) => <Row key={row.title} title={row.title}>{row.good === undefined ? row.value : <span className={`status ${row.good ? "good" : "off"}`}>{row.value}</span>}</Row>)}
          {view.unattended !== null && (
            <Row title="People in this PC's group connect when nobody is here">
              <span className={`status ${view.unattended ? "good" : "off"}`}>{view.unattended ? "On" : "Off"}</span>{" "}
              <button className="button secondary compact" onClick={() => change(!view.unattended)}>{view.unattended ? "Turn off…" : "Turn on…"}</button>
            </Row>
          )}
        </div>
      )}
      {view.unattended !== null && <p className="muted small">Changing it needs an administrator of this PC: {administratorAsks(thisSystem)}. {view.unattended ? "" : "While it is off, a person signed in here is asked for each connection, and nobody can connect at the sign-in screen."}</p>}
      {failed && <p className="banner danger" role="alert">{failed}</p>}
      {status?.direct && <ServiceDirectHost direct={status.direct} onServer={status.enrolled} />}
      {view.connected && <p className="muted small">{view.connected} A banner at the top of the screen shows while someone is connected; a click on it ends the connection.</p>}
    </>
  );
}

/** Whether the system service makes this PC reachable (then the app itself does not), and whether this system has such a service at all. Looked at again and again: the service can be set up while the page is open. */
function useService(): { service: boolean; possible: boolean } {
  const [known, setKnown] = useState({ service: false, possible: false });
  useEffect(() => {
    const look = () => void appInfo().then((info) => setKnown((was) => (was.service === info.service && was.possible === info.service_possible ? was : { service: info.service, possible: info.service_possible })));
    look();
    const timer = window.setInterval(look, 3000);
    return () => window.clearInterval(timer);
  }, []);
  return known;
}

/** The offer to let the service take this PC over, for a PC this app has added. */
function TakeOverOffer({ installed }: { installed: boolean }) {
  const [status, setStatus] = useState<ServiceStatus | null>(null);
  const [started, setStarted] = useState(false);
  useEffect(() => {
    if (!installed) return;
    const look = () => void serviceStatus().then(setStatus).catch(() => undefined);
    look();
    const timer = window.setInterval(look, 3000);
    return () => window.clearInterval(timer);
  }, [installed]);
  const offer = takeOver({ possible: true, installed, appAdded: true, status, system: thisSystem });
  if (!offer) return null;
  return (
    <>
      <h2>Reach this PC at the sign-in screen</h2>
      <p className="muted">{offer.text}</p>
      <button className="button secondary" disabled={started} onClick={() => { setStarted(true); send({ cmd: "handover" }); window.setTimeout(() => setStarted(false), 60000); }}>{started ? "Waiting for the administrator…" : offer.button}</button>
    </>
  );
}

/** The service shares this PC, but this app still holds direct connections: it was set up in another way, or moving them did not work. */
function MoveOffer({ listening }: { listening: boolean }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const start = () => { setBusy(true); setFailed(""); void serviceSetUp(true).catch((error) => setFailed(String(error))).finally(() => setBusy(false)); };
  return (
    <div className="banner warning" role="status">
      <span>
        {!listening && <strong>Nobody can connect by this PC's address right now. </strong>}The Remvanta service shares this PC now, and the password and the computers
        that may connect are still with this app. {failed}
      </span>
      <button className="button secondary compact" disabled={busy} onClick={start}>{busy ? "Waiting for the administrator…" : "Move them to the service…"}</button>
    </div>
  );
}

/** The same for a PC that is on no server: the service takes over its direct connections. */
function SetUpOffer() {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const start = () => { setBusy(true); setFailed(""); void serviceSetUp().catch((error) => setFailed(String(error))).finally(() => setBusy(false)); };
  return (
    <>
      <h2>Reach this PC at the sign-in screen</h2>
      <p className="muted">
        The Remvanta service lets this PC be reached before anyone has signed in, while it is locked, and after a restart. Setting it up needs
        an administrator of this PC once: {administratorAsks(thisSystem)}. The password and the computers that may connect stay as they are.
        {thisSystem === "linux" ? " Only an X11 screen can be shared this way, not Wayland." : ""}
      </p>
      <p className="row"><button className="button secondary" disabled={busy} onClick={start}>{busy ? "Waiting for the administrator…" : "Set up the service…"}</button></p>
      {failed && <p className="banner danger" role="alert">{failed}</p>}
    </>
  );
}

export function ThisComputer({ onAddServer }: { onAddServer: () => void }) {
  const { state, direct } = useCore();
  const [asking, setAsking] = useState<"" | "unattended" | "remove" | "quit">("");
  const [copied, setCopied] = useState(false);
  const { service, possible } = useService();
  if (!state) return null;
  // Where the service shares this PC, its panel shows the service's own.
  const directly = direct && (service ? direct.enabled && <MoveOffer listening={direct.listening} /> : <DirectHost direct={direct} onServer={state.enrolled} />);
  if (!state.server) {
    return (
      <section className="page">
        <h1>This computer</h1>
        {service && <ServicePanel />}
        {directly}
        {direct?.enabled && <SystemPermissions />}
        {possible && !service && direct?.enabled && <SetUpOffer />}
        <h2>Your server</h2>
        <p className="muted">This computer is on no Remvanta server. With one you also reach your computers from a browser and from outside your network.</p>
        <p className="row"><button className="button secondary" onClick={onAddServer}>Add to a server…</button>
          <button className="button secondary" onClick={() => setAsking("quit")}>Quit Remvanta…</button></p>
        {direct?.enabled && <p className="muted small">Closing this window does not stop Remvanta: this computer stays reachable. Start Remvanta again to see this window.</p>}
        {asking === "quit" && <Confirm title="Quit Remvanta?" action="Quit" onClose={() => setAsking("")}
          text="Until Remvanta is started again, nobody can connect to this computer." onConfirm={quit} />}
      </section>
    );
  }
  if (!state.enrolled) return <section className="page"><h1>This computer</h1>{service && <ServicePanel />}{service && <h2>This app</h2>}<AddWithCode state={state} />{directly}</section>;
  const copy = () => void navigator.clipboard.writeText(state.verification_code).then(() => { setCopied(true); window.setTimeout(() => setCopied(false), 2000); });
  return (
    <section className="page">
      <h1>This computer</h1>
      {service && <ServicePanel />}
      {service && <h2>This app</h2>}
      <p className="muted">{service ? `This app is added to ${state.organization || "your server"} as a device of its own, to connect to other computers.` : `This computer is added to ${state.organization || "your server"}.`}</p>
      <div className="panel card">
        <Row title="Name">{state.device_name}</Row>
        <Row title="Server"><span className={`status ${state.online ? "good" : "off"}`}>{state.online ? "Connected" : "Not connected"}</span> <span className="muted small">{state.server}</span></Row>
        <Row title="Verification code"><code>{state.verification_code}</code> <button className="button secondary compact" onClick={copy}>{copied ? "Copied" : "Copy"}</button></Row>
        <Row title="Device key">{state.key_protection === "hardware" ? "In this computer's security chip" : "In a file on this computer"}</Row>
      </div>
      <p className="muted small">When someone connects to this computer for the first time, they see this code. If you both see the same code, nobody is in between.</p>

      {!service && (<>
      <h2>Sharing this computer</h2>
      <div className="panel card">
        <Row title="Allow requests to connect to this computer"><Switch label="Allow requests to connect to this computer" checked={state.hosting} onChange={(on) => void send({ cmd: "set_hosting", enabled: on })} /></Row>
        {state.hosting && (
          <Row title="Allow connections when nobody is here">
            {/* Turning it on is asked once more; turning it off is immediate. */}
            <Switch label="Allow connections when nobody is here" checked={state.unattended} onChange={(on) => (on ? setAsking("unattended") : void send({ cmd: "set_unattended", enabled: false }))} />
          </Row>
        )}
      </div>
      {state.hosting && (
        <p className="muted small">
          {state.unattended
            ? "On. The people in this computer's group on your server can connect without asking, from the app or a browser. Your server's policy must allow it too, and the person must have signed in with two steps in the last 7 days. The banner still shows while someone is connected."
            : "Off. Every connection is asked on this computer first. Only someone at this computer can turn this on; your server's admin cannot."}
        </p>
      )}
      {(state.hosting || direct?.enabled) && <SystemPermissions />}
      </>)}
      {directly}
      {possible && <TakeOverOffer installed={service} />}
      {!service && <p className="muted small">Closing this window does not stop Remvanta: this computer stays reachable. Start Remvanta again to see this window.</p>}
      <p className="row"><button className="button secondary" onClick={() => setAsking("remove")}>Remove this computer…</button>
        <button className="button secondary" onClick={() => setAsking("quit")}>Quit Remvanta…</button></p>

      {asking === "unattended" && <Confirm title="Allow connections when nobody is here?" action="Allow unattended access" onClose={() => setAsking("")}
        text="People your server allows can then see this computer, and control it if the policy lets them, without anyone here saying yes. Who they are is decided by this computer's group on your server."
        onConfirm={() => void send({ cmd: "set_unattended", enabled: true })} />}
      {asking === "quit" && <Confirm title="Quit Remvanta?" action="Quit" onClose={() => setAsking("")}
        text="Until Remvanta is started again, nobody can connect to this computer. It starts by itself the next time you sign in to this computer."
        onConfirm={quit} />}
      {asking === "remove" && <Confirm title="Remove this computer?" action="Remove" danger onClose={() => setAsking("")}
        text="This computer forgets its device key. To use it again you add it again. An admin should also remove it in the web console."
        onConfirm={() => void send({ cmd: "unenroll" })} />}
    </section>
  );
}
