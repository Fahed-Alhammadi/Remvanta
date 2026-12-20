import { Suspense, lazy } from "react";
import { api } from "../api";
import type { Device } from "../api";
import { useLoad } from "../hooks";
import { Empty, Link, LoadError } from "../ui";
import { ControlDevice } from "./control";

// The page for RDP and VNC brings the Guacamole client with it, which is large and only
// used there: it is loaded only when someone connects to such a computer.
const ConnectDevice = lazy(() => import("./connect").then((m) => ({ default: m.ConnectDevice })));

const loading = <div className="panel panel-body" aria-busy="true"><span className="skeleton w2" /></div>;

/** Connect to a computer: one address for every kind, the right page for each. */
export function Reach({ id }: { id: string }) {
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
  if (!d) return loading;
  return d.connection === "app" ? <ControlDevice id={id} device={d} /> : <Suspense fallback={loading}><ConnectDevice id={id} /></Suspense>;
}
