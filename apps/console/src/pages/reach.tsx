import { api } from "../api";
import type { Device } from "../api";
import { useLoad } from "../hooks";
import { Empty, Link, LoadError } from "../ui";
import { ControlDevice } from "./control";

/** Connect to a computer: first what the server knows about it, then its screen. */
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
  if (!d) return <div className="panel panel-body" aria-busy="true"><span className="skeleton w2" /></div>;
  return <ControlDevice id={id} device={d} />;
}
