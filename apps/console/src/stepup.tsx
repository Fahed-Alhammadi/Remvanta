import { useEffect, useRef, useState } from "react";
import { ApiError, api, onStepUp, request } from "./api";
import type { PasskeyOptions } from "./api";
import { getPasskey, passkeysAvailable } from "./passkey";
import { useSession } from "./session";
import { Button, Dialog, Field, FormError, useAction } from "./ui";

/**
 * Asks the person to prove again who they are, when the server wants that before a change
 * that is hard to undo. The change that was waiting is then sent again by the client.
 */
export function StepUp() {
  const { user } = useSession();
  const [open, setOpen] = useState(false);
  const waiting = useRef<((ok: boolean) => void)[]>([]);
  useEffect(() => {
    onStepUp(() => new Promise<boolean>((resolve) => { waiting.current.push(resolve); setOpen(true); }));
    return () => onStepUp(async () => false);
  }, []);
  const finish = (ok: boolean) => {
    setOpen(false);
    for (const resolve of waiting.current.splice(0)) resolve(ok);
  };
  return open ? <Ask usesCode={user.mfa_enabled} onDone={finish} /> : null;
}

/** How long the question waits for the server to say whether there is a passkey. */
const PASSKEY_WAIT = 3000;

/**
 * What the server needs to check one of this person's passkeys, or null: there is none, or this browser cannot use one here.
 * Sent as a repeated request, so that a refusal can never open this same question again.
 */
async function passkeyStart(): Promise<PasskeyOptions | null> {
  if (!passkeysAvailable()) return null;
  const late = new Promise<null>((resolve) => { window.setTimeout(() => resolve(null), PASSKEY_WAIT); });
  return Promise.race([request<PasskeyOptions>("POST", "/auth/step-up/passkey/options", {}, {}, fetch, true).catch(() => null), late]);
}

function Ask({ usesCode, onDone }: { usesCode: boolean; onDone: (ok: boolean) => void }) {
  // Fetched before the click: Safari opens a passkey only straight from one, with no request in between.
  const [start, setStart] = useState<PasskeyOptions | null>();
  const [touching, setTouching] = useState(false);
  const [recovery, setRecovery] = useState(false);
  const [value, setValue] = useState("");
  const { busy, error, run, clear } = useAction();
  useEffect(() => {
    let gone = false;
    void passkeyStart().then((s) => { if (!gone) setStart(s); });
    return () => { gone = true; };
  }, []);
  const ready = !usesCode ? value.length > 0 : recovery ? value.trim().length >= 8 : value.length === 6;
  const submit = async () => {
    if (!ready || busy) return;
    const body = !usesCode ? { password: value } : recovery ? { recovery_code: value.trim() } : { code: value };
    if (await run(async () => { await api.post("/auth/step-up", body); })) onDone(true);
  };
  const touch = async (s: PasskeyOptions) => {
    setTouching(true);
    const ok = await run(async () => {
      const credential = await getPasskey(s.options);
      try {
        await api.post("/auth/step-up/passkey", { ceremony_id: s.ceremony_id, credential });
      } catch (e) {
        if (e instanceof ApiError && e.fields.ceremony_id) throw new ApiError(e.status, e.code, "That took too long. Try again.");
        throw e;
      }
    });
    if (ok) return onDone(true);
    // Each start is good for one try.
    setStart(await passkeyStart());
    setTouching(false);
  };
  // Nothing for a moment, so that the window opens complete and with the focus in the right place.
  if (start === undefined) return null;
  return (
    <Dialog title="Confirm it is you" onClose={() => onDone(false)} onSubmit={() => void submit()} footer={
      <>
        <Button onClick={() => onDone(false)}>Cancel</Button>
        <Button variant={start ? "secondary" : "primary"} type="submit" busy={busy && !touching} disabled={!ready || busy || touching}>Confirm</Button>
      </>
    }>
      <p>This change needs a fresh check that it is really you.</p>
      <FormError error={error} />
      {start && (
        <>
          <Button variant="primary" icon="lock" busy={touching} disabled={busy} data-autofocus onClick={() => void touch(start)}>Use a passkey</Button>
          <p className="muted">{!usesCode ? "Or enter your password" : recovery ? "Or enter a recovery code" : "Or enter a code from your authenticator app"}</p>
        </>
      )}
      {!usesCode ? (
        <Field label="Your password">
          <input className="input" type="password" value={value} onChange={(e) => setValue(e.target.value)} autoComplete="current-password" />
        </Field>
      ) : recovery ? (
        <Field label="Recovery code" hint="Each recovery code works once.">
          <input className="input" value={value} onChange={(e) => setValue(e.target.value)} autoComplete="off" autoCapitalize="characters" spellCheck={false} />
        </Field>
      ) : (
        <Field label="Code from your authenticator app">
          <input className="input code" value={value} onChange={(e) => setValue(e.target.value.replace(/\D/g, "").slice(0, 6))} inputMode="numeric" autoComplete="one-time-code" />
        </Field>
      )}
      {usesCode && (
        <div>
          <button type="button" className="link" onClick={() => { setRecovery(!recovery); setValue(""); clear(); }}>
            {recovery ? "Use an authenticator code" : "Use a recovery code"}
          </button>
        </div>
      )}
    </Dialog>
  );
}
