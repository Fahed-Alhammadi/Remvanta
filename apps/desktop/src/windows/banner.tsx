import { send, useCore } from "../bridge";
import { bannerText, hostSessions } from "./host-logic";

/** Stays on screen for as long as someone is connected to this computer. */
export function Banner() {
  const sessions = hostSessions(useCore().sessions);
  const stop = () => { for (const session of sessions) void send({ cmd: "end", session_id: session.session_id }); };
  return (
    <main className="sharing" role="status">
      <span className="sharing-dot" aria-hidden="true" />
      <strong className="sharing-text">{bannerText(sessions) || "Nobody is connected"}</strong>
      <button className="button danger compact" onClick={stop} aria-label="Stop sharing this computer">Stop</button>
    </main>
  );
}
