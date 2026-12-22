import { useEffect } from "react";
import { send, useCore } from "../bridge";
import type { Device } from "../core";
import { ByAddress } from "./direct";
import { asked, connectCommand, EXTRAS, others, reachable, statusText } from "./devices-logic";

const EVERYTHING: ReadonlySet<string> = new Set(EXTRAS.map((extra) => extra.capability));
const SYSTEMS: Record<string, string> = { windows: "Windows", macos: "Mac", linux: "Linux" };

function Row({ device }: { device: Device }) {
  const on = reachable(device);
  return (
    <li className="device">
      <span className="device-main">
        <strong>{device.name}</strong>
        <span className="muted small">{[SYSTEMS[device.platform], on ? asked(device) : ""].filter(Boolean).join(" · ")}</span>
      </span>
      <span className={`status ${device.status === "ONLINE" ? "good" : device.status === "BUSY" ? "busy" : "off"}`}>{statusText(device)}</span>
      <span className="row end">
        <button className="button secondary compact" disabled={!on} onClick={() => void send(connectCommand(device, new Set()))} aria-label={`View ${device.name} only`}>View only</button>
        <button className="button primary compact" disabled={!on} onClick={() => void send(connectCommand(device, EVERYTHING))} aria-label={`Connect to ${device.name}`}>Connect</button>
      </span>
    </li>
  );
}

/** The other computers: those of the person's server, and the ones reached by their address. */
export function Devices() {
  const { state, direct } = useCore();
  if (!state) return null;
  return (
    <section className="page">
      <h1>Computers</h1>
      {state.enrolled && <OnServer />}
      {direct && <ByAddress direct={direct} />}
    </section>
  );
}

function OnServer() {
  const core = useCore();
  const state = core.state;
  const signedIn = state?.signed_in === true;
  // The list is asked for when the page opens and then kept fresh: a computer that comes on shows up by itself.
  useEffect(() => {
    if (!signedIn) return;
    void send({ cmd: "devices" });
    const timer = window.setInterval(() => void send({ cmd: "devices" }), 10000);
    return () => window.clearInterval(timer);
  }, [signedIn]);
  if (!state) return null;
  if (!signedIn) {
    return (
        <div className="panel card signin">
          <p>Sign in to {state.organization || "your server"} to see the computers you can use.</p>
          <p className="muted small">Signing in happens in your browser, on your server's own page. This app never sees your password.</p>
          {core.signInUrl && <p className="banner info" role="status">Finish signing in in your browser. This page changes by itself when you are done.</p>}
          {core.error && <p className="banner danger" role="alert">{core.error.message}</p>}
          <div className="row end"><button className="button primary" onClick={() => void send({ cmd: "sign_in" })}>{core.signInUrl ? "Open the sign-in page again" : "Sign in"}</button></div>
        </div>
    );
  }
  const list = others(core.devices, state.device_id);
  return (
    <>
      {core.error && !core.error.session_id && <p className="banner danger" role="alert">{core.error.message}</p>}
      {!core.devicesLoaded ? <p className="muted">Loading</p> : list.length === 0 ? (
        <div className="panel card empty-note">
          <p><strong>No other computers yet</strong></p>
          <p className="muted">Add a computer in the web console of your server: Devices, Add device. It shows up here once it is added.</p>
        </div>
      ) : <ul className="panel devices">{list.map((device) => <Row key={device.id} device={device} />)}</ul>}
      <p className="muted small">A computer reached by RDP or VNC opens from the web console, not from this app.</p>
    </>
  );
}
