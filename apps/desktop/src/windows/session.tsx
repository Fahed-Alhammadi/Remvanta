import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef, useState } from "react";
import { chord, keyMessage, keysToSend, pictureBox, pointerMessage, RELEASE, wheelMessage } from "../../../console/src/viewer/input";
import { input, pickFile, send, useCore, watchWindow } from "../bridge";
import { Painter } from "../screen/draw";
import { clipboardNote, fileNote, screenName, stateText, peerSystem } from "./session-logic";

/** The other computer's screen, with the mouse and keyboard when the session allows them. */
export function SessionWindow({ sessionId }: { sessionId: string }) {
  const core = useCore();
  const session = core.sessions[sessionId];
  const stage = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [drawn, setDrawn] = useState(false);
  const [broken, setBroken] = useState(false);
  const [muted, setMuted] = useState(false);
  const [full, setFull] = useState(false);
  const [keys, setKeys] = useState(false);

  const state = session?.state ?? "";
  const live = state === "connected" || state === "reconnecting";
  const can = (capability: string) => live && session!.capabilities.includes(capability);
  const control = state === "connected" && session!.capabilities.includes("control");

  // The pictures. The app's Rust side sends the next one only after this one is drawn.
  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const painter = new Painter(element);
    if (!painter.works) { setBroken(true); return; }
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = (picture) => {
      if (painter.paint(new Uint8Array(picture))) setDrawn(true);
      void invoke("frames_drawn", { sessionId });
    };
    void invoke("frames_open", { sessionId, channel });
    return () => { void invoke("frames_close", { sessionId }); };
  }, [sessionId]);

  // The other computer's system decides which keys the menu offers.
  const direct = session?.via === "direct";
  useEffect(() => { if (!direct) void send({ cmd: "devices" }); }, [direct]);
  const { platform, os_version } = peerSystem(session, core.devices, core.direct?.saved ?? []);

  // The mouse and the keyboard, while this session may control.
  useEffect(() => {
    const box = stage.current;
    const picture = canvas.current;
    if (!control || !box || !picture) return;
    const where = () => pictureBox(picture.getBoundingClientRect(), picture.width, picture.height);
    // One move for each picture the window draws is as much as anyone can see.
    let move: PointerEvent | undefined;
    let frame = 0;
    const pointer = (e: PointerEvent) => {
      if (e.type === "pointermove") {
        move = e;
        frame ||= requestAnimationFrame(() => { frame = 0; if (move) input(sessionId, pointerMessage(move, where())); });
        return;
      }
      if (e.type === "pointerdown") { box.focus({ preventScroll: true }); picture.setPointerCapture?.(e.pointerId); }
      input(sessionId, pointerMessage(e, where()));
      e.preventDefault();
    };
    const wheel = (e: WheelEvent) => { input(sessionId, wheelMessage(e)); e.preventDefault(); };
    const menu = (e: Event) => e.preventDefault();
    const key = (e: KeyboardEvent) => { input(sessionId, keyMessage(e.code, e.type === "keydown")); e.preventDefault(); };
    // Nothing stays held down on the other computer when this window loses the keyboard.
    const release = () => input(sessionId, RELEASE);
    for (const type of ["pointermove", "pointerdown", "pointerup"] as const) picture.addEventListener(type, pointer);
    picture.addEventListener("pointercancel", release);
    picture.addEventListener("wheel", wheel, { passive: false });
    picture.addEventListener("contextmenu", menu);
    box.addEventListener("keydown", key);
    box.addEventListener("keyup", key);
    box.addEventListener("blur", release);
    window.addEventListener("blur", release);
    box.focus({ preventScroll: true });
    return () => {
      for (const type of ["pointermove", "pointerdown", "pointerup"] as const) picture.removeEventListener(type, pointer);
      picture.removeEventListener("pointercancel", release);
      picture.removeEventListener("wheel", wheel);
      picture.removeEventListener("contextmenu", menu);
      box.removeEventListener("keydown", key);
      box.removeEventListener("keyup", key);
      box.removeEventListener("blur", release);
      window.removeEventListener("blur", release);
      cancelAnimationFrame(frame);
      release();
    };
  }, [control, sessionId]);

  const screens = core.screens[sessionId];
  const files = core.files[sessionId] ?? [];
  const lastFile = files[files.length - 1];
  const clip = core.clipboard[sessionId];
  const error = core.error?.session_id === sessionId ? core.error : null;
  const note = lastFile ? fileNote(lastFile) : clip ? clipboardNote(clip) : null;
  const offered = files.find((file) => file.direction === "receiving" && file.state === "offered");
  const words = session ? stateText(session) : "Starting";

  // Test hook: this window says what it shows, and where its picture is.
  useEffect(() => watchWindow("session", () => {
    const element = canvas.current;
    if (!element || element.classList.contains("hidden")) return "picture none";
    const box = pictureBox(element.getBoundingClientRect(), element.width, element.height);
    return `picture ${[box.left, box.top, box.width, box.height].map(Math.round).join(" ")} of ${element.width} ${element.height}`;
  }), []);
  const screenCount = screens?.displays.length ?? 0;

  const sendFile = () => void pickFile().then((path) => { if (path) void send({ cmd: "file_send", session_id: sessionId, path }); });
  const toggleFull = () => { const next = !full; setFull(next); void getCurrentWindow().setFullscreen(next); };
  const toggleSound = () => { const next = !muted; setMuted(next); void send({ cmd: "audio_mute", session_id: sessionId, muted: next }); };
  const press = (codes: string[]) => { for (const message of chord(codes)) input(sessionId, message); setKeys(false); stage.current?.focus(); };

  return (
    <main className={`session ${full ? "full" : ""}`}>
      <header className="session-bar">
        <strong className="session-name">{session?.peer_name || "Remote computer"}</strong>
        {live && <span className="muted small">{control ? "You control it" : "View only"}{session!.route === "relay" ? " · through your server's relay" : ""}</span>}
        <span className="session-tools">
          {control && (
            <span className="menu-holder">
              <button className="button secondary compact" aria-haspopup="menu" aria-expanded={keys} onClick={() => setKeys(!keys)}>Send keys</button>
              {keys && <span className="menu" role="menu">{keysToSend(platform, os_version).map(([label, codes]) => <button key={label} role="menuitem" className="menu-item" onClick={() => press(codes)}>{label}</button>)}</span>}
            </span>
          )}
          {can("clipboard") && <button className="button secondary compact" onClick={() => void send({ cmd: "clipboard_send", session_id: sessionId })}>Send clipboard</button>}
          {can("clipboard") && <button className="button secondary compact" onClick={() => void send({ cmd: "clipboard_fetch", session_id: sessionId })}>Get clipboard</button>}
          {can("files") && <button className="button secondary compact" onClick={sendFile}>Send file</button>}
          {can("audio") && <button className="button secondary compact" aria-pressed={muted} onClick={toggleSound}>{muted ? "Sound is off" : "Sound is on"}</button>}
          {live && screenCount > 1 && (
            <span className="segments" role="group" aria-label="Screen of the other computer">
              {screens!.displays.map((display, index) => (
                <button key={display.id} className="segment" aria-pressed={display.id === screens!.current} title={display.name || undefined} onClick={() => void send({ cmd: "display_select", session_id: sessionId, display_id: display.id })}>{screenName(index)}</button>
              ))}
            </span>
          )}
          <button className="button secondary compact" aria-pressed={full} onClick={toggleFull}>{full ? "Leave full screen" : "Full screen"}</button>
          {state === "ended" ? <button className="button primary compact" onClick={() => void getCurrentWindow().close()}>Close</button>
            : <button className="button danger compact" onClick={() => void send({ cmd: "end", session_id: sessionId })}>End</button>}
        </span>
      </header>
      {(note || offered || error) && (
        <p className={`session-note ${error || note?.bad ? "bad" : ""}`} role="status">
          <span>{error ? error.message : note!.text}</span>
          {offered && !error && (
            <span className="row">
              <button className="button secondary compact" onClick={() => void send({ cmd: "file_cancel", session_id: sessionId, transfer_id: offered.transfer_id })}>Decline</button>
              <button className="button primary compact" onClick={() => void send({ cmd: "file_accept", session_id: sessionId, transfer_id: offered.transfer_id })}>Save</button>
            </span>
          )}
        </p>
      )}
      <div className={`screen-stage ${control ? "control" : ""}`} ref={stage} tabIndex={0} aria-label={`Screen of ${session?.peer_name || "the other computer"}`}>
        <canvas ref={canvas} className={drawn && live ? "" : "hidden"} />
        {(!drawn || !live) && (
          <div className="stage-note">
            <h2>{broken ? "This computer cannot draw the picture" : words || "Waiting for the first picture"}</h2>
            {broken && <p>The app needs WebGL to show the other computer's screen, and this computer does not offer it.</p>}
          </div>
        )}
        {drawn && state === "reconnecting" && <p className="stage-over" role="status">{words}</p>}
      </div>
    </main>
  );
}
