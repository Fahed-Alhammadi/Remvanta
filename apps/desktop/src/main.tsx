import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { connect, devOption, useCore, windowDump } from "./bridge";

function App() {
  const core = useCore();
  // Test hook: hand the page's text to the app a moment after each change.
  useEffect(() => {
    let timer = 0;
    void devOption("WINDOW_DUMP").then((file) => { if (file) timer = window.setTimeout(() => void windowDump(document.body.innerText), 300); });
    return () => window.clearTimeout(timer);
  }, [core]);
  if (!core.loaded || !core.state) return <p>Starting</p>;
  return (
    <main>
      <h1>{core.state.server ? core.state.device_name || "This computer" : "Add this computer"}</h1>
      <p>{core.state.server ? `Server: ${core.state.server}` : "No server yet."}</p>
      <p>{core.state.enrolled ? "This computer is added." : "This computer is not added."}</p>
    </main>
  );
}

void connect().then(() => createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>));
