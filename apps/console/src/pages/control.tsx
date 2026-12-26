import { useEffect, useRef, useState } from "react";
import type { Device } from "../api";
import { allowAccess } from "../readiness";
import { navigate, useTitle } from "../router";
import { useSession } from "../session";
import { Badge, Button, CopyButton, Link, PageHead, RouteBadge, useToast } from "../ui";
import { displayLabel } from "../viewer/displays";
import { chord, keyMessage, keysToSend, pictureBox, pointerMessage, wheelMessage } from "../viewer/input";
import { Session, idle } from "../viewer/session";
import type { SessionState } from "../viewer/session";
import { FilesPanel, saveHere } from "./files";
import { SendText } from "./sendtext";

/** Why a session is over, in the words of the person at the browser. */
const endings: Record<string, [string, string]> = {
  ended_by_controller: ["You disconnected", "The session is over. Nothing of the screen was kept."],
  ended_by_host: ["The session was ended at that computer", "Someone there stopped it."],
  declined_by_host: ["The request was declined", "The person at that computer said no."],
  approval_timeout: ["Nobody answered at that computer", "The request waits for a short time and then gives up. To connect when nobody is there, someone has to allow it on that computer."],
  peer_unverified: ["That computer could not be verified", "Its identity did not pass the checks, so nothing was shown. If it was set up again, an owner can tell you. Otherwise treat this as a warning."],
  device_revoked: ["Access was removed", "This browser or that computer was removed while the session was open."],
  max_duration: ["The session reached its time limit", "Your organization limits how long one session may last."],
  connection_failed: ["The connection could not be made", "The two sides could not reach each other, directly or through the relay."],
  connection_lost: ["The connection to the server was lost", "Check the network and try again."],
  capture_failed: ["That computer could not capture its screen", "Its screen capture failed, so there was nothing to show. The log file on that computer says more."],
  permission_missing: ["That computer may not share its screen", "It needs the permission to record the screen. Someone there can give it in the system's settings."],
  lease_expired: ["That computer lost contact with the server", "It stopped sharing by itself, as it must when the server cannot be reached."],
  unattended_refused: ["That computer refused the connection", "Nobody there approved it, and it does not let you in without that. Its log file says why."],
  app_closed: ["The app on that computer was closed", "Remvanta was closed there, which ends every session."],
  unenrolled: ["That computer was removed from the server", "It no longer belongs to this server."],
  policy_changed: ["The rules changed", "The group or its policy was changed while you were connected."],
  unknown: ["The session ended", "That computer gave a reason this version does not know."],
};

/** What the server said when it refused the request, by its code. */
const refusals: Record<string, [string, string]> = {
  OFFLINE: ["That computer is offline", "It is switched off, asleep, or Remvanta is not running on it."],
  BUSY: ["Someone is already connected", "One person at a time can use a computer."],
  MFA_REQUIRED: ["Turn on two-step sign-in first", "Connecting when nobody is there needs it. You set it up on your Account page."],
  STEP_UP_REQUIRED: ["Confirm that it is you", "Sign out and in again with your second step, then connect."],
  UNATTENDED_OFF: ["Unattended access is off on that computer", "Someone there has to turn it on."],
  UNATTENDED_NOT_ALLOWED: ["The policy does not allow this", "The policy of that computer's group does not let anyone connect when nobody is there."],
  UPDATE_REQUIRED: ["Update Remvanta on that computer", "Its version is too old to be used from a browser when nobody is there."],
};

const clipboardErrors: Record<string, string> = {
  not_text: "There is no text on that computer's clipboard.",
  too_large: "That text is too long. The limit is 64 KB.",
  busy: "That computer is busy. Try again in a moment.",
};

const SOUND = "remvanta.sound";

/** Shows and controls a computer that runs the Remvanta app. */
export function ControlDevice({ id, device }: { id: string; device: Device }) {
  const { user } = useSession();
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<SessionState>(idle);
  const [typing, setTyping] = useState(false);
  const [pasting, setPasting] = useState(false);
  const [remoteText, setRemoteText] = useState("");
  const [showFiles, setShowFiles] = useState(false);
  // Sound is asked for only when the person wants it: a computer starts recording what it plays for it.
  const [sound, setSound] = useState(() => localStorage.getItem(SOUND) === "on");
  const session = useRef<Session | undefined>(undefined);
  const video = useRef<HTMLVideoElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const toast = useToast();
  const name = state.peerName || device.name;
  const sendKeys = keysToSend(device.platform, device.os_version);
  // A viewer only watches. So does everyone with an app from before 0.3.0 on that computer.
  const mayControl = user.role !== "viewer" && device.control_from_browser === true;
  useTitle(`${mayControl ? "Connect to" : "Watch"} ${name}`);

  useEffect(() => {
    setState(idle);
    setRemoteText("");
    const s = new Session(user.id, id, ["view", ...(mayControl ? ["control", "clipboard", "files", "browse"] : []), ...(localStorage.getItem(SOUND) === "on" ? ["audio"] : [])], setState, saveHere);
    session.current = s;
    void s.start();
    // Leaving the page ends the session: a screen is never left streaming to a closed page.
    const leave = () => s.end();
    window.addEventListener("pagehide", leave);
    return () => { window.removeEventListener("pagehide", leave); s.end(); };
  }, [user.id, id, attempt, mayControl]);

  useEffect(() => {
    if (video.current && video.current.srcObject !== (state.stream ?? null)) video.current.srcObject = state.stream ?? null;
  }, [state.stream]);

  useEffect(() => {
    // Not an attribute: React sets `muted` only when the element is made.
    if (video.current) video.current.muted = !sound;
  }, [sound, state.stream]);
  const switchSound = () => {
    const on = !sound;
    localStorage.setItem(SOUND, on ? "on" : "off");
    setSound(on);
    // This session has no sound: a new one asks for it.
    if (on && !state.sound) setAttempt(attempt + 1);
    if (!on) session.current?.noSound();
  };

  const live = state.phase === "connected" || state.phase === "reconnecting";
  const controlling = live && state.control && !!state.stream;

  // The mouse and the keyboard, while this session may control.
  useEffect(() => {
    const box = stage.current;
    const picture = video.current;
    const s = session.current;
    if (!controlling || !box || !picture || !s) return;
    const where = () => pictureBox(picture.getBoundingClientRect(), picture.videoWidth, picture.videoHeight);
    // One move for each picture the browser draws is as much as anyone can see.
    let move: PointerEvent | undefined;
    let frame = 0;
    const pointer = (e: PointerEvent) => {
      if (e.type === "pointermove") {
        move = e;
        frame ||= requestAnimationFrame(() => {
          frame = 0;
          if (move) s.input(pointerMessage(move, where()), true);
        });
        return;
      }
      if (e.type === "pointerdown") {
        box.focus({ preventScroll: true });
        picture.setPointerCapture?.(e.pointerId);
      }
      s.input(pointerMessage(e, where()));
      e.preventDefault();
    };
    const wheel = (e: WheelEvent) => { s.input(wheelMessage(e)); e.preventDefault(); };
    const menu = (e: Event) => e.preventDefault();
    const held = new Set<string>();
    const key = (e: KeyboardEvent) => {
      const down = e.type === "keydown";
      if (down) held.add(e.code); else held.delete(e.code);
      // Control, Alt and Shift together give the keyboard back to this page.
      if (down && e.ctrlKey && e.altKey && e.shiftKey && ["Control", "Alt", "Shift"].includes(e.key)) {
        e.preventDefault();
        box.blur();
        return;
      }
      s.input(keyMessage(e.code, down));
      e.preventDefault();
    };
    const blur = () => { held.clear(); s.release(); setTyping(false); };
    const focus = () => setTyping(true);
    for (const type of ["pointermove", "pointerdown", "pointerup"] as const) picture.addEventListener(type, pointer);
    picture.addEventListener("wheel", wheel, { passive: false });
    picture.addEventListener("contextmenu", menu);
    box.addEventListener("keydown", key);
    box.addEventListener("keyup", key);
    box.addEventListener("blur", blur);
    box.addEventListener("focus", focus);
    return () => {
      for (const type of ["pointermove", "pointerdown", "pointerup"] as const) picture.removeEventListener(type, pointer);
      picture.removeEventListener("wheel", wheel);
      picture.removeEventListener("contextmenu", menu);
      box.removeEventListener("keydown", key);
      box.removeEventListener("keyup", key);
      box.removeEventListener("blur", blur);
      box.removeEventListener("focus", focus);
      if (frame) cancelAnimationFrame(frame);
      s.release();
      setTyping(false);
    };
  }, [controlling]);

  // When the keyboard comes back from the remote screen, it lands on Disconnect.
  const wasTyping = useRef(false);
  useEffect(() => {
    if (wasTyping.current && !typing && document.activeElement === document.body) stop.current?.focus();
    wasTyping.current = typing;
  }, [typing]);

  const refusal = state.refusal ? refusals[state.refusal] : undefined;
  const ending = refusal ?? endings[state.reason] ?? ["The session ended", state.message || "It ended before the screen could be shown."];
  // Where the switch for that is depends on the version of the app there.
  const where = state.refusal === "UNATTENDED_OFF" || (!refusal && state.reason === "approval_timeout") ? ` ${allowAccess(device)}` : "";
  const waiting: Record<string, [string, string]> = {
    preparing: ["Getting this browser ready", "It proves to your server which browser this is."],
    waiting: state.unattended
      ? ["Connecting", "Nobody at that computer is asked. Being in its group lets you in."]
      : ["Waiting for someone at that computer", `The person there sees your name and that you are asking to ${mayControl ? "use" : "watch"} it.`],
    connecting: ["Connecting", "That computer's identity is being checked before anything is shown."],
    connected: ["Waiting for the first picture", ""],
    reconnecting: ["Reconnecting", "The picture will come back when the connection does."],
  };

  const fetchText = async () => {
    const answer = await session.current?.fetchClipboard();
    if (answer && "text" in answer) setRemoteText(answer.text);
    else toast(clipboardErrors[answer?.error ?? ""] ?? "That computer's clipboard could not be read.");
  };
  const sendText = async (text: string) => {
    const answer = await session.current?.sendClipboard(text);
    toast(answer === "ok" ? "The text is on that computer's clipboard. Paste it there." : clipboardErrors[answer ?? ""] ?? "The text could not be sent.");
  };
  const sub = !mayControl
    ? (user.role === "viewer" ? "View only. Your role lets you watch." : "View only. Update Remvanta on that computer to control it from a browser.")
    : device.unattended_allowed && device.unattended_enabled ? "From this browser. Nobody at that computer is asked." : "From this browser. Someone at that computer is asked first.";

  return (
    <>
      <nav className="crumbs" aria-label="Breadcrumb">
        <Link to="/devices">Devices</Link><span aria-hidden="true">/</span><Link to={`/devices/${id}`}>{name}</Link><span aria-hidden="true">/</span><span>{mayControl ? "Connect" : "Watch"}</span>
      </nav>
      <PageHead title={name} sub={sub}>
        {state.phase === "ended"
          ? <Button variant="primary" icon="refresh" onClick={() => setAttempt(attempt + 1)}>Connect again</Button>
          : <button ref={stop} type="button" className="button secondary" onClick={() => session.current?.end()}>{live ? "Disconnect" : "Cancel"}</button>}
      </PageHead>

      <section className="panel" aria-label="The computer's screen">
        <div className="panel-head">
          <div className="grow row-wrap" role="status">
            {state.trust === "verified" && <Badge tone="success" icon="check">Encrypted · Verified device</Badge>}
            {state.trust === "unverified" && <Badge tone="warning" icon="alert">Encrypted · Not yet verified</Badge>}
            {state.trust === "" && state.phase !== "ended" && <Badge tone="neutral" icon="clock">Not connected yet</Badge>}
            {state.phase === "ended" && <Badge tone="neutral" icon="stop">Not connected</Badge>}
            {live && !state.control && <Badge tone="neutral" icon="info">View only</Badge>}
            {live && state.route && <RouteBadge route={state.route} />}
            {live && typing && <Badge tone="info" icon="info">Your keyboard is on that computer</Badge>}
            {state.phase === "reconnecting" && <Badge tone="warning" icon="refresh">Reconnecting</Badge>}
          </div>
          {live && state.displays.length > 1 && (
            <select className="select auto" aria-label="Screen" value={state.currentDisplay} onChange={(e) => session.current?.selectDisplay(e.target.value)}>
              {state.displays.map((d, i) => <option key={d.id} value={d.id}>{displayLabel(d, i + 1)}</option>)}
            </select>
          )}
          {controlling && (
            <select className="select auto" aria-label="Send keys" value="" onChange={(e) => {
              const keys = sendKeys.find(([label]) => label === e.target.value)?.[1];
              for (const message of keys ? chord(keys) : []) session.current?.input(message);
            }}>
              <option value="">Send keys</option>
              {sendKeys.map(([label]) => <option key={label} value={label}>{label}</option>)}
            </select>
          )}
          {live && state.clipboard && <Button compact icon="clipboard" onClick={() => setPasting(true)}>Send text</Button>}
          {live && state.clipboard && <Button compact onClick={() => void fetchText()}>Get its clipboard</Button>}
          {live && state.files && <Button compact icon="folder" aria-pressed={showFiles} onClick={() => setShowFiles(!showFiles)}>Files</Button>}
          {live && device.capabilities.includes("audio") && <Button compact aria-pressed={sound && state.sound} onClick={switchSound}>{sound && state.sound ? "Sound off" : "Sound on"}</Button>}
          {live && <Button compact onClick={() => void stage.current?.requestFullscreen?.().catch(() => {})}>Full screen</Button>}
        </div>
        {live && remoteText && (
          <div className="panel-body">
            <div className="banner info"><span className="grow">The text from that computer's clipboard is ready.</span><CopyButton value={remoteText} label="Copy that text here" /></div>
          </div>
        )}
        <div ref={stage} className={`stage screen${controlling ? " control" : ""}`}
          {...(controlling ? { tabIndex: 0, role: "application", "aria-label": `Screen of ${name}. Keys typed here go to that computer. Press Control, Alt and Shift together to get your keyboard back.` } : {})}>
          <video ref={video} className={live && state.stream ? "" : "hidden"} autoPlay playsInline muted aria-label={`Screen of ${name}`} />
          {state.phase === "ended" ? (
            <div className="stage-note" role="status">
              <h2>{ending[0]}</h2>
              <p>{ending[1]}{where}</p>
              {state.refusal && !refusal && state.message && <p className="small">The server said: {state.message}</p>}
              {state.refusal === "MFA_REQUIRED"
                ? <Link to="/account" className="button secondary">Open your Account page</Link>
                : <Button onClick={() => navigate(`/devices/${id}`)}>Back to the device</Button>}
            </div>
          ) : !(live && state.stream) && (
            <div className="stage-note" role="status" aria-busy="true">
              <h2>{waiting[state.phase]![0]}</h2>
              {waiting[state.phase]![1] && <p>{waiting[state.phase]![1]}</p>}
            </div>
          )}
        </div>
        {controlling && (
          <p className="panel-body muted small">
            Click the screen to type on that computer. Press Ctrl+Alt+Shift together to get your keyboard back.
          </p>
        )}
      </section>

      {live && state.files && showFiles && session.current?.files && (
        <FilesPanel key={attempt} files={session.current.files} transfers={state.transfers} browse={state.browse} onClose={() => setShowFiles(false)} />
      )}

      {state.trust !== "" && state.phase !== "ended" && (
        <section className="panel" aria-labelledby="identity">
          <div className="panel-head"><h2 id="identity">Is this the right computer?</h2></div>
          <div className="panel-body stack-sm">
            <div className="row-wrap"><span className="mono verify-code">{state.code}</span><CopyButton value={state.code} label="Copy verification code" /></div>
            {state.trust === "verified" ? (
              <p className="muted">You compared this code on this browser before. It would be refused if that computer's key had changed since.</p>
            ) : (
              <>
                <p className="muted">
                  The connection is encrypted and this browser will refuse a different key from now on. To be sure it is the right computer,
                  compare this code once with the one Remvanta shows on that computer.
                </p>
                <div><Button onClick={() => void session.current?.markVerified()}>The codes match</Button></div>
              </>
            )}
            {state.keyProtection === "software" && <p className="muted small">That computer keeps its key in software, not in secure hardware.</p>}
          </div>
        </section>
      )}

      {pasting && <SendText onClose={() => setPasting(false)} onSend={(text) => void sendText(text)} />}
    </>
  );
}
