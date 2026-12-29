import { useEffect, useRef, useState } from "react";
import { Icon } from "../../../console/src/icons";
import { send, useCore } from "../bridge";
import { extras, from, granted, secondsLeft } from "./host-logic";

/** The question a person at this computer answers before anyone sees its screen. */
export function Allow({ sessionId }: { sessionId: string }) {
  const request = useCore().requests.find((r) => r.session_id === sessionId);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  const [now, setNow] = useState(Date.now());
  const initial = useRef<number>(0);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 500);
    return () => window.clearInterval(timer);
  }, []);
  if (!request) return <main className="allow"><p className="muted">This request has ended.</p></main>;
  const left = secondsLeft(request.expires_at, now);
  if (initial.current === 0 && left > 0) initial.current = left;
  const pct = initial.current > 0 ? Math.max(0, Math.min(100, (left / initial.current) * 100)) : 0;
  const decide = (approve: boolean) => void send({ cmd: "decide", session_id: sessionId, approve, capabilities: approve ? granted(request, ticked) : [] });
  const tick = (capability: string, on: boolean) => {
    const next = new Set(ticked);
    if (on) next.add(capability); else next.delete(capability);
    setTicked(next);
  };
  const extraItems = extras(request);
  return (
    <main className="allow">
      <div className="allow-body">
        <div className="allow-header">
          <span className="allow-badge"><Icon name="monitor" size={20} /></span>
          <div className="grow">
            <h1>{request.user_name || "Someone"} wants to see this computer</h1>
            <p className="muted small">{from(request)}</p>
          </div>
        </div>
        <p>They will see everything on this computer's screen.</p>
        {extraItems.length > 0 && (
          <div className="allow-extras">
            {extraItems.map((extra) => (
              <label className="check" key={extra.capability}>
                <input type="checkbox" checked={ticked.has(extra.capability)} onChange={(e) => tick(extra.capability, e.target.checked)} />
                <span>{extra.label}</span>
              </label>
            ))}
          </div>
        )}
        <p className="muted small">A banner stays on screen while they are connected, and you can stop at any time.</p>
      </div>
      <div className="stack-sm">
        <div className="allow-progress" aria-hidden="true">
          <div className="allow-progress-bar" style={{ width: `${pct}%` }} />
        </div>
        <div className="row allow-foot">
          <span className="muted small num" aria-live="off">{left > 0 ? `This request ends in ${left} s` : "This request has ended"}</span>
          <span className="row end">
            {/* Decline has the keyboard first: Enter by accident must not let anyone in. */}
            <button className="button secondary" autoFocus onClick={() => decide(false)}>Decline</button>
            <button className="button primary" disabled={left === 0} onClick={() => decide(true)}>Allow</button>
          </span>
        </div>
      </div>
    </main>
  );
}
