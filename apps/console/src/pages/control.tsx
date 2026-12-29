import { useEffect, useRef, useState } from "react";
import type { DragEvent } from "react";
import type { Device } from "../api";
import { allowAccess, whyAsked } from "../readiness";
import { navigate, useTitle } from "../router";
import { useSession } from "../session";
import { inOwnWindow } from "../sessionwindow";
import { Badge, Button, CopyButton, Dialog, Link, RouteBadge, useToast } from "../ui";
import { Connection } from "../viewer/connection";
import { readDropped } from "../viewer/dropped";
import type { Dropped } from "../viewer/dropped";
import { play } from "../viewer/playback";
import { displayLabel } from "../viewer/displays";
import { chord, keyMessage, keysToSend, pictureBox, pointerMessage, wheelMessage } from "../viewer/input";
import { lockKeyboard, unlockKeyboard } from "../viewer/keyboard";
import { Session, idle } from "../viewer/session";
import { useMirror } from "../viewer/mirror";
import type { SessionState } from "../viewer/session";
import { always } from "../viewer/tunnel";
import { FilesPanel, TOO_MANY, Transfers, saveHere, why } from "./files";
import { SendText } from "./sendtext";

/** Why a session is over, in the words of the person at the browser. */
const endings: Record<string, [string, string]> = {
  ended_by_controller: ["You disconnected", "The session is over. Nothing of the screen was kept."],
  ended_by_host: ["The session was ended at that computer", "Someone there stopped it."],
  declined_by_host: ["The request was declined", "The person at that computer said no."],
  approval_timeout: ["Nobody answered at that computer", "The request waits for a short time and then gives up."],
  peer_unverified: ["That computer could not be verified", "Its identity did not pass the checks, so nothing was shown. If it was set up again, an owner can tell you. Otherwise treat this as a warning."],
  device_revoked: ["Access was removed", "This browser or that computer was removed while the session was open."],
  max_duration: ["The session reached its time limit", "Your organization limits how long one session may last."],
  connection_failed: ["The connection could not be made", "The two sides could not reach each other, directly or through the server. The guide 'When a session fails' says where to look."],
  connection_lost: ["The connection to the server was lost", "Check the network and try again."],
  page_error: ["Something went wrong in this page", "That was not the computer's fault. Load the page again, then connect."],
  capture_failed: ["That computer could not capture its screen", "Its screen capture failed, so there was nothing to show. The log file on that computer says more."],
  permission_missing: ["That computer may not share its screen", "It needs the permission to record the screen. Someone there can give it in the system's settings."],
  lease_expired: ["That computer lost contact with the server", "It stopped sharing by itself, as it must when the server cannot be reached."],
  unattended_refused: ["That computer refused the connection", "Nobody there approved it, and it does not let you in without that. Its log file says why."],
  app_closed: ["The app on that computer was closed", "Remvanta was closed there, which ends every session."],
  unenrolled: ["That computer was removed from the server", "It no longer belongs to this server."],
  policy_changed: ["The rules changed", "The server's rule for that computer was changed while you were connected."],
  user_changed: ["Your account changed", "Your account on this server was changed, which ends its open sessions."],
  membership_changed: ["The rules changed", "What you may do on that computer was changed while you were connected."],
  negotiation_timeout: ["The connection could not be made", "The two sides did not find each other in time."],
  reconnect_timeout: ["The connection was interrupted", "It did not come back in time."],
  ended_by_admin: ["The session was ended", "An owner or admin of this server stopped it."],
  other_tab: ["You connected to it in another window", "A computer can be used in one window at a time, so the session here ended."],
  signed_out: ["You signed out", "Signing out ends the sessions in this browser."],
  unknown: ["The session ended", "That computer gave a reason this version does not know."],
};

/** Why there is no session, by the server's code. The first two are the page's own: the server said nothing. */
const refusals: Record<string, [string, string]> = {
  UNREACHABLE: ["Your server cannot be reached", "Check that it is running and that this computer is online, then connect again."],
  BAD_RESPONSE: ["Your server cannot be reached", "Something in front of it answered instead. Check that the server is running, then connect again."],
  OFFLINE: ["That computer is offline", "It is switched off, asleep, or Remvanta is not running on it."],
  BUSY: ["Someone is already connected", "One person at a time can use a computer."],
  MFA_REQUIRED: ["Turn on two-step sign-in first", "Connecting when nobody is there needs it. You set it up on your Account page."],
  STEP_UP_REQUIRED: ["Confirm that it is you", "Press Connect again and use your passkey or a code."],
  UNATTENDED_OFF: ["Unattended access is off on that computer", "Someone there has to turn it on."],
  UNATTENDED_NOT_ALLOWED: ["The server's rule does not allow this", "It does not let anyone connect to that computer when nobody is there."],
  UPDATE_REQUIRED: ["Update Remvanta on that computer", "Its version is too old to be used from a browser when nobody is there."],
};

const clipboardErrors: Record<string, string> = {
  not_text: "There is no text on that computer's clipboard.",
  too_large: "That text is too long. The limit is 64 KB.",
  busy: "That computer is busy. Try again in a moment.",
};

/** Why the session does not go through the server although the person wants it to. */
const noTunnel = {
  computer: "You chose to always go through the server, but Remvanta on that computer is too old for it. This session goes the usual way. Update Remvanta there.",
  browser: "You chose to always go through the server, but this browser cannot show a picture that comes that way. This session goes the usual way.",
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
  const [checking, setChecking] = useState(false);
  // The folder that is open under Get files, and whether something hangs over this window.
  const openFolder = useRef<string | undefined>(undefined);
  const [over, setOver] = useState(false);
  // Sound is asked for only when the person wants it: a computer starts recording what it plays for it.
  const [sound, setSound] = useState(() => localStorage.getItem(SOUND) === "on");
  // The browser holds the sound back until somebody clicks on this page.
  const [hushed, setHushed] = useState(false);
  const [full, setFull] = useState(false);
  const [locked, setLocked] = useState(false);
  const connection = useRef<Connection | undefined>(undefined);
  const panel = useRef<HTMLElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  // The picture that comes through the server is drawn on the canvas, which then lies over the video.
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const toast = useToast();
  const name = state.peerName || device.name;
  const sendKeys = keysToSend(device.platform, device.os_version);
  // A viewer only watches. So does everyone with an app from before 0.3.0 on that computer.
  const mayControl = user.role !== "viewer" && device.control_from_browser === true;
  useTitle(name);

  useEffect(() => {
    setState(idle);
    setRemoteText("");
    const c = new Connection(user.id, id, (onChange, again) => new Session(user.id, id,
      ["view", ...(mayControl ? ["control", "clipboard", "files", "browse"] : []), ...(localStorage.getItem(SOUND) === "on" ? ["audio"] : [])], onChange, saveHere, again,
      { always: always.get(id), canvas: () => canvas.current }), setState);
    connection.current = c;
    c.start();
    // Leaving the page ends the session: a screen is never left streaming to a closed page.
    // It also stops a page that waits to connect again.
    const leave = () => c.end(undefined, true);
    window.addEventListener("pagehide", leave);
    return () => { window.removeEventListener("pagehide", leave); c.end(); };
  }, [user.id, id, attempt, mayControl]);

  useEffect(() => {
    if (video.current && video.current.srcObject !== (state.stream ?? null)) video.current.srcObject = state.stream ?? null;
  }, [state.stream]);

  useEffect(() => {
    // Not an attribute: React sets `muted` only when the element is made.
    if (video.current && state.stream) return play(video.current, sound && state.sound, setHushed);
    setHushed(false);
  }, [sound, state.sound, state.stream]);
  // It stays on when this way cannot bring it: another one may.
  const soundOn = sound && (state.sound || state.soundless);
  const switchSound = () => {
    const on = !soundOn;
    localStorage.setItem(SOUND, on ? "on" : "off");
    setSound(on);
    // This session has no sound: a new one asks for it.
    if (on && !state.sound) setAttempt(attempt + 1);
    if (!on) connection.current?.session?.noSound();
  };

  useEffect(() => { window.remvantaOpen = state.phase !== "ended"; return () => { window.remvantaOpen = false; }; }, [state.phase]);

  const live = state.phase === "connected" || state.phase === "reconnecting";
  const shown = live ? state.picture : "";
  const controlling = state.control && shown !== "";
  // It shows the very screen this page is on.
  const [itself, setItself] = useState(false);
  /** Somebody read that and went on: it is not said again on this page. */
  const told = useRef(false);
  const marks = useMirror(id, shown !== "", state.displays.length < 2, () => (onCanvas.current ? canvas.current : video.current), () => { if (!told.current) setItself(true); told.current = true; });
  const onCanvas = useRef(false);
  /** Sends the mouse move that waits for the browser's next picture. */
  const sendMove = useRef(() => {});
  onCanvas.current = shown === "canvas";

  // The mouse and the keyboard, while this session may control.
  useEffect(() => {
    const box = stage.current;
    const pictures: HTMLElement[] = [video.current, canvas.current].filter((p) => p !== null);
    const s = connection.current?.session;
    if (!controlling || !box || !s) return;
    // Asked each time: the path and the picture's size can change while this goes on.
    const where = () => {
      const [v, c] = [video.current!, canvas.current!];
      return onCanvas.current ? pictureBox(c.getBoundingClientRect(), c.width, c.height) : pictureBox(v.getBoundingClientRect(), v.videoWidth, v.videoHeight);
    };
    // One move for each picture the browser draws is as much as anyone can see.
    let move: PointerEvent | undefined;
    let frame = 0;
    const moved = (inTurn: boolean) => {
      cancelAnimationFrame(frame);
      frame = 0;
      if (move) s.input(pointerMessage(move, where()), !inTurn);
      move = undefined;
    };
    // What follows it must find the mouse there. So it goes the same way, in its turn.
    sendMove.current = () => moved(true);
    const pointer = (e: PointerEvent) => {
      if (e.type === "pointermove") {
        move = e;
        frame ||= requestAnimationFrame(() => moved(false));
        return;
      }
      sendMove.current();
      if (e.type === "pointerdown") {
        box.focus({ preventScroll: true });
        (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
      }
      s.input(pointerMessage(e, where()));
      e.preventDefault();
    };
    const wheel = (e: WheelEvent) => { sendMove.current(); s.input(wheelMessage(e)); e.preventDefault(); };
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
      sendMove.current();
      s.input(keyMessage(e.code, down));
      e.preventDefault();
    };
    // The system took the touch over, and no pointerup comes. Where it was is not said either, so everything is let go.
    const cancelled = () => { sendMove.current(); s.release(); };
    const blur = () => { held.clear(); sendMove.current(); s.release(); setTyping(false); };
    const focus = () => setTyping(true);
    for (const picture of pictures) {
      for (const type of ["pointermove", "pointerdown", "pointerup"] as const) picture.addEventListener(type, pointer);
      picture.addEventListener("pointercancel", cancelled);
      picture.addEventListener("wheel", wheel, { passive: false });
      picture.addEventListener("contextmenu", menu);
    }
    box.addEventListener("keydown", key);
    box.addEventListener("keyup", key);
    box.addEventListener("blur", blur);
    box.addEventListener("focus", focus);
    // It kept the focus while the session before broke off: the person goes on typing there.
    if (document.activeElement === box && document.hasFocus()) focus();
    return () => {
      for (const picture of pictures) {
        for (const type of ["pointermove", "pointerdown", "pointerup"] as const) picture.removeEventListener(type, pointer);
        picture.removeEventListener("pointercancel", cancelled);
        picture.removeEventListener("wheel", wheel);
        picture.removeEventListener("contextmenu", menu);
      }
      box.removeEventListener("keydown", key);
      box.removeEventListener("keyup", key);
      box.removeEventListener("blur", blur);
      box.removeEventListener("focus", focus);
      cancelAnimationFrame(frame);
      sendMove.current = () => {};
      s.release();
      setTyping(false);
    };
  }, [controlling, state.id]);

  // Full screen takes the whole panel, so that its bar stays: the way out is always in sight.
  useEffect(() => {
    const changed = () => setFull(!!panel.current && document.fullscreenElement === panel.current);
    document.addEventListener("fullscreenchange", changed);
    return () => document.removeEventListener("fullscreenchange", changed);
  }, []);
  const leaveFull = () => { if (document.fullscreenElement) void document.exitFullscreen().catch(() => {}); };
  useEffect(() => { if (full && controlling) stage.current?.focus({ preventScroll: true }); }, [full, controlling]);
  // What is left when it is over is on the page, not in the picture.
  useEffect(() => { if (full && state.phase === "ended") leaveFull(); }, [full, state.phase]);

  // The keys the browser keeps for itself, only while the person types on that computer.
  // `typing` ends when the screen loses the keyboard, also to another window.
  useEffect(() => {
    if (!full || !typing) return;
    let here = true;
    void lockKeyboard().then((got) => { if (here) setLocked(got); });
    return () => { here = false; unlockKeyboard(); setLocked(false); };
  }, [full, typing]);

  // When the person takes the keyboard back from the remote screen, it lands on Disconnect. Not
  // when the session broke off: the next key of a running text would press the button.
  const wasTyping = useRef(false);
  useEffect(() => {
    if (wasTyping.current && !typing && controlling && document.activeElement === document.body) stop.current?.focus();
    wasTyping.current = typing;
  }, [typing]);

  // A firewall in front of the server refused it: api.ts says so, and the server is not away.
  const refusal: [string, string] | undefined = state.refusal === "BAD_RESPONSE" && state.message.includes("refused this") ? ["The connection was refused", state.message]
    : state.refusal ? refusals[state.refusal] : undefined;
  const ending = refusal ?? endings[state.reason]
    ?? ["The session ended", state.refusal && state.message ? `The server said: ${state.message}` : state.message || "It ended before the screen could be shown."];
  // Where the switch for that is depends on the version of the app there.
  const where = state.refusal === "UNATTENDED_OFF" ? allowAccess(device) : !refusal && state.reason === "approval_timeout" ? whyAsked(device, user) : "";
  const waiting: Record<string, [string, string]> = {
    preparing: ["Getting this browser ready", "It proves to your server which browser this is."],
    waiting: state.unattended
      ? ["Connecting", "Nobody at that computer is asked."]
      : ["Waiting for someone at that computer", `The person there sees your name and that you are asking to ${mayControl ? "use" : "watch"} it.`],
    connecting: ["Connecting", "That computer's identity is being checked before anything is shown."],
    connected: ["Waiting for the first picture", ""],
    reconnecting: ["Reconnecting", "The picture will come back when the connection does."],
  };

  const note = state.again ? ["Connecting again", "The connection was interrupted."] : waiting[state.phase];
  const broken = live && (state.phase === "reconnecting" || state.server === "away");
  const stopWord = live ? "Disconnect" : state.again ? "Stop" : "Cancel";

  const fetchText = async () => {
    const answer = await connection.current?.session?.fetchClipboard();
    if (answer && "text" in answer) setRemoteText(answer.text);
    else toast(clipboardErrors[answer?.error ?? ""] ?? "That computer's clipboard could not be read.");
  };
  const sendText = async (text: string) => {
    const answer = await connection.current?.session?.sendClipboard(text);
    toast(answer === "ok" ? "The text is on that computer's clipboard. Paste it there." : clipboardErrors[answer ?? ""] ?? "The text could not be sent.");
  };
  // Where dropped files go: the folder that is open, else the Desktop.
  const deliver = async (dropped: Dropped) => {
    const files = connection.current?.session?.files;
    if (!files || (!dropped.files.length && !dropped.folders.length)) return;
    if (!state.browse) {
      if (dropped.folders.length) toast("Only files can be sent to that computer, not folders.");
      files.sendAll(dropped.files);
      return;
    }
    const start = await files.list("");
    if ("error" in start) return toast(why(start.error));
    const desktop = start.places.find((p) => p.name === "Desktop") ?? start.places[0];
    const to = openFolder.current ?? desktop?.path ?? start.path;
    files.sendAll(dropped.files, to);
    if (dropped.folders.length && !start.makes) return toast(`Update Remvanta on ${name} to send whole folders.`);
    for (const folder of dropped.folders) files.sendFolder(folder, to);
  };
  // Never left to the browser: it would open the file in this window, and the session would be over.
  const dragged = (e: DragEvent) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    const takes = live && state.files;
    e.dataTransfer.dropEffect = takes ? "copy" : "none";
    setOver(takes);
  };
  const dropped = (e: DragEvent) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    setOver(false);
    if (!live || !state.files) return;
    void readDropped(e.dataTransfer).then((what) => (what ? deliver(what) : toast(TOO_MANY)), () => toast("It could not be read here."));
  };
  const sub = !mayControl
    ? (user.role === "viewer" ? "View only. Your role lets you watch." : "View only. Update Remvanta on that computer to control it from a browser.")
    : device.unattended_allowed && device.unattended_enabled ? "From this browser. Nobody at that computer is asked." : "From this browser. Someone at that computer is asked first.";

  const session = connection.current?.session;
  const verified = state.trust === "verified";
  return (
    <section ref={panel} className={`screen-panel${broken ? " broken" : ""}`} aria-label="The computer's screen"
      onDragOver={dragged} onDrop={dropped} onDragLeave={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOver(false); }}>
      <header className="session-bar">
        <h1>{name}</h1>
        <div className="grow row-wrap session-says" role="status">
          {/* First, and in full screen instead of the trust: the bar cuts off what has no room. */}
          {state.phase === "reconnecting" && <Badge tone="warning" icon="refresh">Reconnecting</Badge>}
          {live && state.server === "away" && <Badge tone="warning" icon="refresh">Server away, reconnecting</Badge>}
          {!(full && broken) && state.trust !== "" && (
            <button type="button" className="badge-button" title="Is this the right computer?" onClick={() => setChecking(true)}>
              {verified ? <Badge tone="success" icon="check">Encrypted · Verified device</Badge> : <Badge tone="warning" icon="alert">Encrypted · Not yet verified</Badge>}
            </button>
          )}
          {state.trust === "" && state.phase !== "ended" && <Badge tone="neutral" icon="clock">Not connected yet</Badge>}
          {state.phase === "ended" && <Badge tone="neutral" icon="stop">Not connected</Badge>}
          {live && !full && !state.control && <Badge tone="neutral" icon="info">View only</Badge>}
          {live && !full && state.route && <RouteBadge route={state.route} />}
          {full && locked && <span className="small muted">Hold Escape to leave full screen.</span>}
          {live && (hushed || state.hushed) && <Badge tone="info" icon="info">Click anywhere to hear it</Badge>}
          {live && typing && <Badge tone="info" icon="info">Your keyboard is on that computer</Badge>}
          {live && typing && !full && <span className="small muted">Ctrl+Alt+Shift gives it back.</span>}
        </div>
        {live && state.displays.length > 1 && (
          <select className="select auto" aria-label="Screen" value={state.currentDisplay} onChange={(e) => { sendMove.current(); session?.selectDisplay(e.target.value); }}>
            {state.displays.map((d, i) => <option key={d.id} value={d.id}>{displayLabel(d, i + 1)}</option>)}
          </select>
        )}
        {live && !full && state.files && <Button compact icon="folder" aria-pressed={showFiles} onClick={() => setShowFiles(!showFiles)}>{state.browse ? "Get files" : "Send files"}</Button>}
        {live && !full && state.clipboard && (
          <select className="select auto" aria-label="Clipboard" value="" onChange={(e) => { if (e.target.value === "send") setPasting(true); else void fetchText(); }}>
            <option value="">Clipboard</option><option value="send">Send text to it</option><option value="get">Get its text</option>
          </select>
        )}
        {controlling && (
          <select className="select auto" aria-label="Send keys" value="" onChange={(e) => {
            const keys = sendKeys.find(([label]) => label === e.target.value)?.[1];
            sendMove.current();
            for (const message of keys ? chord(keys) : []) session?.input(message);
          }}>
            <option value="">Keys</option>
            {sendKeys.map(([label]) => <option key={label} value={label}>{label}</option>)}
          </select>
        )}
        {live && !full && device.capabilities.includes("audio") && <Button compact icon={soundOn ? "volume" : "volume-off"} aria-pressed={soundOn} title={soundOn ? "Turn its sound off" : "Hear what it plays"} onClick={switchSound}>Sound</Button>}
        {live && !full && <Button compact icon="fullscreen" onClick={() => void panel.current?.requestFullscreen?.().catch(() => {})}>Full screen</Button>}
        {state.phase === "ended"
          ? <Button compact variant="primary" icon="refresh" onClick={() => setAttempt(attempt + 1)}>Connect again</Button>
          : <button ref={stop} type="button" className="button secondary compact session-stop" onClick={() => connection.current?.end()}>{stopWord}</button>}
        {full && <Button compact icon="exit-fullscreen" onClick={leaveFull}>Leave full screen</Button>}
      </header>
      {!mayControl && <p className="session-line small">{sub}</p>}
      {live && state.noTunnel && <p className="session-line small">{noTunnel[state.noTunnel]}</p>}
      {live && sound && state.soundless && <p className="session-line small">This browser cannot play the sound that comes through the server. A direct connection has it.</p>}
      {remoteText && live && (
        <div className="session-line"><span className="grow">The text from that computer's clipboard is ready.</span><CopyButton value={remoteText} label="Copy that text here" />
          <button type="button" className="link" onClick={() => setRemoteText("")}>Close</button></div>
      )}
      <div className="session-body">
        {/* It can always hold the focus, so that a session that breaks off does not lose it. Keys do nothing there then. */}
        <div ref={stage} className={`stage screen${controlling ? " control" : ""}`}
          tabIndex={controlling ? 0 : -1}
          {...(controlling ? { role: "application", "aria-label": `Screen of ${name}. Keys typed here go to that computer. Press Control, Alt and Shift together to get your keyboard back.` } : {})}>
          {/* The video runs under the canvas already, so that there is a picture when the path changes. */}
          <video ref={video} className={live && state.stream ? "" : "hidden"} autoPlay playsInline muted aria-label={`Screen of ${name}`} aria-hidden={shown === "canvas"} />
          <canvas ref={canvas} className={shown === "canvas" ? "" : "hidden"} {...(shown === "canvas" ? { role: "img", "aria-label": `Screen of ${name}` } : {})} />
          {state.phase === "ended" ? (
            <div className="stage-note" role="status">
              <h2>{ending[0]}</h2>
              <p>{ending[1]}{where && ` ${where}`}</p>
              {state.refusal === "MFA_REQUIRED"
                ? <Link to="/account" className="button secondary">Open your Account page</Link>
                : inOwnWindow() ? <Button onClick={() => window.close()}>Close this window</Button> : <Button onClick={() => navigate(`/devices/${id}`)}>Back to the device</Button>}
            </div>
          ) : shown === "" && (
            <div className="stage-note" role="status" aria-busy="true">
              <span className="stage-spinner" aria-hidden="true" />
              <h2>{note?.[0]}</h2>
              {note?.[1] && <p>{note[1]}</p>}
              {mayControl && !state.again && state.phase !== "connected" && <p className="small">{sub}</p>}
            </div>
          )}
          {marks && <div className="mirror-marks" aria-hidden="true">{marks.map((w, i) => <i key={i} style={{ width: `${w * 5}px` }} />)}</div>}
          {over && <div className="drop-here" aria-hidden="true"><strong>Drop to send to {name}</strong><span>{!state.browse ? "Into its folder for received files" : openFolder.current ? "Into the folder that is open" : "Onto its Desktop"}</span></div>}
        </div>
        {/* Not in the stage: what is typed there goes to the computer. */}
        {live && !full && !showFiles && state.transfers.length > 0 && session?.files && <div className="transfers-card"><Transfers files={session.files} transfers={state.transfers} /></div>}
        {live && !full && state.files && showFiles && session?.files && (
          <FilesPanel key={state.id} files={session.files} transfers={state.transfers} browse={state.browse} onClose={() => setShowFiles(false)} onFolder={(path) => { openFolder.current = path; }} />
        )}
      </div>

      {itself && live && (
        <Dialog title="This is the computer you are using now" onClose={() => setItself(false)}
          footer={<><Button onClick={() => setItself(false)}>Go on anyway</Button><Button variant="primary" onClick={() => { setItself(false); connection.current?.end(); }}>Disconnect</Button></>}>
          <p>Its screen shows this window, and in it the same screen again, without end. To use {name} from far, open this page on another computer.</p>
        </Dialog>
      )}
      {checking && state.trust !== "" && (
        <Dialog title="Is this the right computer?" onClose={() => setChecking(false)}
          footer={verified ? <Button variant="primary" onClick={() => setChecking(false)}>Close</Button>
            : <><Button onClick={() => setChecking(false)}>Not now</Button><Button variant="primary" onClick={() => { setChecking(false); void session?.markVerified(); }}>The codes match</Button></>}>
          <div className="row-wrap"><span className="mono verify-code">{state.code}</span><CopyButton value={state.code} label="Copy verification code" /></div>
          {verified ? (
            <p className="muted">You compared this code on this browser before. It would be refused if that computer's key had changed since.</p>
          ) : (
            <p className="muted">
              The connection is encrypted and this browser will refuse a different key from now on. To be sure it is the right computer,
              compare this code once with the verification code in the Settings of Remvanta on that computer.
            </p>
          )}
          {state.keyProtection === "software" && <p className="muted small">That computer keeps its key in software, not in secure hardware.</p>}
        </Dialog>
      )}
      {pasting && <SendText onClose={() => setPasting(false)} onSend={(text) => void sendText(text)} />}
    </section>
  );
}
