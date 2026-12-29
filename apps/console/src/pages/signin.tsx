import qrcode from "qrcode-generator";
import { useEffect, useMemo, useState } from "react";
import type { FormEvent, ReactNode } from "react";
import { api } from "../api";
import type { AuthState, ServerInfo } from "../api";
import { Icon, Mark } from "../icons";
import { navigate, useTitle } from "../router";
import { passkeysAvailable, getPasskey } from "../passkey";
import type { PasskeyOptions } from "../api";
import { Button, Check, CopyButton, Field, FormError, useAction } from "../ui";

function AuthCard({ info, title, children, wide }: { info?: ServerInfo; title: string; children: ReactNode; wide?: boolean }) {
  useTitle(title);
  return (
    <main className="auth">
      <div className={`panel auth-card${wide ? " wide" : ""}`}>
        <div className="auth-brand"><Mark size={36} />Remvanta</div>
        <div>
          <h1>{title}</h1>
          {info && <p className="muted">{info.organization}</p>}
        </div>
        {children}
      </div>
    </main>
  );
}

/** For whoever lost the password or the second step. The owner's command replaces both. */
/** What Remvanta does, beside the sign-in. Nothing here is about this server. */
const promises: [icon: string, tone: string, title: string, text: string][] = [
  ["monitor", "blue", "Add it once", "Then nobody has to be there"],
  ["lock", "green", "Encrypted", "Your server cannot read it"],
  ["activity", "purple", "One port", "443, or direct if possible"],
  ["folder", "amber", "More than video", "Files, clipboard and sound"],
];

const Brand = () => (
  <div className="auth-brand">
    <Mark size={38} />
    <span className="brand-text">
      <span className="brand-name-shell">Remvanta</span>
      <span className="brand-sub">Self-hosted remote desktop</span>
    </span>
  </div>
);

function WayBackIn() {
  return (
    <details className="auth-help">
      <summary>Lost your password or your second step?</summary>
      <p>Lost your password? Ask an owner or admin of this server for a new password link: they make one on the Users page. Lost your second step? They can delete your account there and invite you again. If you are the owner, run "<span className="mono">docker exec remvanta remvanta reset-owner</span>" on the server.</p>
    </details>
  );
}

export function SignIn({ info, onState }: { info: ServerInfo; onState: (s: AuthState) => void }) {
  const [identifier, setIdentifier] = useState("");
  const [password, setPassword] = useState("");
  const { busy, error, run } = useAction();
  const [withPasskey, setWithPasskey] = useState(false);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => onState(await api.post<AuthState>("/auth/login", { identifier, password })));
  };
  const passkey = async () => {
    setWithPasskey(true);
    await run(async () => {
      const start = await api.post<PasskeyOptions>("/auth/passkey/options");
      const credential = await getPasskey(start.options);
      onState(await api.post<AuthState>("/auth/passkey", { ceremony_id: start.ceremony_id, credential }));
    });
    setWithPasskey(false);
  };
  useTitle("Sign in");
  return (
    <main className="auth">
      <div className="auth-split">
        <div className="auth-hero">
          <Brand />
          <div className="auth-hero-title">
            Reach. Control.
            <span>Anywhere, privately.</span>
          </div>
          <p className="muted">Your own Mac, Windows and Linux computers in your browser, through the server you run.</p>
          <ul className="auth-hero-grid">
            {promises.map(([icon, tone, title, text]) => (
              <li key={title} className="auth-mini">
                <span className="auth-mini-head"><span className={`squircle sm ${tone}`}><Icon name={icon} size={15} /></span>{title}</span>
                <span className="muted small">{text}</span>
              </li>
            ))}
          </ul>
          <div className="auth-hero-foot">
            <span>Runs on your own server</span>
            <span className="num">Version {info.version}</span>
          </div>
        </div>
        <div className="auth-form-pane">
          <Brand />
          <div>
            <h1>Sign in</h1>
            <p className="muted">{info.organization}</p>
          </div>
          <form onSubmit={submit}>
            <FormError error={error} />
            <Field label="Username or email">
              <input className="input" value={identifier} onChange={(e) => setIdentifier(e.target.value)} autoComplete="username" autoCapitalize="none" spellCheck={false} required autoFocus />
            </Field>
            <Field label="Password">
              <input className="input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" required />
            </Field>
            <Button variant="primary" type="submit" busy={busy && !withPasskey} disabled={!identifier || !password || busy}>Sign in</Button>
            {passkeysAvailable() && <Button icon="lock" busy={withPasskey} disabled={busy} onClick={() => void passkey()}>Use a passkey</Button>}
          </form>
          {info.sends_email && <Forgot identifier={identifier} />}
          <WayBackIn />
        </div>
      </div>
    </main>
  );
}

/** Asks for a link by email. The answer never says whether there is such a person here. */
function Forgot({ identifier }: { identifier: string }) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [sent, setSent] = useState(false);
  const { busy, error, run } = useAction();
  if (!open) return <div><button type="button" className="link" onClick={() => { setName(identifier); setOpen(true); }}>Forgot your password?</button></div>;
  if (sent) return <p role="status">If there is an account with an email address for that name, a link is on its way. It works for 30 minutes.</p>;
  return (
    <form onSubmit={(e) => { e.preventDefault(); void run(async () => { await api.post("/auth/forgot", { identifier: name }); setSent(true); }); }}>
      <FormError error={error} />
      <Field label="Your username or email" hint="We send you a link to choose a new password.">
        <input className="input" value={name} onChange={(e) => setName(e.target.value)} maxLength={254} autoCapitalize="none" spellCheck={false} autoFocus required />
      </Field>
      <Button type="submit" busy={busy} disabled={!name.trim()}>Send me a link</Button>
    </form>
  );
}

export function VerifyIdentity({ info, onState, onCancel }: { info: ServerInfo; onState: (s: AuthState) => void; onCancel: () => void }) {
  const [recovery, setRecovery] = useState(false);
  const [code, setCode] = useState("");
  const { busy, error, run, clear } = useAction();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => onState(await api.post<AuthState>("/auth/mfa", recovery ? { recovery_code: code.trim() } : { code })));
  };
  return (
    <AuthCard info={info} title="Verify your identity">
      <form onSubmit={submit}>
        <FormError error={error} />
        {recovery ? (
          <Field label="Recovery code" hint="Each recovery code works once.">
            <input className="input" value={code} onChange={(e) => setCode(e.target.value)} autoComplete="off" autoCapitalize="characters" spellCheck={false} autoFocus />
          </Field>
        ) : (
          <Field label="Code from your authenticator app">
            <input className="input code" value={code} onChange={(e) => setCode(e.target.value.replace(/\D/g, "").slice(0, 6))}
              inputMode="numeric" autoComplete="one-time-code" autoFocus />
          </Field>
        )}
        <Button variant="primary" type="submit" busy={busy} disabled={recovery ? code.trim().length < 8 : code.length !== 6}>Verify</Button>
        <div className="row">
          <button type="button" className="link" onClick={() => { setRecovery(!recovery); setCode(""); clear(); }}>
            {recovery ? "Use an authenticator code" : "Use a recovery code"}
          </button>
          <button type="button" className="link right" onClick={onCancel}>Cancel</button>
        </div>
      </form>
      <WayBackIn />
    </AuthCard>
  );
}

/** The QR code is drawn as SVG shapes: no image data, so the strict content policy allows it. */
function QR({ text }: { text: string }) {
  const { size, path } = useMemo(() => {
    const qr = qrcode(0, "M");
    qr.addData(text);
    qr.make();
    const n = qr.getModuleCount();
    let d = "";
    for (let r = 0; r < n; r++) for (let c = 0; c < n; c++) if (qr.isDark(r, c)) d += `M${c} ${r}h1v1h-1z`;
    return { size: n, path: d };
  }, [text]);
  return (
    <svg className="qr" viewBox={`0 0 ${size} ${size}`} role="img" aria-label="QR code for your authenticator app" shapeRendering="crispEdges">
      <path d={path} fill="#000000" />
    </svg>
  );
}

/** Two-step setup: scan, confirm with a code, then keep the recovery codes. Used at first sign-in and from Account. */
export function TotpSetup({ onDone, doneLabel }: { onDone: () => void; doneLabel: string }) {
  const [setup, setSetup] = useState<{ secret: string; otpauth_url: string }>();
  const [code, setCode] = useState("");
  const [codes, setCodes] = useState<string[]>();
  const [saved, setSaved] = useState(false);
  const start = useAction();
  const confirm = useAction();
  useEffect(() => {
    void start.run(async () => setSetup(await api.post("/account/totp/setup")));
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (codes) {
    return (
      <div className="stack">
        <div className="banner warning"><span>Keep these recovery codes somewhere safe. They are shown only now. Each one signs you in once if you lose your authenticator.</span></div>
        <div className="row">
          <ol className="codes grow">{codes.map((c) => <li key={c}>{c}</li>)}</ol>
        </div>
        <div className="row">
          <span className="muted grow">Copy all ten codes</span>
          <CopyButton value={codes.join("\n")} label="Copy recovery codes" />
        </div>
        <Check label="I have saved these codes" checked={saved} onChange={setSaved} />
        <Button variant="primary" disabled={!saved} onClick={onDone}>{doneLabel}</Button>
      </div>
    );
  }
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void confirm.run(async () => setCodes((await api.post<{ recovery_codes: string[] }>("/account/totp/confirm", { code })).recovery_codes));
  };
  return (
    <form onSubmit={submit} className="stack">
      <FormError error={start.error ?? confirm.error} />
      <p>Scan this with an authenticator app, then enter the 6-digit code it shows.</p>
      {setup ? (
        <>
          <QR text={setup.otpauth_url} />
          <div className="field">
            <span className="label">Or type this key into the app</span>
            <div className="secret"><span className="value long grow">{setup.secret}</span><CopyButton value={setup.secret} label="Copy key" /></div>
          </div>
        </>
      ) : !start.error && <span className="skeleton w3" />}
      <Field label="Code from your authenticator app">
        <input className="input code" value={code} onChange={(e) => setCode(e.target.value.replace(/\D/g, "").slice(0, 6))} inputMode="numeric" autoComplete="one-time-code" />
      </Field>
      <Button variant="primary" type="submit" busy={confirm.busy} disabled={code.length !== 6 || !setup}>Turn on two-step sign-in</Button>
    </form>
  );
}

export function FirstTotpSetup({ info, onDone, onCancel }: { info: ServerInfo; onDone: () => void; onCancel: () => void }) {
  return (
    <AuthCard info={info} title="Set up two-step sign-in" wide>
      <p className="muted">Your role can change who reaches every device, so it needs a second step at sign-in.</p>
      <TotpSetup onDone={onDone} doneLabel="Continue to the console" />
      <button type="button" className="link" onClick={onCancel}>Sign out</button>
    </AuthCard>
  );
}

/** Opened from an invitation link. The token is after the # so it is never sent in a request line or logged. */
export function AcceptInvitation({ info }: { info?: ServerInfo }) {
  // The name behind the token is only for reading. Links from before 0.16.0 have none.
  // Anybody can write one into a link, so nothing but a username is shown.
  const read = () => {
    const [token = "", username = ""] = window.location.hash.slice(1).split("/");
    return { token, name: /^[a-z0-9][a-z0-9._-]{1,62}$/.test(username) ? username : "" };
  };
  const [{ token, name }, setLink] = useState(read);
  useEffect(() => {
    // Another link opened in the same tab changes only what is after the #, which loads nothing.
    const renewed = () => setLink(read());
    window.addEventListener("hashchange", renewed);
    return () => window.removeEventListener("hashchange", renewed);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [done, setDone] = useState(false);
  const { busy, error, run } = useAction();
  const mismatch = again !== "" && again !== password;
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => {
      await api.post("/invitations/accept", { token, password });
      window.history.replaceState(null, "", "/invite");
      setDone(true);
    });
  };
  if (done) {
    return (
      <AuthCard info={info} title="Your account is ready">
        <p>Sign in with the username {name ? <strong>{name}</strong> : "you were given"} and the password you just chose.</p>
        <Button variant="primary" onClick={() => navigate("/")}>Go to sign in</Button>
      </AuthCard>
    );
  }
  if (token.length < 20) {
    return (
      <AuthCard info={info} title="This invitation link is not complete">
        <p>Open the full link you were sent, or ask for a new invitation.</p>
        <Button onClick={() => navigate("/")}>Go to sign in</Button>
      </AuthCard>
    );
  }
  return (
    <AuthCard info={info} title="Choose a password">
      <form onSubmit={submit}>
        {name && <p>You sign in here with the username <strong>{name}</strong>.</p>}
        {name && <input type="text" name="username" value={name} autoComplete="username" readOnly hidden />}
        <FormError error={error} />
        <Field label="New password" hint="At least 12 characters." error={error?.fields.password}>
          <input className="input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" minLength={12} autoFocus />
        </Field>
        <Field label="New password again" error={mismatch ? "The two passwords are not the same." : undefined}>
          <input className="input" type="password" value={again} onChange={(e) => setAgain(e.target.value)} autoComplete="new-password" aria-invalid={mismatch} />
        </Field>
        <Button variant="primary" type="submit" busy={busy} disabled={password.length < 12 || password !== again}>Set password</Button>
      </form>
    </AuthCard>
  );
}

/**
 * Opened from the link that `remvanta reset-owner` prints on the server, or from the one in an email. As with an invitation the token is after the #.
 * It is taken out of the address at once, so it does not stay in the browser's history.
 */
export function ResetOwner({ info, byEmail }: { info?: ServerInfo; byEmail?: boolean }) {
  const [token, setToken] = useState(() => window.location.hash.slice(1));
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [done, setDone] = useState(false);
  const { busy, error, run, clear } = useAction();
  const mismatch = again !== "" && again !== password;
  useEffect(() => {
    const take = () => {
      const given = window.location.hash.slice(1);
      if (!given) return;
      setToken(given);
      window.history.replaceState(null, "", byEmail ? "/new-password" : "/reset");
    };
    take();
    // A newer link opened in the same tab changes only what is after the #, which loads nothing.
    const renewed = () => { take(); clear(); };
    window.addEventListener("hashchange", renewed);
    return () => window.removeEventListener("hashchange", renewed);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => {
      await api.post(byEmail ? "/auth/reset" : "/owner-reset", { token, password });
      setDone(true);
    });
  };
  if (done) {
    return (
      <AuthCard info={info} title="Your password is set">
        <p>Sign in with your username and the new password.{byEmail ? "" : " Then you set up your second step."}</p>
        {/* A full load: whoever was signed in here before is signed out now. */}
        <Button variant="primary" onClick={() => window.location.assign("/")}>Go to sign in</Button>
      </AuthCard>
    );
  }
  if (token.length < 20) {
    return (
      <AuthCard info={info} title="This link is not complete">
        <p>{byEmail ? "Open the full link you were sent. For a new one, choose \"Forgot your password?\" on the sign-in page if it is there, or ask an owner or admin of this server." : "Open the full link that the server printed. For a new one, run the command again."}</p>
        <Button onClick={() => window.location.assign("/")}>Go to sign in</Button>
      </AuthCard>
    );
  }
  return (
    <AuthCard info={info} title="Set a new password">
      <form onSubmit={submit}>
        <p>{byEmail ? "This signs you out everywhere. Your second step stays as it is." : "This signs you out everywhere and removes your passkeys, authenticator and recovery codes. You set up a new second step next."}</p>
        <FormError error={error && !error.fields.password ? error : undefined} />
        <Field label="New password" hint="At least 12 characters." error={error?.fields.password}>
          <input className="input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" minLength={12} autoFocus />
        </Field>
        <Field label="New password again" error={mismatch ? "The two passwords are not the same." : undefined}>
          <input className="input" type="password" value={again} onChange={(e) => setAgain(e.target.value)} autoComplete="new-password" aria-invalid={mismatch} />
        </Field>
        <Button variant="primary" type="submit" busy={busy} disabled={password.length < 12 || password !== again}>Set password</Button>
      </form>
    </AuthCard>
  );
}
