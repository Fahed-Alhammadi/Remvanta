import { useState } from "react";
import type { FormEvent, ReactNode } from "react";
import { ApiError, api } from "../api";
import type { Backup, BackupList, EmailSettings, Overview, Settings as AllSettings } from "../api";
import { dateTime, fileSize, joinSender, splitSender } from "../format";
import type { Sender } from "../format";
import { useLoad } from "../hooks";
import { useSession } from "../session";
import { Badge, Button, Check, Confirm, Empty, Field, FormError, IconButton, Link, LoadError, PageHead, Tick, useAction, useToast } from "../ui";

type Section = keyof AllSettings;

/** How this server behaves. A change is in force as soon as it is saved; nothing restarts. */
export function Settings() {
  const { info, user, refresh, onePerson, simple, showGroups } = useSession();
  const settings = useLoad(() => api.get<AllSettings>("/settings"), []);
  const overview = useLoad(() => api.get<Overview>("/overview"), []);
  const relay = overview.data?.health?.relay;
  const data = settings.data;
  return (
    <>
      <PageHead title="Settings" sub="How this server behaves. A change takes effect as soon as you save it." />
      {settings.error && !data && <div className="panel"><LoadError error={settings.error} retry={settings.reload} /></div>}
      {data && (
        <>
          <SectionForm name="general" title="General" value={data.general} onSaved={() => { settings.reload(); void refresh(); }}>
            {(v, set, errors) => (
              <>
                <Field label="Organization name" hint="Shown on the sign-in page and in the apps." error={errors.organization_name}>
                  <input className="input" value={v.organization_name} maxLength={80} onChange={(e) => set({ organization_name: e.target.value })} />
                </Field>
                <dl className="facts flush">
                  <dt>Address</dt><dd className="mono">{window.location.origin}</dd>
                  <dt>Server version</dt><dd className="num">{info.version}</dd>
                  <dt>Protocol</dt><dd className="num">Version {info.protocol}. Apps need version {info.min_supported_protocol} or newer.</dd>
                </dl>
              </>
            )}
          </SectionForm>

          {user.role === "owner" && <SectionForm name="email" title="Email" value={data.email} onSaved={() => { settings.reload(); void refresh(); }} after={<TestEmail on={data.email.host !== ""} />}
            body={({ password_set: _, ...v }) => (v.security === "none" ? { ...v, password: "" } : v)}
            status={data.email.host ? <Badge tone="success" icon="check">On</Badge> : <Badge tone="neutral" icon="info">Off</Badge>}>
            {(v, set, errors) => <EmailFields v={v} set={set} errors={errors} />}
          </SectionForm>}

          <SectionForm name="devices" title="Adding computers" value={data.devices} onSaved={settings.reload}>
            {(v, set) => (
              <Check label="Allow new computers to ask" hint="Anyone who knows this server's address can send a request. It gives them nothing until you accept it. Turn this off when all your computers are added." checked={v.allow_requests} onChange={(allow_requests) => set({ allow_requests })} />
            )}
          </SectionForm>

          <SectionForm name="security" title="Sign-in and sessions" value={data.security} onSaved={settings.reload}>
            {(v, set, errors) => (
              <>
                <p className="muted">Two-step sign-in is always required for owners and admins.</p>
                <div className="form-grid">
                  <NumberField label="Sign out after no use for" unit="minutes" min={5} max={1440} value={v.session_idle_minutes} error={errors.session_idle_minutes} onChange={(n) => set({ session_idle_minutes: n })} />
                  <NumberField label="Longest time signed in" unit="days" min={1} max={90} value={v.session_max_days} error={errors.session_max_days} onChange={(n) => set({ session_max_days: n })} />
                  <NumberField label="Wrong sign-in tries allowed" unit="tries" min={3} max={50} value={v.sign_in_attempts} error={errors.sign_in_attempts} onChange={(n) => set({ sign_in_attempts: n })} />
                  <NumberField label="Counted over" unit="minutes" min={1} max={120} value={v.sign_in_window_minutes} error={errors.sign_in_window_minutes} onChange={(n) => set({ sign_in_window_minutes: n })} />
                  <NumberField label="Ask again before a risky change after" unit="minutes" min={1} max={60} value={v.step_up_minutes} error={errors.step_up_minutes} onChange={(n) => set({ step_up_minutes: n })} />
                </div>
                <p className="muted small">Tries are counted for each address and for each account. Risky changes are things like revoking a device, changing a role or changing these settings.</p>
              </>
            )}
          </SectionForm>

          <SectionForm name="relay" title="Relay" value={data.relay} onSaved={settings.reload}
            status={relay === "ok" ? <Badge tone="success" icon="check">Working</Badge> : relay ? <Badge tone="danger" icon="failed">Not reachable</Badge> : undefined}>
            {(v, set, errors) => (
              <>
                <p className="muted">The relay carries sessions that cannot connect directly. It never sees their content.</p>
                <Field label="Relay address" hint="The name or address the apps use to reach the relay. Leave empty to use the address they reach this server at." error={errors.host}>
                  <input className="input narrow" value={v.host} maxLength={253} spellCheck={false} autoCapitalize="none" placeholder={window.location.hostname} onChange={(e) => set({ host: e.target.value.trim() })} />
                </Field>
              </>
            )}
          </SectionForm>

          <SectionForm name="retention" title="History" value={data.retention} onSaved={settings.reload}>
            {(v, set, errors) => (
              <>
                <p className="muted">Older entries are removed for good, once an hour.</p>
                <Keep label="Audit log" unit="days" min={30} value={v.audit_days} error={errors.audit_days} onChange={(n) => set({ audit_days: n })} />
                <Keep label="Ended sessions" unit="days" min={7} value={v.session_days} error={errors.session_days} onChange={(n) => set({ session_days: n })} />
              </>
            )}
          </SectionForm>

          <SectionForm name="backup" title="Backups" value={data.backup} onSaved={settings.reload} after={<Backups />}>
            {(v, set, errors) => (
              <>
                <Check label="Make a backup every day" hint="Kept in the server's data volume, next to the data itself." checked={v.automatic} onChange={(automatic) => set({ automatic })} />
                <NumberField label="Daily backups to keep" unit="backups" min={1} max={60} value={v.keep} error={errors.keep} onChange={(n) => set({ keep: n })} />
              </>
            )}
          </SectionForm>
        </>
      )}
      {onePerson && (
        <section className="panel" aria-labelledby="settings-many">
          <div className="panel-head"><h2 id="settings-many" className="grow">Groups and users</h2></div>
          <div className="panel-body stack-sm">
            <p>{simple ? "One person uses this server, so groups, users and policies are hidden." : "One person uses this server. Groups, users and policies are shown in this browser."}</p>
            <div><button type="button" className="link" onClick={() => showGroups(simple)}>{simple ? "Show groups and users" : "Hide groups and users"}</button></div>
          </div>
        </section>
      )}
    </>
  );
}

/** One section of the settings: its own form, its own Save, its own revision. */
function SectionForm<K extends Section>({ name, title, value, status, after, body: toBody, onSaved, children }: {
  name: K; title: string; value: AllSettings[K]; status?: ReactNode; after?: ReactNode; onSaved: () => void;
  /** What is sent, where that is not all that is shown. */
  body?: (draft: Omit<AllSettings[K], "revision">) => object;
  children: (draft: AllSettings[K], set: (changes: Partial<AllSettings[K]>) => void, errors: Record<string, string>) => ReactNode;
}) {
  const [draft, setDraft] = useState(value);
  const [revision, setRevision] = useState(value.revision);
  const { busy, error, run } = useAction();
  const toast = useToast();
  // Someone else's save arrives with a newer revision: show theirs.
  if (value.revision !== revision) {
    setRevision(value.revision);
    setDraft(value);
  }
  const changed = JSON.stringify(draft) !== JSON.stringify(value);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    const { revision: _, ...body } = draft;
    if (await run(async () => { await api.put(`/settings/${name}`, toBody ? toBody(body) : body, { "If-Match": String(value.revision) }); })) {
      toast(`${title} saved`);
      onSaved();
    }
  };
  const conflict = error?.code === "REVISION_CONFLICT";
  return (
    <section className="panel" aria-labelledby={`settings-${name}`}>
      <div className="panel-head"><h2 id={`settings-${name}`} className="grow">{title}</h2>{status}</div>
      <form className="panel-body stack" onSubmit={(e) => void save(e)} noValidate>
        {conflict
          ? <div className="banner warning" role="alert"><span className="grow">Someone else changed these settings while you were editing.</span><button type="button" className="link" onClick={onSaved}>Show theirs</button></div>
          : <FormError error={error && Object.keys(error.fields).length === 0 ? error : undefined} />}
        {children(draft, (changes) => setDraft({ ...draft, ...changes }), error?.fields ?? {})}
        <div className="row">
          <Button variant="primary" type="submit" busy={busy} disabled={!changed}>Save</Button>
          {changed && <Button variant="tertiary" onClick={() => setDraft(value)}>Discard changes</Button>}
        </div>
      </form>
      {after}
    </section>
  );
}

const ports = { tls: 465, starttls: 587, none: 25 };

function EmailFields({ v, set, errors }: { v: EmailSettings; set: (changes: Partial<EmailSettings>) => void; errors: Record<string, string> }) {
  // Two fields, and one setting. What is typed stays as it is typed until it is saved.
  const [sender, setSender] = useState(() => splitSender(v.from));
  const [last, setLast] = useState(v.from);
  if (last !== v.from) {
    setLast(v.from);
    setSender(splitSender(v.from));
  }
  const type = (change: Partial<Sender>) => {
    const next = { ...sender, ...change };
    setSender(next);
    setLast(joinSender(next));
    set({ from: joinSender(next) });
  };
  return (
    <>
      <p className="muted">With a mail server this server can send invitations, and a link when somebody forgot the password. Leave the mail server empty to turn it off: then nothing of this is kept.</p>
      <div className="form-grid">
        <Field label="Mail server (SMTP)" error={errors.host}>
          <input className="input" value={v.host} maxLength={253} spellCheck={false} autoCapitalize="none" placeholder="smtp.example.com"
            onChange={(e) => set({ host: e.target.value.trim(), ...(v.address ? {} : { address: window.location.origin }) })} />
        </Field>
        <Field label="Encryption" error={errors.security}>
          <select className="select" value={v.security} onChange={(e) => {
            const security = e.target.value as EmailSettings["security"];
            set({ security, ...(Object.values(ports).includes(v.port) ? { port: ports[security] } : {}) });
          }}>
            <option value="starttls">STARTTLS (usual)</option><option value="tls">TLS from the start</option><option value="none">None, without a password</option>
          </select>
        </Field>
        <Field label="Port" error={errors.port}>
          <input className="input number" type="number" inputMode="numeric" min={1} max={65535} value={Number.isNaN(v.port) ? "" : v.port} onChange={(e) => set({ port: e.target.value === "" ? NaN : Math.trunc(Number(e.target.value)) })} />
        </Field>
      </div>
      <div className="form-grid">
        <Field label="Username" error={errors.username}>
          <input className="input" value={v.username} maxLength={254} spellCheck={false} autoCapitalize="none" autoComplete="off" onChange={(e) => set({ username: e.target.value })} />
        </Field>
        <Field label="Password" error={errors.password} hint={v.security === "none" ? "Never sent without encryption." : v.password_set ? "One is stored. Type a new one to replace it." : "Many mail services want an app password here."}>
          <input className="input" type="password" disabled={v.security === "none"} value={v.password ?? ""} maxLength={1024} autoComplete="new-password" onChange={(e) => set({ password: e.target.value || undefined })} />
        </Field>
      </div>
      <div className="form-grid">
        <Field label="Sender's name" hint="What people see as the sender.">
          <input className="input" value={sender.name} maxLength={100} placeholder="Remvanta" autoComplete="off" onChange={(e) => type({ name: e.target.value })} />
        </Field>
        <Field label="Sender's address" hint="One your mail service lets you send from." error={errors.from}>
          <input className="input" type="email" value={sender.address} maxLength={254} spellCheck={false} autoCapitalize="none" autoComplete="off" placeholder="remvanta@example.com" onChange={(e) => type({ address: e.target.value.trim() })} />
        </Field>
        <Field label="Address of this server" hint="Links in emails begin with it." error={errors.address}>
          <input className="input" value={v.address} maxLength={300} spellCheck={false} autoCapitalize="none" placeholder={window.location.origin} onChange={(e) => set({ address: e.target.value.trim() })} />
        </Field>
      </div>
    </>
  );
}

function TestEmail({ on }: { on: boolean }) {
  const { user } = useSession();
  const toast = useToast();
  const { busy, error, run } = useAction();
  if (!on) return null;
  return (
    <div className="panel-part stack-sm">
      <FormError error={error} />
      {user.email
        ? <div className="row-wrap"><Button busy={busy} onClick={() => void run(async () => { const { to } = await api.post<{ to: string }>("/settings/email/test"); toast(`A test went to ${to}`); })}>Send a test</Button><span className="muted small">It goes to {user.email}, with what is saved.</span></div>
        : <p className="muted">To send a test, add your email address on your <Link to="/account" className="link">Account page</Link>.</p>}
    </div>
  );
}

function NumberField({ label, unit, value, min, max, error, onChange }:
  { label: string; unit: string; value: number; min: number; max: number; error?: string; onChange: (n: number) => void }) {
  return (
    <Field label={label} hint={`${min} to ${max} ${unit}.`} error={error}>
      <input className="input number" type="number" inputMode="numeric" min={min} max={max} value={Number.isNaN(value) ? "" : value}
        onChange={(e) => onChange(e.target.value === "" ? NaN : Math.trunc(Number(e.target.value)))} />
    </Field>
  );
}

/** A number of days, or for ever (which the server stores as 0). */
function Keep({ label, unit, min, value, error, onChange }: { label: string; unit: string; min: number; value: number; error?: string; onChange: (n: number) => void }) {
  const [last, setLast] = useState(value || 365);
  return (
    <fieldset className="keep">
      <legend className="label">{label}</legend>
      <Check label="Keep for ever" checked={value === 0} onChange={(forever) => onChange(forever ? 0 : last)} />
      {value !== 0 && <NumberField label={`Keep the ${label.toLowerCase()} for`} unit={unit} min={min} max={3650} value={value} error={error} onChange={(n) => { setLast(n || last); onChange(n); }} />}
    </fieldset>
  );
}

const backupKinds: Record<Backup["kind"], string> = { auto: "Daily", manual: "By hand", update: "Before an update" };

function Backups() {
  const { user, isAdmin } = useSession();
  const toast = useToast();
  const [removing, setRemoving] = useState<Backup[]>();
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const list = useLoad(() => api.get<BackupList>("/backups"), []);
  const { busy, error, run } = useAction();
  const create = async () => {
    if (await run(async () => { await api.post("/backups"); })) {
      toast("Backup made");
      list.reload();
    }
  };
  const data = list.data;
  const chosen = data?.items.filter((b) => picked.has(b.name)) ?? []; // a daily backup may have gone by itself since
  const all = !!data && chosen.length === data.items.length;
  const pick = (name: string, on: boolean) => setPicked((was) => {
    const now = new Set(was);
    if (on) now.add(name); else now.delete(name);
    return now;
  });
  /** One after the other. When one fails, the dialog goes on with what is left. */
  const remove = async (backups: Backup[]) => {
    let left = backups;
    try {
      for (const b of backups) {
        try {
          await api.delete(`/backups/${b.name}`);
        } catch (e) {
          if (!(e instanceof ApiError && e.status === 404)) throw e; // gone already, by the daily cleaning or in another tab
        }
        left = left.slice(1);
        pick(b.name, false);
      }
    } catch (e) {
      const done = backups.length - left.length;
      if (done > 0 && e instanceof ApiError) throw new ApiError(e.status, e.code, `${done} of ${backups.length} were deleted, then it stopped. ${e.message}`);
      throw e;
    } finally {
      if (left.length > 0) setRemoving(left);
      list.reload();
    }
    toast(backups.length === 1 ? "Backup deleted" : `${backups.length} backups deleted`);
  };
  return (
    <div className="panel-part">
      <div className="row">
        <h3 className="grow">Backups on this server</h3>
        {user.role === "owner" && data?.available !== false && <Button icon="download" busy={busy} onClick={() => void create()}>Back up now</Button>}
      </div>
      <FormError error={error} />
      {list.error && !data && <LoadError error={list.error as ApiError} retry={list.reload} />}
      {data && !data.available && <div className="banner warning" role="status"><span>This server was started without the database tools, so it cannot make backups. The published image has them.</span></div>}
      {data && data.items.length === 0 && data.available && <Empty icon="download" title="No backups yet">The first daily backup is made within a day of turning it on.</Empty>}
      {chosen.length > 0 && (
        <div className="row-wrap" role="group" aria-label="Selected backups">
          <span className="grow selected">{chosen.length} of {data!.items.length} selected</span>
          {!all && <Button compact variant="tertiary" onClick={() => setPicked(new Set(data!.items.map((b) => b.name)))}>Select all</Button>}
          <Button compact variant="tertiary" onClick={() => setPicked(new Set())}>Clear selection</Button>
          <Button compact variant="danger" icon="trash" onClick={() => setRemoving(chosen)}>Delete selected</Button>
        </div>
      )}
      {data && data.items.length > 0 && (
        <div className="table-wrap">
          <table className="cards">
            <thead><tr>{isAdmin && <th scope="col" className="pick"><Tick label="Select all backups" checked={all} some={chosen.length > 0 && !all} onChange={(on) => setPicked(new Set(on ? data.items.map((b) => b.name) : []))} /></th>}<th scope="col">File</th><th scope="col">Made</th><th scope="col">Kind</th><th scope="col" className="num">Size</th>{isAdmin && <th scope="col" className="actions"><span className="sr-only">Actions</span></th>}</tr></thead>
            <tbody>
              {data.items.map((b) => (
                <tr key={b.name}>
                  {isAdmin && <td className="pick"><Tick label={`Select ${b.name}`} checked={picked.has(b.name)} onChange={(on) => pick(b.name, on)} /></td>}
                  <td className="mono file">{b.name}</td>
                  <td data-label="Made" className="num">{dateTime(b.created_at)}</td>
                  <td data-label="Kind">{backupKinds[b.kind]}</td>
                  <td data-label="Size" className="num">{fileSize(b.size_bytes)}</td>
                  {isAdmin && <td className="actions"><IconButton icon="trash" label={`Delete ${b.name}`} onClick={() => setRemoving([b])} /></td>}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {removing && (
        <Confirm title={removing.length === 1 ? "Delete this backup?" : `Delete ${removing.length} backups?`} action={removing.length === 1 ? "Delete backup" : `Delete ${removing.length} backups`} danger onClose={() => setRemoving(undefined)}
          onConfirm={() => remove(removing)}>
          {removing.length === 1
            ? <p><span className="mono">{removing[0]!.name}</span>, made {dateTime(removing[0]!.created_at)}. The file is deleted from the server for good and cannot be brought back.</p>
            : <><p>These files are deleted from the server for good and cannot be brought back:</p><ul className="picked small">{removing.map((b) => <li key={b.name}>{backupKinds[b.kind]}, {dateTime(b.created_at)}</li>)}</ul></>}
          {removing.some((b) => b.kind === "update") && <p>{removing.length === 1 ? "It was made before an update." : "At least one was made before an update."} Without it you cannot go back to the version before that update.</p>}
          {data?.items.every((b) => removing.some((r) => r.name === b.name)) && <p><strong>{removing.length === 1 ? "It is the only backup on this server." : "These are all the backups on this server."}</strong></p>}
        </Confirm>
      )}
      <p className="muted small">
        A backup holds the database and this server's keys, so keep it as safe as a password. The files are in the <span className="mono">{data?.folder ?? "backups"}</span> folder
        of the data volume. A backup that only lives on the same disk does not protect against losing that disk: copy it somewhere else.
        The README explains how to copy one out and how to restore it.
      </p>
    </div>
  );
}
