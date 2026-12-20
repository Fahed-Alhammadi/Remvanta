import { useState } from "react";
import type { ApiError, Device } from "../api";
import { Check, Field, Segmented } from "../ui";

// The fields that say where a computer reached by RDP or VNC is and how to sign in to it.
// Used when one is added and when one is edited.

export interface GatewayValues {
  connection: "rdp" | "vnc";
  host: string;
  port: string;
  domain: string;
  security: "any" | "nla" | "tls" | "rdp";
  checkCertificate: boolean;
  /** keep: leave the stored sign-in alone (editing only). store: use the two fields. ask: store none. */
  signIn: "keep" | "store" | "ask";
  username: string;
  password: string;
}

export const defaultPort = (connection: string) => (connection === "vnc" ? "5900" : "3389");

export function gatewayValues(device?: Device): GatewayValues {
  const g = device?.gateway;
  return {
    connection: device?.connection === "vnc" ? "vnc" : "rdp", host: g?.host ?? "", port: g ? String(g.port) : "",
    domain: g?.domain ?? "", security: g?.security ?? "any", checkCertificate: g ? g.ignore_certificate === false : false,
    signIn: device ? "keep" : "store", username: "", password: "",
  };
}

/** The connection part of a request body. With before, only what changed is sent. */
export function gatewayBody(v: GatewayValues, before?: GatewayValues): Record<string, unknown> {
  const body: Record<string, unknown> = {};
  const port = Number(v.port || defaultPort(v.connection));
  if (!before || v.host.trim() !== before.host) body.host = v.host.trim();
  if (!before || port !== Number(before.port)) body.port = port;
  if (v.connection === "rdp") {
    if (!before || v.domain.trim() !== before.domain) body.domain = v.domain.trim();
    if (!before || v.security !== before.security) body.security = v.security;
    if (!before || v.checkCertificate !== before.checkCertificate) body.ignore_certificate = !v.checkCertificate;
  }
  return body;
}

export function portValid(v: GatewayValues): boolean {
  const n = Number(v.port || defaultPort(v.connection));
  return Number.isInteger(n) && n >= 1 && n <= 65535;
}

export function GatewayFields({ values: v, onChange, error, editing }:
  { values: GatewayValues; onChange: (v: GatewayValues) => void; error: ApiError | undefined; editing?: boolean }) {
  const set = (change: Partial<GatewayValues>) => onChange({ ...v, ...change });
  const rdp = v.connection === "rdp";
  const [more, setMore] = useState(v.domain !== "" || v.security !== "any" || v.checkCertificate);
  return (
    <>
      <div className="cap-grid address-grid">
        <Field label="Address" hint="A name or an IP address that your server can reach." error={error?.fields.host}>
          <input className="input" value={v.host} onChange={(e) => set({ host: e.target.value })} maxLength={253} required
            autoCapitalize="none" autoCorrect="off" spellCheck={false} placeholder="192.168.1.20" />
        </Field>
        <Field label="Port" error={!portValid(v) ? "A number from 1 to 65535." : error?.fields.port}>
          <input className="input num" value={v.port} onChange={(e) => set({ port: e.target.value.replace(/\D/g, "").slice(0, 5) })}
            inputMode="numeric" placeholder={defaultPort(v.connection)} />
        </Field>
      </div>

      <fieldset className="stack-sm fieldset">
        <legend className="label">Sign-in on that computer</legend>
        <div><Segmented label="Sign-in on that computer" value={v.signIn} onChange={(signIn) => set({ signIn })}
          options={[...(editing ? [["keep", "Keep as it is"] as ["keep", string]] : []), ["store", editing ? "Store a new one" : "Store it"], ["ask", "Ask each time"]]} /></div>
        {v.signIn === "store" && (
          <div className="cap-grid">
            <Field label={rdp ? "User name" : "User name (if it asks for one)"} error={error?.fields.username}>
              <input className="input" value={v.username} onChange={(e) => set({ username: e.target.value })} maxLength={256}
                autoComplete="off" autoCapitalize="none" autoCorrect="off" spellCheck={false} />
            </Field>
            <Field label="Password" error={error?.fields.password}>
              <input className="input" type="password" value={v.password} onChange={(e) => set({ password: e.target.value })} maxLength={1024} autoComplete="new-password" />
            </Field>
          </div>
        )}
        <p className="muted small">
          {v.signIn === "store" ? "It is kept sealed on your server and used only there. It is never shown again, and never sent to a browser."
            : v.signIn === "ask" ? "Nothing is stored. Each person types the user name and password when they connect."
            : "The sign-in stored on your server stays as it is."}
        </p>
      </fieldset>

      {rdp && (
        <>
          <Check label="More options" checked={more} onChange={setMore} />
          {more && (
            <>
              <div className="cap-grid">
                <Field label="Domain (optional)" error={error?.fields.domain}>
                  <input className="input" value={v.domain} onChange={(e) => set({ domain: e.target.value })} maxLength={128} autoCapitalize="none" spellCheck={false} />
                </Field>
                <Field label="Security" error={error?.fields.security}>
                  <select className="select" value={v.security} onChange={(e) => set({ security: e.target.value as GatewayValues["security"] })}>
                    <option value="any">Whatever the computer offers</option>
                    <option value="nla">NLA (Windows default)</option>
                    <option value="tls">TLS</option>
                    <option value="rdp">Old RDP encryption</option>
                  </select>
                </Field>
              </div>
              <Check label="Check the computer's certificate" checked={v.checkCertificate} onChange={(checkCertificate) => set({ checkCertificate })}
                hint="Off by default, because most Windows computers make their own certificate that nobody else can check. Turn it on when the computer has a certificate from a certificate authority, and use the name on it as the address." />
            </>
          )}
        </>
      )}
    </>
  );
}
