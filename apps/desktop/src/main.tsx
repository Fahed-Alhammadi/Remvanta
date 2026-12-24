import "@fontsource-variable/inter";
import "./app.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { connect, devOption, send, serviceStatus, useCore, watchWindow } from "./bridge";
import { pagesFor, usedDirectly } from "./frame-logic";
import type { PageName } from "./frame-logic";
import { Devices } from "./pages/devices";
import { First } from "./pages/first";
import { Settings } from "./pages/settings";
import { updateView } from "./pages/settings-logic";
import { ThisComputer } from "./pages/thiscomputer";
import { Allow } from "./windows/allow";
import { Banner } from "./windows/banner";
import { SessionWindow } from "./windows/session";

// Every window loads this page. Which part it shows follows from the window's label,
// which the app's Rust side chose (src-tauri/src/windows.rs).
const label = getCurrentWindow().label;

function Main() {
  const core = useCore();
  // Test hook: the line from the console, as typing it on the first page and pressing Continue does.
  const empty = core.loaded && core.state?.server === "";
  useEffect(() => {
    // The value is the line, then optionally a space and the name this computer gets.
    if (empty) void devOption("AUTOJOIN").then((value) => {
      const [line = "", ...name] = value.split(" ");
      if (line) void send({ cmd: "join", line, name: name.join(" "), unattended: true });
    });
  }, [empty]);
  // Test hook: commands for the core (a JSON list), given once when the app has started.
  const loaded = core.loaded;
  useEffect(() => {
    if (loaded) void devOption("COMMANDS").then((text) => { if (text) for (const command of JSON.parse(text) as { cmd: string }[]) void send(command); });
  }, [loaded]);
  // Test hook: connect to this computer (its id) as soon as the person is signed in and this
  // computer is connected to the server, to look only.
  const signedIn = core.state?.signed_in === true && core.state.online;
  useEffect(() => {
    if (signedIn) void devOption("AUTOCONNECT").then((id) => { if (id) void send({ cmd: "connect", device_id: id, capabilities: ["view"] }); });
  }, [signedIn]);
  // Test hook: the switch for connecting when nobody is here, set once without its confirmation.
  const enrolled = core.state?.enrolled === true;
  useEffect(() => {
    if (enrolled) void devOption("UNATTENDED").then((value) => { if (value === "0" || value === "1") void send({ cmd: "set_unattended", enabled: value === "1" }); });
  }, [enrolled]);
  if (!core.loaded || !core.state) return <p className="muted">Starting</p>;
  return <Frame enrolled={enrolled} server={core.state.server} />;
}

const TITLES: Record<PageName, string> = { devices: "Computers", this: "This computer", settings: "Settings" };

/** The main window: the other computers once this one is added, this computer, and Settings. */
function Frame({ enrolled, server }: { enrolled: boolean; server: string }) {
  const core = useCore();
  // Without a server: chosen on the first page, or used that way before. "server" is someone
  // who used it that way and now wants to add this computer to one.
  // The service on this PC may be what is reached directly: then too nobody is asked for a server.
  const [serviceDirectly, setServiceDirectly] = useState(false);
  useEffect(() => { void serviceStatus().then((status) => setServiceDirectly(!!status?.direct?.enabled)).catch(() => undefined); }, [core.direct]);
  const [way, setWay] = useState<"" | "without" | "server">("");
  // Once it is used that way the page does not change under the person, also when the switch
  // goes off or moves to the service.
  const directly = usedDirectly(core.direct) || serviceDirectly;
  useEffect(() => { if (directly) setWay((now) => now || "without"); }, [directly]);
  const without = way === "without" || (way === "" && directly);
  const pages = pagesFor(enrolled, without);
  const [chosen, setPage] = useState<PageName>(pages[0]!);
  // Once this computer is added the other computers are what the person came for.
  useEffect(() => { setPage(pagesFor(enrolled, without)[0]!); if (enrolled) setWay(""); }, [enrolled]);
  const page = pages.includes(chosen) ? chosen : pages[0]!;
  // A version that waits for a restart is worth a dot on Settings.
  const waiting = core.update?.state === "ready" || core.update?.state === "manual";
  return (
    <div className="frame">
      <nav className="frame-nav" aria-label="Pages">
        {pages.map((name) => (
          <button key={name} className="nav-item" aria-current={page === name ? "page" : undefined} onClick={() => setPage(name)}>
            {TITLES[name]}{name === "settings" && waiting && <span className="nav-dot" role="img" aria-label="A new version is waiting" />}
          </button>
        ))}
      </nav>
      <div className="frame-page">{core.update?.state === "trying" ? <p className="panel panel-body" role="status">{updateView(core.update).text}</p> : page === "devices" ? <Devices /> : page === "settings" ? <Settings /> : server || without ? <ThisComputer onAddServer={() => setWay("server")} /> : <First onWithout={() => setWay("without")} />}</div>
    </div>
  );
}

function Window() {
  // Test hook: the main window says what it shows.
  useEffect(() => (label === "main" ? watchWindow() : undefined), []);
  if (label === "banner") return <Banner />;
  if (label.startsWith("session-")) return <SessionWindow sessionId={label.slice("session-".length)} />;
  if (label.startsWith("allow-")) return <Allow sessionId={label.slice("allow-".length)} />;
  return <Main />;
}

void connect().then(() => createRoot(document.getElementById("root")!).render(<StrictMode><Window /></StrictMode>));
