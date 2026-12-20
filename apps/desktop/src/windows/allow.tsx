import { useEffect, useState } from "react";
import { send, useCore } from "../bridge";
import { extras, from, granted, secondsLeft } from "./host-logic";

/** The question a person at this computer answers before anyone sees its screen. */
export function Allow({ sessionId }: { sessionId: string }) {
  const request = useCore().requests.find((r) => r.session_id === sessionId);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 500);
    return () => window.clearInterval(timer);
  }, []);
  if (!request) return <main className="allow"><p className="muted">This request has ended.</p></main>;
  const left = secondsLeft(request.expires_at, now);
  const decide = (approve: boolean) => void send({ cmd: "decide", session_id: sessionId, approve, capabilities: approve ? granted(request, ticked) : [] });
  const tick = (capability: string, on: boolean) => {
    const next = new Set(ticked);
    if (on) next.add(capability); else next.delete(capability);
    setTicked(next);
  };
  return (
    <main className="allow">
      <h1>{request.user_name || "Someone"} wants to see this computer</h1>
      <p className="muted">{from(request)}</p>
      <p>They will see everything on this computer's screen.</p>
      {extras(request).map((extra) => (
        <label className="check" key={extra.capability}>
          <input type="checkbox" checked={ticked.has(extra.capability)} onChange={(e) => tick(extra.capability, e.target.checked)} />
          <span>{extra.label}</span>
        </label>
      ))}
      <p className="muted small">A banner stays on screen while they are connected, and you can stop at any time.</p>
      <div className="row allow-foot">
        <span className="muted small" aria-live="off">{left > 0 ? `This request ends in ${left} s` : "This request has ended"}</span>
        <span className="row end">
          {/* Decline has the keyboard first: Enter by accident must not let anyone in. */}
          <button className="button secondary" autoFocus onClick={() => decide(false)}>Decline</button>
          <button className="button primary" disabled={left === 0} onClick={() => decide(true)}>Allow</button>
        </span>
      </div>
    </main>
  );
}
