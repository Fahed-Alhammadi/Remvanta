import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/inter";
import "./app.css";
import { connect, devOption, send, useCore, windowDump } from "./bridge";
import { First } from "./pages/first";

function App() {
  const core = useCore();
  // Test hook: hand the page's text to the app a moment after each change.
  useEffect(() => {
    let timer = 0;
    void devOption("WINDOW_DUMP").then((file) => { if (file) timer = window.setTimeout(() => void windowDump(document.body.innerText), 300); });
    return () => window.clearTimeout(timer);
  }, [core]);
  // Test hook: the line from the console, as typing it on the first page and pressing Continue does.
  const empty = core.loaded && core.state?.server === "";
  useEffect(() => {
    if (empty) void devOption("AUTOJOIN").then((line) => { if (line) void send({ cmd: "join", line, name: "", unattended: true }); });
  }, [empty]);
  if (!core.loaded || !core.state) return <p className="muted">Starting</p>;
  if (!core.state.server) return <First />;
  return (
    <main>
      <h1>{core.state.server ? core.state.device_name || "This computer" : "Add this computer"}</h1>
      <p>{core.state.server ? `Server: ${core.state.server}` : "No server yet."}</p>
      <p>{core.state.enrolled ? "This computer is added." : "This computer is not added."}</p>
    </main>
  );
}

void connect().then(() => createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>));
