import { useState } from "react";
import type { FormEvent } from "react";
import { api } from "../api";
import { dateTime } from "../format";
import { displayName, roleNames, useSession } from "../session";
import { Badge, Button, Dialog, Field, FormError, PageHead, Segmented, useAction, useToast } from "../ui";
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
        <dl className="facts">
          <dt>Name</dt><dd>{displayName(user)}</dd>
          <dt>Username</dt><dd>{user.username}</dd>
          {user.email && <><dt>Email</dt><dd>{user.email}</dd></>}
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
      <section className="panel" aria-labelledby="password">
        <div className="panel-head"><h2 id="password">Password</h2></div>
        <div className="panel-body"><ChangePassword onChanged={() => toast("Password changed")} /></div>
      </section>
      {totp && (
        <Dialog title="Two-step sign-in" onClose={() => setTotp(false)}>
          <TotpSetup doneLabel="Done" onDone={() => { setTotp(false); void refresh(); toast("Two-step sign-in is on"); }} />
        </Dialog>
      )}
    </>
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
