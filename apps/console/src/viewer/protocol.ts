// The signed messages of a session, as a browser makes and checks them. This is the third
// writing of the same rules (the server in Go, the apps' core in Rust); all three are held
// to contracts/vectors/signed-messages.json. See docs/security/peer-binding.md.

export type Bytes = Uint8Array<ArrayBuffer>;

const text = new TextEncoder();

export function fromBase64Url(value: string): Bytes {
  const padded = value.replace(/-/g, "+").replace(/_/g, "/").padEnd(Math.ceil(value.length / 4) * 4, "=");
  const raw = atob(padded);
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

export function toBase64Url(bytes: Uint8Array): string {
  let raw = "";
  for (const b of bytes) raw += String.fromCharCode(b);
  return btoa(raw).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function fromHex(hex: string): Bytes {
  if (hex.length % 2 !== 0 || /[^0-9a-fA-F]/.test(hex)) throw new Error("not hex");
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

export function toHex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

export function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a[i]! ^ b[i]!;
  return diff === 0;
}

/** A UUID as its 16 bytes. */
export function uuidBytes(id: string): Bytes {
  const hex = id.replace(/-/g, "");
  if (hex.length !== 32) throw new Error("not a UUID");
  return fromHex(hex);
}

export function u32(value: number): Bytes {
  const out = new Uint8Array(4);
  new DataView(out.buffer).setUint32(0, value);
  return out;
}

export function u64(value: number): Bytes {
  const out = new Uint8Array(8);
  new DataView(out.buffer).setBigUint64(0, BigInt(value));
  return out;
}

/** Each field goes in with its length in front, so no two lists of fields give the same bytes. */
export function signedFields(fields: Uint8Array[]): Bytes {
  const out = new Uint8Array(fields.reduce((n, f) => n + 4 + f.length, 0));
  let at = 0;
  for (const field of fields) {
    out.set(u32(field.length), at);
    out.set(field, at + 4);
    at += 4 + field.length;
  }
  return out;
}

export async function sha256(bytes: Bytes): Promise<Bytes> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
}

export async function capabilityHash(capabilities: string[]): Promise<Bytes> {
  return sha256(text.encode([...capabilities].sort().join("\n")));
}

export function deviceAuthMessage(deviceId: string, nonce: Uint8Array): Bytes {
  return signedFields([text.encode("remvanta/device-auth/v1"), uuidBytes(deviceId), nonce]);
}

export interface Grant {
  sessionId: string;
  hostDeviceId: string;
  controllerDeviceId: string;
  capabilities: string[];
  policyRevision: number;
  /** Unix seconds. */
  grantExpiry: number;
}

export async function grantMessage(grant: Grant): Promise<Bytes> {
  return signedFields([
    text.encode("remvanta/session-authorization/v1"),
    uuidBytes(grant.sessionId),
    uuidBytes(grant.hostDeviceId),
    uuidBytes(grant.controllerDeviceId),
    await capabilityHash(grant.capabilities),
    u64(grant.policyRevision),
    u64(grant.grantExpiry),
  ]);
}

/** The server's signed word on who asked for a session. A host checks it; the browser only shows it. */
export interface UserStatement {
  sessionId: string;
  userId: string;
  role: string;
  /** Unix seconds; 0 when the person never proved a second step. */
  verifiedAt: number;
}

export function userStatementMessage(s: UserStatement): Bytes {
  return signedFields([text.encode("remvanta/user/v1"), uuidBytes(s.sessionId), uuidBytes(s.userId), text.encode(s.role), u64(s.verifiedAt)]);
}

export interface Binding {
  role: "offer" | "answer";
  grant: Grant;
  signerDeviceId: string;
  peerDeviceId: string;
  /** SHA-256 fingerprint of the signer's DTLS certificate, 32 bytes. */
  fingerprint: Uint8Array;
  signerNonce: Uint8Array;
  peerNonce: Uint8Array;
}

export async function bindingMessage(b: Binding): Promise<Bytes> {
  return signedFields([
    text.encode("remvanta/peer-binding/v1"),
    text.encode(b.role),
    uuidBytes(b.grant.sessionId),
    uuidBytes(b.signerDeviceId),
    uuidBytes(b.peerDeviceId),
    await capabilityHash(b.grant.capabilities),
    u64(b.grant.policyRevision),
    u64(b.grant.grantExpiry),
    b.fingerprint,
    b.signerNonce,
    b.peerNonce,
  ]);
}

/** The one SHA-256 certificate fingerprint of a session description. More than one, or none, is refused. */
export function sdpFingerprint(sdp: string): Bytes {
  let found: Bytes | undefined;
  for (const line of sdp.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed.startsWith("a=fingerprint:")) continue;
    const value = trimmed.slice("a=fingerprint:".length);
    const space = value.indexOf(" ");
    if (space < 0 || value.slice(0, space).toLowerCase() !== "sha-256") throw new Error("fingerprint");
    const bytes = fromHex(value.slice(space + 1).trim().replace(/:/g, ""));
    if (bytes.length !== 32) throw new Error("fingerprint");
    if (found && !sameBytes(found, bytes)) throw new Error("fingerprint");
    found = bytes;
  }
  if (!found) throw new Error("fingerprint");
  return found;
}

/** The code two people compare: 20 letters and digits from the SHA-256 of a device's public key. */
export async function verificationCode(publicKey: Bytes): Promise<string> {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  const sum = await sha256(publicKey);
  let bits = 0;
  let have = 0;
  let out = "";
  let count = 0;
  for (const byte of sum.subarray(0, 13)) {
    bits = ((bits << 8) | byte) & 0xffff;
    have += 8;
    while (have >= 5 && count < 20) {
      have -= 5;
      if (count > 0 && count % 4 === 0) out += "-";
      out += alphabet[(bits >> have) & 31];
      count++;
    }
  }
  return out;
}

const p256 = { name: "ECDSA", namedCurve: "P-256" } as const;
const p256Sign = { name: "ECDSA", hash: "SHA-256" } as const;

/** A new device key. The private half cannot be read out of the browser, only used. */
export function newDeviceKey(): Promise<CryptoKeyPair> {
  return crypto.subtle.generateKey(p256, false, ["sign", "verify"]);
}

/** A public key as the 65 bytes the server and the apps use. */
export async function publicKeyBytes(key: CryptoKey): Promise<Bytes> {
  return new Uint8Array(await crypto.subtle.exportKey("raw", key));
}

/** Signs with the device key. The signature is r then s, 64 bytes, as the others write it. */
export async function sign(key: CryptoKey, message: Bytes): Promise<string> {
  return toBase64Url(new Uint8Array(await crypto.subtle.sign(p256Sign, key, message)));
}

export async function verifyDevice(publicKey: Bytes, message: Bytes, signature: string): Promise<boolean> {
  try {
    if (publicKey.length !== 65 || publicKey[0] !== 4) return false;
    const key = await crypto.subtle.importKey("raw", publicKey, p256, false, ["verify"]);
    return await crypto.subtle.verify(p256Sign, key, fromBase64Url(signature), message);
  } catch {
    return false;
  }
}

/** Checks the server's Ed25519 signature on a grant. */
export async function verifyServer(signingKey: string, message: Bytes, signature: string): Promise<boolean> {
  try {
    const key = await crypto.subtle.importKey("raw", fromBase64Url(signingKey), { name: "Ed25519" }, false, ["verify"]);
    return await crypto.subtle.verify({ name: "Ed25519" }, key, fromBase64Url(signature), message);
  } catch {
    return false;
  }
}

export function randomBytes(length: number): Bytes {
  return crypto.getRandomValues(new Uint8Array(length));
}
