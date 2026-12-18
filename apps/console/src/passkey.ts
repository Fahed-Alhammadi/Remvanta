// Passkeys: turns the server's JSON into what the browser's WebAuthn calls take, and back.
import { ApiError } from "./api";

/** Browsers offer passkeys only on HTTPS and on localhost. */
export function passkeysAvailable(): boolean {
  return window.isSecureContext && typeof window.PublicKeyCredential === "function" && !!navigator.credentials;
}

export function toBytes(text: string): Uint8Array<ArrayBuffer> {
  const raw = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
  const out = new Uint8Array(new ArrayBuffer(raw.length));
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

export function toText(data: ArrayBuffer | null | undefined): string | undefined {
  if (!data) return undefined;
  let raw = "";
  for (const b of new Uint8Array(data)) raw += String.fromCharCode(b);
  return btoa(raw).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

type Json = Record<string, unknown>;
const ids = (list: unknown) => (Array.isArray(list) ? list.map((c: Json) => ({ ...c, id: toBytes(c.id as string) })) : undefined);

function refused(e: unknown): ApiError {
  // The person closed the browser's sheet, or the device has nothing to offer.
  if (e instanceof DOMException && (e.name === "NotAllowedError" || e.name === "AbortError")) {
    return new ApiError(0, "PASSKEY_CANCELLED", "No passkey was used. Try again when you are ready.");
  }
  if (e instanceof DOMException && e.name === "InvalidStateError") {
    return new ApiError(0, "PASSKEY_EXISTS", "This device already holds a passkey for your account.");
  }
  return new ApiError(0, "PASSKEY_FAILED", "The browser could not use a passkey here.");
}

/** Asks the browser to make a passkey. Returns the JSON the server expects. */
export async function createPasskey(options: Json): Promise<Json> {
  const user = options.user as Json;
  const publicKey = { ...options, challenge: toBytes(options.challenge as string), user: { ...user, id: toBytes(user.id as string) }, excludeCredentials: ids(options.excludeCredentials) };
  let made: PublicKeyCredential | null;
  try {
    made = (await navigator.credentials.create({ publicKey: publicKey as unknown as PublicKeyCredentialCreationOptions })) as PublicKeyCredential | null;
  } catch (e) {
    throw refused(e);
  }
  if (!made) throw refused(undefined);
  const response = made.response as AuthenticatorAttestationResponse;
  return {
    id: made.id, rawId: toText(made.rawId), type: made.type, clientExtensionResults: made.getClientExtensionResults(),
    response: { clientDataJSON: toText(response.clientDataJSON), attestationObject: toText(response.attestationObject), transports: response.getTransports?.() ?? [] },
  };
}

/** Asks the browser for a passkey to sign in with. Returns the JSON the server expects. */
export async function getPasskey(options: Json): Promise<Json> {
  const publicKey = { ...options, challenge: toBytes(options.challenge as string), allowCredentials: ids(options.allowCredentials) };
  let got: PublicKeyCredential | null;
  try {
    got = (await navigator.credentials.get({ publicKey: publicKey as unknown as PublicKeyCredentialRequestOptions })) as PublicKeyCredential | null;
  } catch (e) {
    throw refused(e);
  }
  if (!got) throw refused(undefined);
  const response = got.response as AuthenticatorAssertionResponse;
  return {
    id: got.id, rawId: toText(got.rawId), type: got.type, clientExtensionResults: got.getClientExtensionResults(),
    response: {
      clientDataJSON: toText(response.clientDataJSON), authenticatorData: toText(response.authenticatorData),
      signature: toText(response.signature), userHandle: toText(response.userHandle),
    },
  };
}
