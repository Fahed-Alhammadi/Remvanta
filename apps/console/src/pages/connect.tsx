import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import type { Device } from "../api";
import { connectionNames } from "../format";
import { gatewayEnding, gatewayRefusal } from "../gateway/endings";
import { Remote } from "../gateway/remote";
import type { RemoteState, SignIn } from "../gateway/remote";
import { useLoad } from "../hooks";
import { navigate, useTitle } from "../router";
import { Badge, Button, CopyButton, Dialog, Empty, Field, Link, LoadError, PageHead, useToast } from "../ui";

/** Shows and controls a computer that is reached by RDP or VNC through the server. */
export function ConnectDevice({ id }: { id: string }) {
  const device = useLoad(() => api.get<Device>(`/devices/${id}`), [id]);
  const d = device.data;
  const asks = d?.gateway?.credentials === "ask";
  // One try is one session. A try starts by itself when the sign-in is stored, and from the form when it is typed.
  const [attempt, setAttempt] = useState<{ n: number; signIn?: SignIn }>();
  const [state, setState] = useState<RemoteState>();
  const [pasting, setPasting] = useState(false);
  const remote = useRef<Remote | undefined>(undefined);
  const stage = useRef<HTMLDivElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const toast = useToast();
  const name = d?.name ?? "Computer";
  useTitle(`Connect to ${name}`);

  const ready = !!d && d.connection !== "app";
  useEffect(() => {
    if (ready && !asks && !attempt) setAttempt({ n: 1 });
  }, [ready, asks, attempt]);

  useEffect(() => {
    const box = stage.current;
    if (!attempt || !box) return;
    const r = new Remote(id, setState);
    remote.current = r;
    void r.start(box, attempt.signIn);
    // Leaving the page ends the session: a remote screen is never left open to a closed page.
    const leave = () => r.end();
    window.addEventListener("pagehide", leave);
    return () => {
      window.removeEventListener("pagehide", leave);
      r.end();
      box.querySelector(".remote-display")?.remove();
    };
  }, [id, attempt]);

  // When the keyboard comes back from the remote screen, it lands on Disconnect.
  const typing = state?.typing ?? false;
  const wasTyping = useRef(false);
  useEffect(() => {
    if (wasTyping.current && !typing && document.activeElement === document.body) stop.current?.focus();
    wasTyping.current = typing;
  }, [typing]);

  if (device.error && !d) {
    return (
      <>
        <nav className="crumbs" aria-label="Breadcrumb"><Link to="/devices">Devices</Link></nav>
        <div className="panel">
          {device.error.status === 404
            ? <Empty icon="monitor" title="No such device" action={<Link to="/devices" className="button secondary">Back to Devices</Link>}>It may have been removed, or you may not have access to it.</Empty>
            : <LoadError error={device.error} retry={device.reload} />}
        </div>
      </>
    );
  }
  if (d && d.connection === "app") {
    return (
      <div className="panel">
        <Empty icon="monitor" title="This computer uses the Remvanta app" action={<Link to={`/devices/${id}`} className="button secondary">Back to the device</Link>}>
          Connect to it from the Remvanta app on your own computer.
        </Empty>
      </div>
    );
  }

  const phase = state?.phase;
  const live = phase === "connected";
  const over = phase === "ended";
  const waitingForForm = asks && (!attempt || over);
  const ending = !over || !state ? undefined : state.code ? gatewayRefusal(state.code, state.message) : gatewayEnding(state.reason, state.detail);
  const kind = d ? connectionNames[d.connection] : "";
  const again = () => { setState(undefined); setAttempt({ n: (attempt?.n ?? 0) + 1 }); };

  return (
    <>
      <nav className="crumbs" aria-label="Breadcrumb">
        <Link to="/devices">Devices</Link><span aria-hidden="true">/</span><Link to={`/devices/${id}`}>{name}</Link><span aria-hidden="true">/</span><span>Connect</span>
      </nav>
      <PageHead title={name} sub={d ? `${kind} through your server. Nobody at that computer is asked.` : ""}>
        {over && !asks && <Button variant="primary" icon="refresh" onClick={again}>Connect again</Button>}
        {attempt && !over && <button ref={stop} type="button" className="button secondary" onClick={() => remote.current?.end()}>{live ? "Disconnect" : "Cancel"}</button>}
      </PageHead>

      {waitingForForm && d && (
        <SignInForm key={attempt?.n ?? 0} device={d} failed={over && state?.detail === "sign_in_refused"}
          onConnect={(signIn) => { setState(undefined); setAttempt({ n: (attempt?.n ?? 0) + 1, signIn }); }} />
      )}

      <section className="panel" aria-label="The computer's screen">
        <div className="panel-head">
          <div className="grow row-wrap" role="status">
            {live && <Badge tone="success" icon="check">Connected</Badge>}
            {live && state && !state.control && <Badge tone="neutral" icon="info">View only</Badge>}
            {live && typing && <Badge tone="info" icon="info">Your keyboard is on that computer</Badge>}
            {(phase === "asking" || phase === "connecting") && <Badge tone="neutral" icon="clock">Connecting</Badge>}
            {over && <Badge tone="neutral" icon="stop">Not connected</Badge>}
            {!phase && <Badge tone="neutral" icon="clock">Not connected yet</Badge>}
          </div>
          {live && state?.control && <Button compact onClick={() => remote.current?.sendCtrlAltDelete()}>Send Ctrl+Alt+Del</Button>}
          {live && state?.clipboard && <Button compact icon="clipboard" onClick={() => setPasting(true)}>Send text</Button>}
          {live && <Button compact onClick={() => void stage.current?.requestFullscreen?.().catch(() => {})}>Full screen</Button>}
        </div>
        {live && state?.remoteText && (
          <div className="panel-body">
            <div className="banner info"><span className="grow">Text was copied on that computer.</span><CopyButton value={state.remoteText} label="Copy that text here" /></div>
          </div>
        )}
        <div ref={stage} className={`stage remote${live ? " live" : ""}${state?.control ? " control" : ""}`}
          {...(live && state?.control ? { tabIndex: 0, role: "application", "aria-label": `Screen of ${name}. Keys typed here go to that computer. Press Control, Alt and Shift together to get your keyboard back.` } : {})}>
          {over && ending ? (
            <div className="stage-note" role="status">
              <h2>{ending[0]}</h2>
              <p>{ending[1]}</p>
              {state?.message && !state.code && state.detail === "gateway_failed" && <p className="small">It said: {state.message}</p>}
              {state?.code === "MFA_REQUIRED"
                ? <Link to="/account" className="button secondary">Open your Account page</Link>
                : <Button onClick={() => navigate(`/devices/${id}`)}>Back to the device</Button>}
            </div>
          ) : !live && (
            <div className="stage-note" role="status" aria-busy={!!phase}>
              {phase === "asking" && <><h2>Asking your server</h2><p>It checks that you may connect to this computer.</p></>}
              {phase === "connecting" && <><h2>Connecting to {name}</h2><p>Your server signs in there and waits for the first picture.</p></>}
              {!phase && (asks ? <><h2>Sign in to connect</h2><p>This computer's user name and password are not stored on your server.</p></> : <h2>Getting ready</h2>)}
            </div>
          )}
        </div>
        {live && state?.control && (
          <p className="panel-body muted small">
            Click the screen to type on that computer. Press Ctrl+Alt+Shift together to get your keyboard back.
          </p>
        )}
      </section>

      {pasting && (
        <SendText onClose={() => setPasting(false)} onSend={(text) => {
          remote.current?.sendText(text);
          toast("The text is on that computer's clipboard. Paste it there.");
        }} />
      )}
    </>
  );
}

function SignInForm({ device, failed, onConnect }: { device: Device; failed: boolean; onConnect: (signIn: SignIn) => void }) {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const rdp = device.connection === "rdp";
  return (
    <form className="panel" aria-label="Sign in to that computer" onSubmit={(e) => { e.preventDefault(); onConnect({ username: username.trim(), password }); }}>
      <div className="panel-head"><h2>Sign in to {device.name}</h2></div>
      <div className="panel-body stack">
        {failed && <div className="banner warning" role="alert"><span>The computer refused that user name or password.</span></div>}
        <div className="cap-grid">
          <Field label={rdp ? "User name" : "User name (if it asks for one)"}>
            <input className="input" value={username} onChange={(e) => setUsername(e.target.value)} maxLength={256} required={rdp}
              autoComplete="off" autoCapitalize="none" autoCorrect="off" spellCheck={false} data-autofocus />
          </Field>
          <Field label="Password" hint="Used for this one connection. Your server does not store it.">
            <input className="input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} maxLength={1024} autoComplete="off" />
          </Field>
        </div>
        <div><Button variant="primary" type="submit">Connect</Button></div>
      </div>
    </form>
  );
}

/** Text typed or pasted here is put on the remote computer's clipboard. */
function SendText({ onClose, onSend }: { onClose: () => void; onSend: (text: string) => void }) {
  const [text, setText] = useState("");
  useEffect(() => {
    // Where the browser allows it, start with what is on this computer's clipboard.
    navigator.clipboard?.readText?.().then((t) => setText((now) => now || t), () => {});
  }, []);
  return (
    <Dialog title="Send text to that computer" onClose={onClose} onSubmit={() => { onSend(text); onClose(); }} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" disabled={!text}>Send text</Button></>
    }>
      <Field label="Text" hint="It goes on that computer's clipboard. Paste it there with Ctrl+V.">
        <textarea className="input textarea" rows={6} value={text} onChange={(e) => setText(e.target.value)} maxLength={262144} data-autofocus />
      </Field>
    </Dialog>
  );
}
