import { useEffect, useRef, useState } from "react";
import { api, onStepUp } from "./api";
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

function Ask({ usesCode, onDone }: { usesCode: boolean; onDone: (ok: boolean) => void }) {
  const [recovery, setRecovery] = useState(false);
  const [value, setValue] = useState("");
  const { busy, error, run, clear } = useAction();
  const ready = !usesCode ? value.length > 0 : recovery ? value.trim().length >= 8 : value.length === 6;
  const submit = async () => {
    if (!ready) return;
    const body = !usesCode ? { password: value } : recovery ? { recovery_code: value.trim() } : { code: value };
    if (await run(async () => { await api.post("/auth/step-up", body); })) onDone(true);
  };
  return (
    <Dialog title="Confirm it is you" onClose={() => onDone(false)} onSubmit={() => void submit()} footer={
      <>
        <Button onClick={() => onDone(false)}>Cancel</Button>
        <Button variant="primary" type="submit" busy={busy} disabled={!ready}>Confirm</Button>
      </>
    }>
      <p>This change needs a fresh check that it is really you.</p>
      <FormError error={error} />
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
