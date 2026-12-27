import "@fontsource-variable/inter";
import "./app.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import { appInfo, connect, connectStanding, devOption, send, useCore, useDesk, wantedPage, watchWindow } from "./bridge";
import { pageOf } from "./desk";
import { First, Waiting } from "./pages/first";
import { MainPage } from "./pages/main";
import { Settings } from "./pages/settings";
import { updateView } from "./pages/settings-logic";
import { Allow } from "./windows/allow";
import { Banner } from "./windows/banner";
import { Panel } from "./windows/panel";

// Every window loads this page. Which part it shows follows from the window's label,
// which the app's Rust side chose (src-tauri/src/windows.rs).
const label = getCurrentWindow().label;

/** Test hooks of a development build. */
function useTestHooks() {
  const core = useCore();
  // Commands for the core (a JSON list), given once when the app has started.
  const loaded = core.loaded;
  useEffect(() => {
    if (loaded) void devOption("COMMANDS").then((text) => { if (text) for (const command of JSON.parse(text) as { cmd: string }[]) void send(command); });
  }, [loaded]);
  // The switch for access when nobody is here, set once without its confirmation.
  const enrolled = core.state?.enrolled === true;
  useEffect(() => {
    if (enrolled) void devOption("UNATTENDED").then((value) => { if (value === "0" || value === "1") void send({ cmd: "set_unattended", enabled: value === "1" }); });
  }, [enrolled]);
}

/** The main window: one page about this computer, with Settings and About behind it. */
function Main() {
  useTestHooks();
  const { update } = useCore();
  const desk = useDesk();
  const { standing } = desk;
  const shown = pageOf(desk);
  const [page, setPage] = useState<"" | "settings" | "about">("");
  const [name, setName] = useState("Remvanta");
  useEffect(() => { void appInfo().then((info) => setName(info.name)).catch(() => undefined); }, []);
  // Settings has pages of its own and may stand on one of them: asked for again, it starts from the beginning.
  const [asked, setAsked] = useState(0);
  // "Settings" in the panel or in the tray's menu, which can be what opened this window.
  useEffect(() => {
    const look = () => void wantedPage().then((wanted) => { if (wanted === "settings") { setPage("settings"); setAsked((times) => times + 1); } }).catch(() => undefined);
    look();
    const wanted = listen("page_wanted", look);
    return () => { void wanted.then((stop) => stop()); };
  }, []);
  // The keyboard and a screen reader follow to the title of a page that comes. Not where the
  // address is what a person came for: at the start and after "Add this PC again".
  const at = page || shown;
  const from = useRef<string>(at);
  useEffect(() => {
    if (from.current === at) return;
    const field = at === "first" && from.current === "main";
    from.current = at;
    window.scrollTo(0, 0);
    if (!page && !field) document.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
  }, [at, page]);

  if (update?.state === "trying") return <main className="home"><p className="panel panel-body" role="status">{updateView(update).text}</p></main>;
  if (page) return <main><Settings key={asked} about={page === "about"} onBack={() => setPage("")} /></main>;
  // A version that waits for a restart is worth a dot on Settings.
  const waiting = update?.state === "ready" || update?.state === "manual";
  return (
    <main className="home">
      {!standing ? <p className="muted" role="status">Starting</p>
        : shown === "asking" || shown === "confirm" ? <Waiting desk={desk} standing={standing} />
        : shown === "first" ? <First desk={desk} standing={standing} />
        : <MainPage desk={desk} standing={standing} />}
      <nav className="panel rows home-foot" aria-label="More">
        <button className="row-button" onClick={() => setPage("settings")}>
          <span className="row-title">Settings</span>{waiting && <span className="nav-dot" role="img" aria-label="A new version is waiting" />}<span className="row-end" aria-hidden="true">›</span>
        </button>
        <button className="row-button" onClick={() => setPage("about")}><span className="row-title">About {name}</span><span className="row-end" aria-hidden="true">›</span></button>
      </nav>
    </main>
  );
}

function Window() {
  // Test hook: the main window and the panel say what they show.
  useEffect(() => (label === "main" ? watchWindow() : label === "panel" ? watchWindow("panel") : undefined), []);
  if (label === "panel") return <Panel />;
  if (label === "banner") return <Banner />;
  if (label.startsWith("allow-")) return <Allow sessionId={label.slice("allow-".length)} />;
  return <Main />;
}

// How this computer stands may take a moment to work out: the page says "Starting" until then.
if (label === "main" || label === "panel") void connectStanding();
void connect().then(() => createRoot(document.getElementById("root")!).render(<StrictMode><Window /></StrictMode>));
