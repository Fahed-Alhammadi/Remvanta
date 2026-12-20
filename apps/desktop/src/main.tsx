import "@fontsource-variable/inter";
import "./app.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { connect, devOption, send, useCore, watchWindow } from "./bridge";
import { Devices } from "./pages/devices";
import { First } from "./pages/first";
import { Settings } from "./pages/settings";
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
    if (empty) void devOption("AUTOJOIN").then((line) => { if (line) void send({ cmd: "join", line, name: "", unattended: true }); });
  }, [empty]);
  // Test hook: the switch for connecting when nobody is here, set once without its confirmation.
  const enrolled = core.state?.enrolled === true;
  useEffect(() => {
    if (enrolled) void devOption("UNATTENDED").then((value) => { if (value === "0" || value === "1") void send({ cmd: "set_unattended", enabled: value === "1" }); });
  }, [enrolled]);
  if (!core.loaded || !core.state) return <p className="muted">Starting</p>;
  if (!core.state.server) return <First />;
  if (!core.state.enrolled) return <ThisComputer />;
  return <Frame />;
}

/** The main window once this computer is added: the other computers, and this one. */
function Frame() {
  const core = useCore();
  const [page, setPage] = useState<"devices" | "this" | "settings">("devices");
  // A version that waits for a restart is worth a dot on Settings.
  const waiting = core.update?.state === "ready" || core.update?.state === "manual";
  return (
    <div className="frame">
      <nav className="frame-nav" aria-label="Pages">
        <button className="nav-item" aria-current={page === "devices" ? "page" : undefined} onClick={() => setPage("devices")}>Computers</button>
        <button className="nav-item" aria-current={page === "this" ? "page" : undefined} onClick={() => setPage("this")}>This computer</button>
        <button className="nav-item" aria-current={page === "settings" ? "page" : undefined} onClick={() => setPage("settings")}>
          Settings{waiting && <span className="nav-dot" role="img" aria-label="A new version is waiting" />}
        </button>
      </nav>
      <div className="frame-page">{page === "devices" ? <Devices /> : page === "this" ? <ThisComputer /> : <Settings />}</div>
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
