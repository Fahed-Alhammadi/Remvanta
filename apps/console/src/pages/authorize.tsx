import { useState } from "react";
import { api } from "../api";
import { Icon, Mark } from "../icons";
import { useLocation, useTitle } from "../router";
import { displayName, useSession } from "../session";
import { Button, FormError, useAction } from "../ui";

/**
 * Where a desktop app sends the browser so a person can sign the app in. The app waits on
 * this computer for the answer; nothing is sent anywhere else.
 */
export function AuthorizeApp() {
  useTitle("Sign in to the app");
  const { user, info, signOut } = useSession();
  const { search } = useLocation();
  const { busy, error, run } = useAction();
  const [state, setState] = useState<"ask" | "sent" | "cancelled">("ask");
  const params = new URLSearchParams(search);
  const appName = (params.get("app_name") ?? "").slice(0, 60);
  const allow = () => run(async () => {
    const answer = await api.post<{ redirect_to: string }>("/apps/authorize", {
      client_id: params.get("client_id") ?? "", redirect_uri: params.get("redirect_uri") ?? "", code_challenge: params.get("code_challenge") ?? "",
      code_challenge_method: params.get("code_challenge_method") ?? "", state: params.get("state") ?? "", ...(appName ? { app_name: appName } : {}),
    });
    setState("sent");
    window.location.assign(answer.redirect_to);
  });
  return (
    <main className="auth">
      <div className="panel auth-card">
        <div className="auth-brand"><Mark size={36} />Remvanta</div>
        {state === "ask" ? (
          <>
            <div>
              <h1>Sign in to the Remvanta app?</h1>
              <p className="muted">{info.organization}</p>
            </div>
            <p>{appName ? <>The Remvanta app on <strong>{appName}</strong></> : "The Remvanta app on this computer"} is asking to sign in as <strong>{displayName(user)}</strong>.</p>
            <div className="banner info"><Icon name="info" /><span>Allow this only if you just chose Sign in in the app yourself.</span></div>
            <FormError error={error} />
            <div className="row">
              <Button variant="primary" busy={busy} onClick={() => void allow()}>Allow</Button>
              <Button onClick={() => setState("cancelled")}>Cancel</Button>
            </div>
            <p className="auth-foot">Not {displayName(user)}? <button type="button" className="link" onClick={() => void signOut()}>Sign out</button></p>
          </>
        ) : state === "sent" ? (
          <div><h1>Going back to the app</h1><p className="muted">You can close this tab when the app says it is signed in.</p></div>
        ) : (
          <div><h1>Nothing was allowed</h1><p className="muted">The app was not signed in. You can close this tab.</p></div>
        )}
      </div>
    </main>
  );
}
