import { useEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { firewallOpen, firewallState, send, serviceDirect, useCore, windowSeen } from "../bridge";
import type { ServiceDirect } from "./thiscomputer-logic";
import type { Direct, Known, Nearby, Recent } from "../core";
import { Confirm, Row, Switch } from "../ui";
import { directCommand, directError, failedText, foundText, openFor, passwordProblem, reachText, recentText, suggestPassword, usedText } from "./direct-logic";

const random = (n: number) => crypto.getRandomValues(new Uint8Array(n));

/** Turning the switch on is the moment to ask Windows, if it does not let others in yet. A no is shown on the page. */
async function askFirewall() {
  try {
    if (!(await firewallState(0)).blocked) return;
    await firewallOpen();
    // The administrator said yes; the rule takes a moment.
    for (let i = 0; i < 20 && (await firewallState(0)).blocked; i++) await new Promise((next) => window.setTimeout(next, 500));
  } catch { /* the page says that others cannot reach this PC yet */ }
}

/** What the firewall still keeps out, and the way to change that. */
function FirewallNote({ port, service, onAllow }: { port: number; service: boolean; onAllow: () => void }) {
  const [state, setState] = useState({ blocked: false, hint: "" });
  useEffect(() => {
    const look = () => void firewallState(port, service).then(setState).catch(() => undefined);
    look();
    const timer = window.setInterval(look, 4000);
    return () => window.clearInterval(timer);
  }, [port, service]);
  if (state.blocked) {
    return (
      <div className="banner warning" role="status">
        <span>Windows does not let other computers reach this PC yet.</span>
        <button className="button secondary compact" onClick={onAllow}>Allow…</button>
      </div>
    );
  }
  if (state.hint) return <p className="muted small">A firewall is on. If other computers cannot connect, open the port with: <code>{state.hint}</code></p>;
  return null;
}

/** Carries out one of the core's commands: in this app, or in the service through an administrator. */
type Command = { cmd: string; [key: string]: unknown };
/** Gives whether it was done: an administrator may say no. */
type Act = (commands: Command[]) => Promise<boolean>;

/** Sets this computer's password. `first`: it also turns the switch on. */
function PasswordForm({ first, act, onClose }: { first: boolean; act: Act; onClose: () => void }) {
  const [password, setPassword] = useState(() => suggestPassword(random));
  const [forget, setForget] = useState(true);
  const problem = passwordProblem(password);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (problem) return;
    const set = { cmd: "direct_password", password, forget: !first && forget };
    // Stays open until it is done, so that the password is not lost when an administrator says no.
    void act(first ? [set, { cmd: "direct_host", enabled: true }] : [set]).then((done) => { if (done) onClose(); });
  };
  return (
    <form className="panel card" onSubmit={submit} aria-label="Password of this computer">
      <label className="field"><span className="label">Password for this computer</span>
        <input className="input mono" autoFocus value={password} onChange={(e) => setPassword(e.target.value)} spellCheck={false} autoComplete="off" aria-describedby="direct-password-hint" /></label>
      <p id="direct-password-hint" className={problem ? "banner danger" : "muted small"}>{problem || "Write it down or put it in your password manager now. It is not shown again. Each other computer needs it once."}</p>
      {!first && (
        <label className="check"><input type="checkbox" checked={forget} onChange={(e) => setForget(e.target.checked)} />
          <span>Also remove the computers that connect without the password</span></label>
      )}
      <div className="row end">
        <button className="button secondary" type="button" onClick={onClose}>Cancel</button>
        <button className="button primary" type="submit" disabled={!!problem}>{first ? "Turn on" : "Set password"}</button>
      </div>
    </form>
  );
}

function PortForm({ port, act, onClose }: { port: number; act: Act; onClose: () => void }) {
  const [text, setText] = useState(String(port));
  const wanted = Number(text);
  const fine = Number.isInteger(wanted) && wanted >= 1024 && wanted <= 65535;
  return (
    <form className="panel card" aria-label="Port" onSubmit={(event) => { event.preventDefault(); if (!fine) return; void act([{ cmd: "direct_port", port: wanted }]).then((done) => { if (done) onClose(); }); }}>
      <label className="field"><span className="label">Port, from 1024 to 65535</span>
        <input className="input mono" autoFocus inputMode="numeric" value={text} onChange={(e) => setText(e.target.value)} /></label>
      <p className="muted small">Other computers then need the address with this port, like 192.168.1.20:{fine ? wanted : 5000}.</p>
      <div className="row end">
        <button className="button secondary" type="button" onClick={onClose}>Cancel</button>
        <button className="button primary" type="submit" disabled={!fine}>Use this port</button>
      </div>
    </form>
  );
}

/** This app's own direct connections. */
export function DirectHost({ direct, onServer }: { direct: Direct; onServer: boolean }) {
  const { error } = useCore();
  const act: Act = async (commands) => {
    // First the firewall: once the port is open Windows asks a question of its own, and its
    // Cancel would keep others out.
    if (commands.some((command) => command.cmd === "direct_host" && command.enabled)) await askFirewall();
    for (const command of commands) await send(command);
    return true;
  };
  return <Host direct={direct} onServer={onServer} act={act} failed={directError(error)} service={false} onAllow={() => void firewallOpen().catch(() => undefined)} />;
}

/** Those of the service that shares this PC. Every change is made by an administrator, so nothing changes before one agreed. */
export function ServiceDirectHost({ direct, onServer }: { direct: ServiceDirect; onServer: boolean }) {
  const [failed, setFailed] = useState("");
  const [busy, setBusy] = useState(false);
  const [recent, setRecent] = useState<Recent[] | null>(null);
  const run: Act = async (commands) => {
    if (busy) return false;
    setFailed("");
    setBusy(true);
    let done = true;
    try {
      // One question to an administrator for all of them.
      const after = await serviceDirect(commands.length === 1 ? commands[0]! : { cmd: "all", commands });
      if (commands[0]?.cmd === "state") setRecent(after.recent);
    } catch (error) {
      setFailed(String(error));
      done = false;
    }
    setBusy(false);
    return done;
  };
  const shown: Direct = { ...direct, possible: "", callers: direct.callers.map((caller) => ({ ...caller, address: "" })), saved: [], recent: recent ?? [] };
  return (
    <>
      <Host direct={shown} onServer={onServer} act={run} failed={failed} service onAllow={() => void run([{ cmd: "direct_host", enabled: true }])} onRecent={recent ? undefined : () => void run([{ cmd: "state" }])} />
      <p className="muted small">{busy ? "Waiting for the administrator…" : "The Remvanta service does this on this PC. Each change needs an administrator."}</p>
    </>
  );
}

/** The switch, the password, and who may connect. `onRecent`: the list has to be asked for first. */
function Host({ direct, onServer, act, failed, service, onAllow, onRecent }: {
  direct: Direct; onServer: boolean; act: Act; failed: string; service: boolean; onAllow: () => void; onRecent?: () => void;
}) {
  const [form, setForm] = useState<"" | "first" | "password" | "port">("");
  const [removing, setRemoving] = useState<Known | null>(null);
  const [recent, setRecent] = useState(false);
  const reason = reachText(direct);
  const change = (on: boolean) => {
    if (on && !direct.has_password) setForm("first");
    else void act([{ cmd: "direct_host", enabled: on }]);
  };
  const address = direct.addresses[0] ? `${direct.addresses[0]}${direct.port === 47820 ? "" : `:${direct.port}`}` : "This computer is on no network";
  const [copied, setCopied] = useState(false);
  const copy = () => void navigator.clipboard.writeText(address).then(() => { setCopied(true); window.setTimeout(() => setCopied(false), 2000); });
  const last = [...direct.recent].reverse().slice(0, 20);
  return (
    <>
      <h2>Direct connections</h2>
      <div className="panel card">
        <Row title="Other computers can use this one with its password">
          {direct.possible ? "Not possible here" : <Switch label="Direct connections" checked={direct.enabled} onChange={change} />}
        </Row>
        {direct.enabled && !direct.possible && (
          <>
            <Row title="Address"><code>{address}</code>{direct.addresses[0] && <> <button className="button secondary compact" onClick={copy}>{copied ? "Copied" : "Copy"}</button></>}</Row>
            {direct.addresses.length > 1 && <Row title="Also at"><span className="muted small">{direct.addresses.slice(1).join(", ")}</span></Row>}
            <Row title="Password">Set <button className="button secondary compact" aria-label="Change password" onClick={() => setForm("password")}>Change…</button></Row>
            {direct.discoverable != null && <Row title="Let others on this network find it"><Switch label="Let others on this network find it" checked={direct.discoverable} onChange={(on) => void act([{ cmd: "direct_discoverable", enabled: on }])} /></Row>}
            <Row title="Port"><code>{direct.port}</code> <button className="button secondary compact" aria-label="Change port" onClick={() => setForm("port")}>Change…</button></Row>
          </>
        )}
      </div>
      {reason && <p className={direct.possible ? "muted small" : "banner danger"} role={direct.possible ? undefined : "alert"}>{reason}</p>}
      {direct.enabled && !direct.possible && <FirewallNote port={direct.port} service={service} onAllow={onAllow} />}
      {failed && <p className="banner danger" role="alert">{failed}</p>}
      {!direct.possible && (
        <p className="muted small">
          {direct.enabled
            ? `On, on every network this computer joins. Nobody here is asked; the banner shows while someone is connected.${direct.discoverable ? " Everyone on such a network can see its name and address." : ""}`
            : "Off. Turn it on to use this computer from another one that has Remvanta, by its address, on your network or over a VPN. No server is needed."}
          {direct.enabled && onServer && " Your server does not see these connections."}
        </p>
      )}
      {(form === "first" || form === "password") && <PasswordForm first={form === "first"} act={act} onClose={() => setForm("")} />}
      {form === "port" && <PortForm port={direct.port} act={act} onClose={() => setForm("")} />}
      {direct.enabled && direct.callers.length > 0 && (
        <>
          <h2>Computers that connect without the password</h2>
          <ul className="panel devices">
            {direct.callers.map((caller) => (
              <li className="device" key={caller.device_id}>
                <span className="device-main"><strong>{caller.name}</strong><span className="muted small">Last used {usedText(caller.last_used, Date.now())}</span></span>
                <span />
                <button className="button secondary compact" aria-label={`Remove ${caller.name}`} onClick={() => setRemoving(caller)}>Remove…</button>
              </li>
            ))}
          </ul>
        </>
      )}
      {direct.enabled && (last.length > 0 || onRecent) && (
        <p className="row"><button className="button secondary compact" aria-expanded={recent} onClick={() => { if (!recent) onRecent?.(); setRecent(!recent); }}>{recent ? "Hide recent connections" : "Show recent connections"}</button></p>
      )}
      {recent && direct.enabled && (
        <ul className="panel devices">{last.map((entry, i) => <li className="device" key={i}><span className="device-main">{recentText(entry)}<span className="muted small">{usedText(entry.at, Date.now())}</span></span></li>)}</ul>
      )}
      {removing && <Confirm title={`Remove ${removing.name}?`} action="Remove computer" danger onClose={() => setRemoving(null)}
        text="Its session ends now, and it needs the password to connect again. If someone else may know the password, change it too."
        onConfirm={() => void act([{ cmd: "direct_forget", device_id: removing.device_id }])} />}
    </>
  );
}

/** `all`: every saved entry of this computer. Removing it removes them all. */
export function SavedForm({ computer, all, onClose }: { computer: Known; all: Known[]; onClose: () => void }) {
  const [name, setName] = useState(computer.name);
  const [address, setAddress] = useState(computer.address);
  return (
    <form className="panel card" aria-label={`Change ${computer.name}`} onSubmit={(event) => { event.preventDefault(); void send({ cmd: "direct_saved", device_id: computer.device_id, name, address }); onClose(); }}>
      <label className="field"><span className="label">Name</span><input className="input" autoFocus value={name} onChange={(e) => setName(e.target.value)} /></label>
      <label className="field"><span className="label">Its address</span><input className="input mono" value={address} spellCheck={false} onChange={(e) => setAddress(e.target.value)} /></label>
      <div className="row end">
        <button className="button danger" type="button" onClick={() => { for (const one of all) void send({ cmd: "direct_remove", device_id: one.device_id }); onClose(); }}>Remove this address</button>
        <button className="button secondary" type="button" onClick={onClose}>Cancel</button>
        <button className="button primary" type="submit" disabled={!address.trim()}>Save</button>
      </div>
    </form>
  );
}

/** `name`: of a computer that was found on the network, not typed. */
interface Wanted { address: string; everything: boolean; name?: string }

export interface Calls {
  /** What is being called now: the buttons wait, and an answer belongs to it. */
  calling: boolean;
  asking: Wanted | null;
  /** The last call went to a found computer: what came of it is said there. */
  found: boolean;
  ask: (asking: Wanted | null) => void;
  call: (to: string, saved: Known | null, everything: boolean, word: string, name?: string) => void;
}

/** Calling computers by their address, for the list and for the form. */
export function useCalls(): Calls {
  const core = useCore();
  const [asking, setAsking] = useState<Wanted | null>(null);
  const [calling, setCalling] = useState<Wanted | null>(null);
  const [found, setFound] = useState(false);
  const failed = core.directFailed;
  const connected = Object.values(core.sessions).filter((s) => s.via === "direct" && s.role === "controller").length;

  // It worked: a window of its own shows the other computer.
  useEffect(() => { setCalling(null); setAsking(null); }, [connected]);
  // One from before this page was opened asks for nothing.
  const before = useRef(failed);
  useEffect(() => {
    if (!failed || failed === before.current) return;
    setFound(!!calling?.name);
    if (failedText(failed).askPassword) setAsking({ address: failed.address, everything: calling?.everything ?? false, name: calling?.name });
    setCalling(null);
    // A call the core made in place of the server's is not known here: never more than to look, then.
    // Only a new failure counts, not a change of what is being called.
    // eslint-disable-next-line
  }, [failed]);

  return {
    calling: !!calling, asking, ask: setAsking, found,
    call: (to, saved, everything, word, name) => {
      setCalling({ address: to, everything, name });
      setFound(!!name);
      void send(directCommand(to, saved, word, everything));
    },
  };
}

/** Asks for the password of the computer that is to be used for the first time. */
function AskPassword({ asking, calls }: { asking: Wanted; calls: Calls }) {
  const { calling, ask, call } = calls;
  const [password, setPassword] = useState("");
  return (
    <form className="panel card" aria-label="Password of the other computer" onSubmit={(event) => { event.preventDefault(); call(asking.address, null, asking.everything, password, asking.name); }}>
      <label className="field"><span className="label">Password of {asking.name ? `${asking.name} (${asking.address})` : asking.address}</span>
        <input className="input mono" type="password" autoFocus value={password} autoComplete="off" onChange={(e) => setPassword(e.target.value)} /></label>
      <p className="muted small">The password set on that computer. It is needed once and is not saved here.</p>
      <div className="row end">
        <button className="button secondary" type="button" onClick={() => ask(null)}>Cancel</button>
        <button className="button primary" type="submit" aria-label="Connect with password" disabled={!password || calling}>{calling ? "Connecting" : "Connect"}</button>
      </div>
    </form>
  );
}

const SYSTEMS: Record<string, string> = { windows: "Windows", macos: "Mac", linux: "Linux" };

/** The computers on this network that let themselves be found and were not used yet. */
export function FoundNearby({ calls }: { calls: Calls }) {
  const { found, directFailed: failed } = useCore();
  const { calling, asking, ask } = calls;
  // The core looks for half a minute each time, so nothing is sent once this page is left.
  useEffect(() => {
    const look = () => void windowSeen().then((seen) => { if (seen) void send({ cmd: "direct_search" }); });
    look();
    const timer = window.setInterval(look, 10000);
    window.addEventListener("focus", look);
    return () => { window.clearInterval(timer); window.removeEventListener("focus", look); };
  }, []);
  const text = foundText(found);
  const connect = (one: Nearby) => ask({ address: one.address, everything: true, name: one.name });
  return (
    <>
      <h2>Found on your network</h2>
      {failed && calls.found && <p className="banner danger" role="alert">{failedText(failed).text}</p>}
      {text ? <p className="muted small">{text}</p> : (
        <ul className="panel devices" aria-label="Found on your network">
          {found?.items.map((one) => (
            <li className="device" key={one.device_id}>
              <span className="device-main"><strong>{one.name}</strong><span className="muted small">{[SYSTEMS[one.platform], one.address].filter(Boolean).join(" · ")}</span></span>
              <span />
              <button className="button primary compact" disabled={calling} aria-label={`Connect to ${one.name} at ${one.address}`} onClick={() => connect(one)}>Connect</button>
            </li>
          ))}
        </ul>
      )}
      {asking?.name && <AskPassword key={asking.address} asking={asking} calls={calls} />}
    </>
  );
}

/** The way in to a computer by its address. */
export function ByAddress({ direct, calls }: { direct: Direct; calls: Calls }) {
  const [address, setAddress] = useState("");
  const { calling, asking, ask, call } = calls;
  const failed = useCore().directFailed;

  const start = (event: FormEvent) => {
    event.preventDefault();
    const saved = openFor(address, direct.saved);
    if (saved) call(saved.address, saved, true, "");
    else ask({ address: address.trim(), everything: true });
  };
  return (
    <>
      <h2>Connect by address</h2>
      {failed && !calls.found && <p className="banner danger" role="alert">{failedText(failed).text}</p>}
      <form className="panel card" onSubmit={start} aria-label="Connect by address">
        <label className="field"><span className="label">Address of a computer that has Remvanta</span>
          <span className="row">
            <input className="input mono" value={address} placeholder="192.168.1.20" spellCheck={false} autoComplete="off" onChange={(e) => setAddress(e.target.value)} />
            <button className="button primary" type="submit" aria-label="Connect by address" disabled={!address.trim() || calling}>{calling ? "Connecting" : "Connect"}</button>
          </span></label>
        <p className="muted small">On that computer, turn on Direct connections under This computer. Both must be on one network or VPN. No server is needed.</p>
      </form>
      {asking && !asking.name && <AskPassword key={asking.address} asking={asking} calls={calls} />}
    </>
  );
}
