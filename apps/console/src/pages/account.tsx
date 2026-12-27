import { useRef, useState } from "react";
import type { FormEvent } from "react";
import { api } from "../api";
import type { AppSignIn, Passkey, PasskeyOptions, User, Viewer } from "../api";
import { Avatar, squarePicture } from "../avatar";
import { dateTime, relativeTime } from "../format";
import { useLoad } from "../hooks";
import { createPasskey, passkeysAvailable } from "../passkey";
import { displayName, roleNames, useSession } from "../session";
import { Badge, Button, Confirm, Dialog, Field, FormError, PageHead, Segmented, useAction, useToast } from "../ui";
import { TotpSetup } from "./signin";

type Appearance = "system" | "light" | "dark";
const key = "remvanta.appearance";

function readAppearance(): Appearance {
  try {
    const v = localStorage.getItem(key);
    return v === "light" || v === "dark" ? v : "system";
  } catch {
    return "system";
  }
}

export function Account() {
  const { user, signOut, refresh } = useSession();
  const toast = useToast();
  const [appearance, setAppearance] = useState<Appearance>(readAppearance);
  const [totp, setTotp] = useState(false);
  const choose = (v: Appearance) => {
    setAppearance(v);
    if (v === "system") delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = v;
    try {
      if (v === "system") localStorage.removeItem(key);
      else localStorage.setItem(key, v);
    } catch {
      // Private browsing: the choice lasts until the tab closes.
    }
  };
  return (
    <>
      <PageHead title="Account" sub="Your own sign-in and how the console looks on this browser.">
        <Button icon="logout" onClick={() => void signOut()}>Sign out</Button>
      </PageHead>
      <section className="panel" aria-labelledby="profile">
        <div className="panel-head"><h2 id="profile">Profile</h2></div>
        <Profile />
        <dl className="facts">
          <dt>Username</dt><dd>{user.username}</dd>
          <dt>Role</dt><dd>{roleNames[user.role]}</dd>
          <dt>Member since</dt><dd className="num">{dateTime(user.created_at)}</dd>
        </dl>
      </section>
      <section className="panel" aria-labelledby="appearance">
        <div className="panel-head"><h2 id="appearance">Appearance</h2></div>
        <div className="panel-body stack-sm">
          <div><Segmented label="Appearance" value={appearance} onChange={choose} options={[["system", "System"], ["light", "Light"], ["dark", "Dark"]]} /></div>
          <p className="muted small">System follows this computer's light or dark setting.</p>
        </div>
      </section>
      <section className="panel" aria-labelledby="two-step">
        <div className="panel-head"><h2 id="two-step" className="grow">Two-step sign-in</h2>{user.mfa_enabled ? <Badge tone="success" icon="check">On</Badge> : <Badge tone="warning" icon="alert">Off</Badge>}</div>
        <div className="panel-body stack-sm">
          <p>{user.mfa_enabled ? "You enter a code from your authenticator app each time you sign in." : "Add a code from an authenticator app to your sign-in."}</p>
          <div><Button onClick={() => setTotp(true)}>{user.mfa_enabled ? "Move to a new authenticator" : "Set up two-step sign-in"}</Button></div>
          {user.mfa_enabled && <p className="muted small">Moving replaces the old authenticator and gives you new recovery codes.</p>}
        </div>
      </section>
      <Passkeys />
      <Browsers />
      <section className="panel" aria-labelledby="password">
        <div className="panel-head"><h2 id="password">Password</h2></div>
        <div className="panel-body"><ChangePassword onChanged={() => toast("Password changed")} /></div>
      </section>
      <Apps />
      {totp && (
        <Dialog title="Two-step sign-in" onClose={() => setTotp(false)}>
          <TotpSetup doneLabel="Done" onDone={() => { setTotp(false); void refresh(); toast("Two-step sign-in is on"); }} />
        </Dialog>
      )}
    </>
  );
}

function Profile() {
  const { user, refresh } = useSession();
  const toast = useToast();
  const mine = { first_name: user.first_name ?? "", last_name: user.last_name ?? "", email: user.email ?? "" };
  const [draft, setDraft] = useState(mine);
  const pick = useRef<HTMLInputElement>(null);
  const { busy, error, run } = useAction();
  const picture = useAction();
  const [unreadable, setUnreadable] = useState("");
  const changed = JSON.stringify(draft) !== JSON.stringify(mine);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (await run(async () => {
      const now = await api.patch<User>("/account", draft);
      setDraft({ first_name: now.first_name ?? "", last_name: now.last_name ?? "", email: now.email ?? "" });
      await refresh();
    })) toast("Profile saved");
  };
  const setPicture = async (file: File | undefined) => {
    if (!file) return;
    setUnreadable("");
    let small: Blob;
    try {
      small = await squarePicture(file);
    } catch (e) {
      return setUnreadable((e as Error).message);
    }
    if (await picture.run(async () => { await api.put("/account/picture", small); await refresh(); })) toast("Picture saved");
  };
  const removePicture = async () => {
    if (await picture.run(async () => { await api.delete("/account/picture"); await refresh(); })) toast("Picture removed");
  };
  return (
    <form className="panel-body stack" onSubmit={(e) => void save(e)} noValidate>
      <div className="row">
        <Avatar user={user} large />
        <div className="stack-sm">
          <strong>{displayName(user)}</strong>
          <div className="row-wrap">
            <input ref={pick} type="file" accept="image/png,image/jpeg,image/webp" hidden onChange={(e) => { void setPicture(e.target.files?.[0]); e.target.value = ""; }} />
            <Button compact busy={picture.busy} onClick={() => pick.current?.click()}>{user.picture ? "Change picture" : "Add a picture"}</Button>
            {user.picture && <Button compact variant="tertiary" disabled={picture.busy} onClick={() => void removePicture()}>Remove picture</Button>}
          </div>
        </div>
      </div>
      {unreadable && <p className="error" role="alert">{unreadable}</p>}
      <FormError error={picture.error} />
      <FormError error={error && Object.keys(error.fields).length === 0 ? error : undefined} />
      <div className="form-grid">
        <Field label="First name" error={error?.fields.first_name}><input className="input" value={draft.first_name} maxLength={64} autoComplete="given-name" onChange={(e) => setDraft({ ...draft, first_name: e.target.value })} /></Field>
        <Field label="Last name" error={error?.fields.last_name}><input className="input" value={draft.last_name} maxLength={64} autoComplete="family-name" onChange={(e) => setDraft({ ...draft, last_name: e.target.value })} /></Field>
      </div>
      <Field label="Email" hint="You can sign in with it. A link for a new password goes there." error={error?.fields.email}>
        <input className="input" type="email" value={draft.email} maxLength={254} autoComplete="email" onChange={(e) => setDraft({ ...draft, email: e.target.value })} />
      </Field>
      <div className="row">
        <Button variant="primary" type="submit" busy={busy} disabled={!changed}>Save</Button>
        {changed && <Button variant="tertiary" onClick={() => setDraft(mine)}>Discard changes</Button>}
      </div>
    </form>
  );
}

function ChangePassword({ onChanged }: { onChanged: () => void }) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const { busy, error, run } = useAction();
  const mismatch = again !== "" && again !== next;
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (await run(async () => { await api.post("/account/password", { current_password: current, new_password: next }); })) {
      setCurrent(""); setNext(""); setAgain("");
      onChanged();
    }
  };
  return (
    <form onSubmit={(e) => void submit(e)} className="stack narrow">
      <FormError error={error} />
      <Field label="Current password" error={error?.fields.current_password}>
        <input className="input" type="password" value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" />
      </Field>
      <Field label="New password" hint="At least 12 characters." error={error?.fields.new_password}>
        <input className="input" type="password" value={next} onChange={(e) => setNext(e.target.value)} autoComplete="new-password" minLength={12} />
      </Field>
      <Field label="New password again" error={mismatch ? "The two passwords are not the same." : undefined}>
        <input className="input" type="password" value={again} onChange={(e) => setAgain(e.target.value)} autoComplete="new-password" aria-invalid={mismatch} />
      </Field>
      <div><Button variant="primary" type="submit" busy={busy} disabled={!current || next.length < 12 || next !== again}>Change password</Button></div>
      <p className="muted small">Changing it signs you out on your other browsers.</p>
    </form>
  );
}

/** The browsers this person connects to computers from. */
function Browsers() {
  const toast = useToast();
  const list = useLoad(() => api.get<{ items: Viewer[] }>("/viewer/devices"), []);
  const [removing, setRemoving] = useState<Viewer>();
  const items = list.data?.items ?? [];
  return (
    <section className="panel" aria-labelledby="browsers">
      <div className="panel-head"><h2 id="browsers">Browsers</h2></div>
      {items.length === 0 ? (
        <div className="panel-body"><p className="muted">No browser is registered. One is added by itself the first time you connect to a computer from it.</p></div>
      ) : (
        <ul className="rows" aria-label="Browsers registered to you">
          {items.map((v) => (
            <li key={v.id}>
              <span className="grow"><strong>{v.name}</strong><span className="muted small">Added {dateTime(v.created_at)}.{v.last_seen_at ? ` Last used ${relativeTime(v.last_seen_at).toLowerCase()}.` : ""}</span></span>
              <Button compact onClick={() => setRemoving(v)} aria-label={`Remove ${v.name}`}>Remove</Button>
            </li>
          ))}
        </ul>
      )}
      {removing && (
        <Confirm title="Remove this browser?" action="Remove" danger onClose={() => setRemoving(undefined)}
          onConfirm={async () => { await api.delete(`/viewer/devices/${removing.id}`); list.reload(); toast("Browser removed"); }}>
          <strong>{removing.name}</strong> is forgotten, and a session it has open ends now. It is added again the next time you connect from that browser.
        </Confirm>
      )}
    </section>
  );
}

function Passkeys() {
  const toast = useToast();
  const list = useLoad(() => api.get<{ items: Passkey[] }>("/account/passkeys"), []);
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<Passkey>();
  const available = passkeysAvailable();
  const items = list.data?.items ?? [];
  return (
    <section className="panel" aria-labelledby="passkeys">
      <div className="panel-head">
        <h2 id="passkeys" className="grow">Passkeys</h2>
        {available && <Button icon="plus" onClick={() => setAdding(true)}>Add a passkey</Button>}
      </div>
      <div className="panel-body stack-sm">
        <p>A passkey signs you in with this device's fingerprint, face or PIN, with no password and no code. It also confirms that it is you before a risky change or a connection. It only works on this server's own address.</p>
        {!available && <p className="muted small">Browsers allow passkeys only over HTTPS. Open the console at an https:// address to add or use one.</p>}
      </div>
      {items.length > 0 && (
        <ul className="rows" aria-label="Your passkeys">
          {items.map((p) => (
            <li key={p.id}>
              <span className="grow"><strong>{p.name}</strong><span className="muted small">Added {dateTime(p.created_at)}. {p.last_used_at ? `Last used ${relativeTime(p.last_used_at)}.` : "Not used yet."}</span></span>
              <Button compact variant="danger-quiet" onClick={() => setRemoving(p)} aria-label={`Remove ${p.name}`}>Remove</Button>
            </li>
          ))}
        </ul>
      )}
      {adding && <AddPasskey onClose={() => setAdding(false)} onAdded={() => { setAdding(false); list.reload(); toast("Passkey added"); }} />}
      {removing && (
        <Confirm title="Remove this passkey?" action="Remove passkey" danger onClose={() => setRemoving(undefined)}
          onConfirm={async () => { await api.delete(`/account/passkeys/${removing.id}`); list.reload(); toast("Passkey removed"); }}>
          You will no longer be able to sign in with <strong>{removing.name}</strong>. The device may still list it; you can delete it there too.
        </Confirm>
      )}
    </section>
  );
}

function AddPasskey({ onClose, onAdded }: { onClose: () => void; onAdded: () => void }) {
  const [name, setName] = useState("");
  const { busy, error, run } = useAction();
  const add = async () => {
    if (!name.trim()) return;
    if (await run(async () => {
      const start = await api.post<PasskeyOptions>("/account/passkeys/options");
      const credential = await createPasskey(start.options);
      await api.post("/account/passkeys", { ceremony_id: start.ceremony_id, name: name.trim(), credential });
    })) onAdded();
  };
  return (
    <Dialog title="Add a passkey" onClose={onClose} onSubmit={() => void add()} footer={
      <>
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="primary" type="submit" busy={busy} disabled={!name.trim()}>Continue</Button>
      </>
    }>
      <FormError error={error} />
      <Field label="Name for this passkey" hint="So you can tell your passkeys apart, for example the device it is on." error={error?.fields.name}>
        <input className="input" value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
      </Field>
      <p className="muted small">Your browser asks where to keep it next.</p>
    </Dialog>
  );
}

function Apps() {
  const toast = useToast();
  const list = useLoad(() => api.get<{ items: AppSignIn[] }>("/account/apps"), []);
  const [ending, setEnding] = useState<AppSignIn>();
  const items = list.data?.items ?? [];
  return (
    <section className="panel" aria-labelledby="apps">
      <div className="panel-head"><h2 id="apps">Signed-in apps</h2></div>
      {items.length === 0 ? (
        <div className="panel-body"><p className="muted">No Remvanta app is signed in as you. An app signs in through this browser and then appears here.</p></div>
      ) : (
        <ul className="rows" aria-label="Apps signed in as you">
          {items.map((a) => (
            <li key={a.id}>
              <span className="grow"><strong>{a.app_name || "Remvanta app"}</strong><span className="muted small">Signed in {dateTime(a.created_at)}. Last used {relativeTime(a.last_used_at)}.</span></span>
              <Button compact onClick={() => setEnding(a)} aria-label={`Sign out ${a.app_name || "Remvanta app"}`}>Sign out</Button>
            </li>
          ))}
        </ul>
      )}
      {ending && (
        <Confirm title="Sign this app out?" action="Sign out" onClose={() => setEnding(undefined)}
          onConfirm={async () => { await api.delete(`/account/apps/${ending.id}`); list.reload(); toast("App signed out"); }}>
          The app on <strong>{ending.app_name || "that computer"}</strong> will have to sign in again. Sessions it has open are not ended by this.
        </Confirm>
      )}
    </section>
  );
}
