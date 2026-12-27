import { listen } from "@tauri-apps/api/event";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Icon } from "../../../console/src/icons";
import { appInfo, change, openLink, panelDo, panelHeight, permissions, quit, seen, send, updateInstall, useCore, useDesk } from "../bridge";
import type { AppInfo, Permissions } from "../bridge";
import { busy, sentence } from "../desk";
import { quitText, updateView } from "../pages/settings-logic";
import { thisComputer } from "../ui";
import { hostSessions } from "./host-logic";
import { panelUpdate, panelView } from "./panel-logic";
import type { Do } from "./panel-logic";

const icons: Record<Do, string> = { web: "globe", access: "monitor", files: "folder", code: "shield" };

/** One more question, in the panel itself: another window would take the keyboard, and the panel would be gone. */
interface Question { title: string; text: string; action: string; danger?: boolean; run: () => void }

/** So long after it came up a click may still belong to the double click on the icon under it. */
const COVERS = 600;
/** So long an error has to stand there before it counts as read. */
const READ = 1500;

/** The panel beside the icon in the menu bar or the tray (src-tauri/src/panel.rs). */
export function Panel() {
  const { sessions, update } = useCore();
  const desk = useDesk();
  const { standing } = desk;
  const box = useRef<HTMLElement>(null);
  const shownAt = useRef(performance.now());
  const [info, setInfo] = useState<AppInfo>();
  const [held, setHeld] = useState<Permissions | null>(null);
  const [asking, setAsking] = useState<Question>();
  const [code, setCode] = useState(false);
  const words = useId();
  // Which button asked the question: the keyboard goes back to it.
  const from = useRef("");
  useEffect(() => {
    if (asking || !from.current) return;
    box.current?.querySelector<HTMLElement>(`[data-from="${from.current}"]`)?.focus({ preventScroll: true });
    from.current = "";
  }, [asking]);

  // Each time it comes up it starts from the beginning, with what is true now.
  useEffect(() => {
    const look = () => {
      void appInfo().then(setInfo).catch(() => undefined);
      void permissions().then(setHeld).catch(() => undefined);
    };
    look();
    const shown = listen("panel_shown", () => { shownAt.current = performance.now(); setAsking(undefined); setCode(false); look(); });
    return () => { void shown.then((stop) => stop()); };
  }, []);

  useEffect(() => {
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") panelDo("hide"); };
    // The mouse only: a key is never the second half of a double click.
    const click = (e: MouseEvent) => {
      if (e.detail === 0 || performance.now() - shownAt.current > COVERS) return;
      e.preventDefault();
      e.stopPropagation();
      panelDo("second");
    };
    window.addEventListener("keydown", key);
    window.addEventListener("click", click, true);
    return () => { window.removeEventListener("keydown", key); window.removeEventListener("click", click, true); };
  }, []);

  // The window is as high as what is in it. A hidden page loads no typeface by itself, and another one has other heights.
  const said = useRef("");
  const [ready, setReady] = useState(false);
  useEffect(() => {
    let here = true;
    void Promise.allSettled(["400", "600"].map((weight) => document.fonts.load(`${weight} 14px "Inter Variable"`))).then(() => { if (here) setReady(true); });
    return () => { here = false; };
  }, []);
  // After every change, not by an observer: that one sleeps while the page is hidden, and the panel would come up with an old height.
  const say = () => {
    const height = Math.ceil(box.current?.getBoundingClientRect().height ?? 0);
    // The ratio changes with the screen, and on Windows with the text size alone.
    const now = `${height} ${window.devicePixelRatio}`;
    if (!ready || !height || now === said.current) return;
    said.current = now;
    panelHeight(height);
  };
  useLayoutEffect(say);
  useEffect(() => {
    if (!ready) return;
    window.addEventListener("resize", say);
    const shown = listen("panel_shown", say);
    return () => { window.removeEventListener("resize", say); void shown.then((stop) => stop()); };
  }, [ready]);

  const name = info?.name ?? "Remvanta";
  const view = panelView(standing, held, sessions, thisComputer);
  const fresh = panelUpdate(update);
  const waits = busy(desk);
  const own = hostSessions(sessions);

  // What went wrong was read once it stood here for a while, and leaves with the panel. A no that comes while the panel is
  // away, or behind a question, waits.
  const trying = update?.state === "trying";
  const failed = !trying && !asking && !waits ? desk.failed : null;
  useEffect(() => {
    if (!failed) return;
    const since = performance.now();
    const away = () => { if (performance.now() - Math.max(since, shownAt.current) > READ) seen(); };
    window.addEventListener("blur", away);
    return () => window.removeEventListener("blur", away);
  }, [failed]);

  const press = (what: Do) => {
    if (what === "web") return panelDo("web");
    if (what === "code") return setCode(!code);
    if (!standing || waits) return;
    const on = !standing[what];
    if (what === "access" && on && !standing.by_service) {
      from.current = what;
      return setAsking({ title: "Allow access?", text: `People your server allows can then see and use ${thisComputer} without anyone here saying yes.`, action: "Allow access", run: () => change("access", true) });
    }
    change(what, on);
  };
  const leave = () => { from.current = "quit"; setAsking({ title: `Quit ${name}?`, text: quitText(name, thisComputer, standing, info?.can_start_with_computer === true && info.start_with_computer), action: "Quit", danger: true, run: quit }); };

  return (
    <main className="tray-panel" ref={box} aria-label={name}>
      <header className="tray-top">
        <img src="/icon.png" alt="" width="28" height="28" /><h1>{name}</h1>
        {!trying && <button className="button tertiary icon-only" aria-label="Settings" title="Settings" onClick={() => panelDo("settings")}><Icon name="gear" /></button>}
      </header>
      {trying ? <p className="tray-card" role="status">{updateView(update).text}</p> : asking ? (
        <section className="tray-ask" role="alertdialog" aria-label={asking.title} aria-describedby={words}>
          <h2>{asking.title}</h2><p id={words} className="muted">{asking.text}</p>
          <div className="row end">
            <button className="button secondary" autoFocus onClick={() => setAsking(undefined)}>Cancel</button>
            <button className={`button ${asking.danger ? "danger" : "primary"}`} onClick={() => { setAsking(undefined); asking.run(); }}>{asking.action}</button>
          </div>
        </section>
      ) : (
        <>
          <div className={`tray-card standing ${view.tone}`} role="status"><strong>{view.title}</strong>{view.lead && <span className="muted">{view.lead}</span>}</div>
          {view.asking && <p className="asking-code mono" aria-label={`Code ${view.asking}`}>{view.asking}</p>}
          {view.people.length > 0 && (
            <div className="tray-people">
              <span className="grow break">{view.people.join(", ")}{view.how && <small className="muted">{view.how}</small>}</span>
              {view.stop && <button className="button danger compact" onClick={() => { for (const s of own) void send({ cmd: "end", session_id: s.session_id }); }}>Stop</button>}
            </div>
          )}
          {view.buttons.length > 0 && (
            <div className="tray-do">
              {view.buttons.map((b) => (
                <button key={b.what} data-from={b.what} aria-pressed={b.what === "code" ? code : b.on} aria-disabled={(waits && b.on !== undefined) || undefined} onClick={() => press(b.what)}><Icon name={icons[b.what]} />{b.label}</button>
              ))}
            </div>
          )}
          {code && standing && <p className="tray-code"><code>{standing.verification_code}</code><small className="muted">The web page shows the same code for {thisComputer}.</small></p>}
          {waits && <p className="muted small" role="status">{sentence(desk)}</p>}
          {failed && <p className="banner danger" role="alert">{failed.text}</p>}
          {fresh && (
            <div className="tray-update"><span className="grow">{fresh.text}</span>
              <button className="link" onClick={() => { if (fresh.what === "settings") return panelDo("settings"); panelDo("hide"); if (fresh.what === "install") updateInstall(); else openLink("releases"); }}>{fresh.button}</button></div>
          )}
          <footer className="tray-end">
            <button className="button primary" onClick={() => panelDo("open")}>Open {name}</button>
            <button className="button secondary" data-from="quit" onClick={leave}>Quit {name}</button>
          </footer>
        </>
      )}
    </main>
  );
}
