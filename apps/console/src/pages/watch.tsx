import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import type { Device } from "../api";
import { useLoad } from "../hooks";
import { navigate, useTitle } from "../router";
import { useSession } from "../session";
import { Badge, Button, CopyButton, Link, PageHead, RouteBadge } from "../ui";
import { displayLabel } from "../viewer/displays";
import { Watch } from "../viewer/watch";
import type { WatchState } from "../viewer/watch";

const start: WatchState = { phase: "preparing", peerName: "", trust: "", code: "", keyProtection: "", route: "", reason: "", message: "", displays: [], currentDisplay: "" };

/** Why a session is over, in the words of the person watching. */
const endings: Record<string, [string, string]> = {
  ended_by_controller: ["You stopped watching", "The session is over. Nothing of the screen was kept."],
  ended_by_host: ["The session was ended at the device", "The person at the device stopped sharing the screen."],
  declined_by_host: ["The request was declined", "The person at the device said no."],
  approval_timeout: ["Nobody answered at the device", "The request waits for a short time and then gives up. Ask the person at the device to be there, then try again."],
  peer_unverified: ["This device could not be verified", "Its identity did not pass the checks, so nothing was shown. If the device was set up again, an owner can tell you. Otherwise treat this as a warning."],
  not_confirmed: ["This browser was not registered", "Watching from a browser needs a fresh check that it is you, once for each browser."],
  device_revoked: ["Access was removed", "This browser or the device was removed while the session was open."],
  max_duration: ["The session reached its time limit", "Your organization limits how long one session may last."],
  connection_failed: ["The connection could not be made", "The two sides could not reach each other, directly or through the relay."],
  connection_lost: ["The connection to the server was lost", "Check the network and try again."],
  capture_failed: ["The device could not capture its screen", "Its screen capture failed, so there was nothing to show. The log file on that device says more."],
  permission_missing: ["The device may not share its screen", "It needs the permission to record the screen. The person at the device can give it in the system's settings."],
  lease_expired: ["The device lost contact with the server", "It stopped sharing by itself, as it must when the server cannot be reached."],
  unattended_refused: ["The device refused the connection", "Nobody there approved it, and it does not accept that."],
  app_closed: ["The app on the device was closed", "Remvanta was closed there, which ends every session."],
  unenrolled: ["The device was removed from the server", "It no longer belongs to this server."],
  unknown: ["The session ended", "The device gave a reason this version does not know."],
};

export function WatchDevice({ id }: { id: string }) {
  const { user } = useSession();
  const device = useLoad(() => api.get<Device>(`/devices/${id}`), [id]);
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<WatchState>(start);
  const watch = useRef<Watch | undefined>(undefined);
  const video = useRef<HTMLVideoElement>(null);
  const name = state.peerName || device.data?.name || "device";
  useTitle(`Watch ${name}`);

  useEffect(() => {
    setState(start);
    const w = new Watch(user.id, id, setState);
    watch.current = w;
    void w.start();
    // Leaving the page ends the session: a screen is never left streaming to a closed page.
    const leave = () => w.end();
    window.addEventListener("pagehide", leave);
    return () => { window.removeEventListener("pagehide", leave); w.end(); };
  }, [user.id, id, attempt]);

  useEffect(() => {
    if (video.current && video.current.srcObject !== (state.stream ?? null)) video.current.srcObject = state.stream ?? null;
  }, [state.stream]);

  const live = state.phase === "connected" || state.phase === "reconnecting";
  const ending = endings[state.reason] ?? ["The session ended", state.message || "It ended before the screen could be shown."];
  const waiting: Record<string, [string, string]> = {
    preparing: ["Getting this browser ready", "It proves to your server which browser this is."],
    waiting: ["Waiting for an answer at the device", "The person there sees your name, this browser's name, and that you are asking to watch."],
    connecting: ["Connecting", "The device's identity is being checked before anything is shown."],
    connected: ["Waiting for the first picture", ""],
    reconnecting: ["Reconnecting", "The picture will come back when the connection does."],
  };

  return (
    <>
      <nav className="crumbs" aria-label="Breadcrumb">
        <Link to="/devices">Devices</Link><span aria-hidden="true">/</span><Link to={`/devices/${id}`}>{name}</Link><span aria-hidden="true">/</span><span>Watch</span>
      </nav>
      <PageHead title={`Watch ${name}`} sub="View only. This browser cannot use the keyboard, mouse, clipboard or files of the device.">
        {state.phase === "ended"
          ? <Button variant="primary" icon="refresh" onClick={() => setAttempt(attempt + 1)}>Ask again</Button>
          : <Button icon="stop" onClick={() => watch.current?.end()}>{live ? "Stop watching" : "Cancel"}</Button>}
      </PageHead>

      <section className="panel" aria-label="The device's screen">
        <div className="panel-head">
          <div className="grow row-wrap" role="status">
            {state.trust === "verified" && <Badge tone="success" icon="check">Encrypted · Verified device</Badge>}
            {state.trust === "unverified" && <Badge tone="warning" icon="alert">Encrypted · Not yet verified</Badge>}
            {state.trust === "" && state.phase !== "ended" && <Badge tone="neutral" icon="clock">Not connected yet</Badge>}
            {state.phase === "ended" && <Badge tone="neutral" icon="stop">Ended</Badge>}
            {live && state.route && <RouteBadge route={state.route} />}
            {state.phase === "reconnecting" && <Badge tone="warning" icon="refresh">Reconnecting</Badge>}
          </div>
          {live && state.displays.length > 1 && (
            <select className="select auto" aria-label="Screen" value={state.currentDisplay} onChange={(e) => watch.current?.selectDisplay(e.target.value)}>
              {state.displays.map((d, i) => <option key={d.id} value={d.id}>{displayLabel(d, i + 1)}</option>)}
            </select>
          )}
        </div>
        <div className="stage">
          <video ref={video} className={live && state.stream ? "" : "hidden"} autoPlay playsInline muted aria-label={`Screen of ${name}`} />
          {state.phase === "ended" ? (
            <div className="stage-note" role="status">
              <h2>{ending[0]}</h2>
              <p>{ending[1]}</p>
              <Button onClick={() => navigate(`/devices/${id}`)}>Back to the device</Button>
            </div>
          ) : !(live && state.stream) && (
            <div className="stage-note" role="status" aria-busy="true">
              <h2>{waiting[state.phase]![0]}</h2>
              {waiting[state.phase]![1] && <p>{waiting[state.phase]![1]}</p>}
            </div>
          )}
        </div>
      </section>

      {state.trust !== "" && state.phase !== "ended" && (
        <section className="panel" aria-labelledby="identity">
          <div className="panel-head"><h2 id="identity">Is this the right device?</h2></div>
          <div className="panel-body stack-sm">
            <div className="row-wrap"><span className="mono verify-code">{state.code}</span><CopyButton value={state.code} label="Copy verification code" /></div>
            {state.trust === "verified" ? (
              <p className="muted">You compared this code on this browser before. It would be refused if the device's key had changed since.</p>
            ) : (
              <>
                <p className="muted">
                  The connection is encrypted and this browser will refuse a different key from now on. To be sure it is the right computer
                  today, ask the person there to read the code from Remvanta on the device, by phone or in person, and compare it with this one.
                </p>
                <div><Button onClick={() => void watch.current?.markVerified()}>The codes match</Button></div>
              </>
            )}
            {state.keyProtection === "software" && <p className="muted small">The device keeps its key in software, not in secure hardware.</p>}
          </div>
        </section>
      )}
    </>
  );
}
