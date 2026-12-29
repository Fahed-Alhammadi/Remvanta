import { useState } from "react";
import { api } from "../api";
import type { Device } from "../api";
import { useLoad } from "../hooks";
import { inOwnWindow } from "../sessionwindow";
import { Button, Empty, Link, LoadError } from "../ui";
import { thisComputer } from "../viewer/mirror";
import { ControlDevice } from "./control";

/** Connect to a computer: first what the server knows about it, then its screen. */
export function Reach({ id }: { id: string }) {
  // Asked once: a session that finds it out goes on.
  const [warn, setWarn] = useState(() => thisComputer.get() === id);
  const device = useLoad(() => api.get<Device>(`/devices/${id}`), [id]);
  const d = device.data;
  if (!d && device.error) {
    return (
      <>
        <nav className="crumbs" aria-label="Breadcrumb"><Link to="/devices">Devices</Link></nav>
        <div className="panel">
          {device.error.status === 404
            ? <Empty icon="monitor" title="No such device" action={<Link to="/devices" className="button secondary">Back to Devices</Link>}>It may have been removed, or you may not have access to it.</Empty>
            : <LoadError error={device.error} retry={device.reload} />}
        </div>
      </>
    );
  }
  if (!d) return <div className="panel panel-body" aria-busy="true"><span className="skeleton w2" /></div>;
  if (warn) {
    return (
      <div className="stage-note" role="status">
        <h2>{d.name} is the computer you are using now</h2>
        <p>You would see your own screen, and in it the same screen again, without end. To use it from far, open this page on another computer.</p>
        <div className="row-wrap">
          {inOwnWindow() ? <Button onClick={() => window.close()}>Close this window</Button> : <Link to={`/devices/${id}`} className="button secondary">Back to the device</Link>}
          <Button onClick={() => setWarn(false)}>Connect anyway</Button>
        </div>
      </div>
    );
  }
  return <ControlDevice id={id} device={d} />;
}
