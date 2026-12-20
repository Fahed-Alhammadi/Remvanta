import "@fontsource-variable/inter";
import "./app.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { connect, devOption, send, useCore, windowDump } from "./bridge";
import { First } from "./pages/first";
import { ThisComputer } from "./pages/thiscomputer";
import { Allow } from "./windows/allow";
import { Banner } from "./windows/banner";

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
  return <ThisComputer />;
}

function Window() {
  const core = useCore();
  // Test hook: hand the main page's text to the app a moment after each change.
  useEffect(() => {
    if (label !== "main") return;
    let timer = 0;
    void devOption("WINDOW_DUMP").then((file) => { if (file) timer = window.setTimeout(() => void windowDump(document.body.innerText), 300); });
    return () => window.clearTimeout(timer);
  }, [core]);
  if (label === "banner") return <Banner />;
  if (label.startsWith("allow-")) return <Allow sessionId={label.slice("allow-".length)} />;
  return <Main />;
}

void connect().then(() => createRoot(document.getElementById("root")!).render(<StrictMode><Window /></StrictMode>));
