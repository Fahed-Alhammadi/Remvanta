// The keys and frames of a session's tunnel, the path through the server that the server
// cannot read. See "The tunnel" in docs/security/peer-binding.md. The apps' core has its own
// writing of the same rules (core/crates/protocol/src/tunnel.rs), and both are held to
// contracts/vectors/tunnel.json.

import {
  capabilityHash, fromBase64Url, publicKeyBytes, sameBytes, sha256, signedFields, u32, u64, uuidBytes, verifyDevice, type Bytes, type Grant,
} from "./protocol";

const text = new TextEncoder();
const ecdh = { name: "ECDH", namedCurve: "P-256" } as const;

/** The most content one frame carries. */
export const maxContent = 32_768;
/** The kind and the counter in front of the sealed data. */
const headerSize = 9;
const tagSize = 16;

export interface TunnelBinding {
  /** The host makes the offer, the controller the answer. */
  role: "offer" | "answer";
  grant: Grant;
  signerDeviceId: string;
  peerDeviceId: string;
  /** Which tunnel of the session this is, from 1. */
  n: number;
  signerKey: Uint8Array;
  /** The key of the offer that is answered. Empty in the offer. */
  peerKey: Uint8Array;
  signerNonce: Uint8Array;
  peerNonce: Uint8Array;
}

/** What one end signs to tie its key for a tunnel to the session. */
export async function tunnelBindingMessage(b: TunnelBinding): Promise<Bytes> {
  return signedFields([
    text.encode("remvanta/tunnel-binding/v1"),
    text.encode(b.role),
    uuidBytes(b.grant.sessionId),
    uuidBytes(b.signerDeviceId),
    uuidBytes(b.peerDeviceId),
    await capabilityHash(b.grant.capabilities),
    u64(b.grant.policyRevision),
    u64(b.grant.grantExpiry),
    u32(b.n),
    b.signerKey,
    b.peerKey,
    b.signerNonce,
    b.peerNonce,
  ]);
}

/** The payload of `tunnel.offer` and `tunnel.answer`. */
export interface TunnelDescription {
  n: number;
  key: string;
  binding: { v: number; device_id: string; nonce: string; signature: string };
}

/** The private halves that were not used yet. They are kept here so that no other code gets at them. */
const unused = new WeakMap<TunnelKey, CryptoKey>();

/** This side's key for one tunnel. The private half cannot be read, and is used up by `tunnelKeys`. */
export class TunnelKey {
  constructor(privateKey: CryptoKey, readonly publicKey: Bytes) {
    if (privateKey.extractable) throw new Error("a tunnel's private key must not be readable");
    unused.set(this, privateKey);
  }

  static async generate(): Promise<TunnelKey> {
    const pair = await crypto.subtle.generateKey(ecdh, false, ["deriveBits"]);
    return new TunnelKey(pair.privateKey, await publicKeyBytes(pair.publicKey));
  }
}

/** Everything one side needs to check the other side's offer or answer. */
export interface TunnelCheck {
  grant: Grant;
  /** The role of the sender: the host's offer or the controller's answer. */
  role: "offer" | "answer";
  ownDeviceId: string;
  peerDeviceId: string;
  /** The key pinned for the peer. */
  peerPublicKey: Bytes;
  ownNonce: Uint8Array;
  /** The nonce the peer sent in `rtc.hello`. */
  peerNonce: Uint8Array;
  /** Unix seconds now. */
  now: number;
  /**
   * The number of the last tunnel of this session that got its keys; 0 before the first. The
   * caller handles the offers of one session one after another: two at once would be held to the
   * same number, and both could pass.
   */
  lastN: number;
}

/** The two halves of a tunnel, one key for each direction. */
export interface TunnelKeys {
  send: Sealer;
  receive: Opener;
}

/**
 * Checks what the peer sent, and only then makes the keys with this side's own key, which must
 * be the one it sent or is about to send. It is the only way to a tunnel's keys. Any failure
 * means: stop, send nothing, end the session as "peer_unverified".
 */
export async function tunnelKeys(check: TunnelCheck, received: TunnelDescription, own: TunnelKey): Promise<TunnelKeys> {
  // Taken before the first wait, so that two calls at once cannot both have it.
  const privateKey = unused.get(own);
  unused.delete(own);
  if (!privateKey) throw new Error("the tunnel's key was used before");

  const { grant, role } = check;
  const { n, binding } = received;
  if (binding?.v !== 1) throw new Error("unknown binding version");
  if (!(check.now < grant.grantExpiry)) throw new Error("the grant has expired");
  const [host, controller] = role === "offer" ? [check.peerDeviceId, check.ownDeviceId] : [check.ownDeviceId, check.peerDeviceId];
  if (host !== grant.hostDeviceId || controller !== grant.controllerDeviceId || host === controller) {
    throw new Error("the grant does not name both devices");
  }
  if (binding.device_id !== check.peerDeviceId) throw new Error("the binding is from another device");
  // It is signed as 4 bytes: a larger number would be cut to another one.
  if (!Number.isInteger(n) || n > 0xffffffff || !(n > check.lastN)) throw new Error("the tunnel's number was used before, or is none");
  const signerNonce = fromBase64Url(binding.nonce);
  if (signerNonce.length !== 32 || !sameBytes(signerNonce, check.peerNonce)) throw new Error("the nonce is not the one from rtc.hello");
  const peerKey = fromBase64Url(received.key);
  const peerPoint = await importPoint(peerKey);

  const none = new Uint8Array(0);
  const theirs = await tunnelBindingMessage({
    role, grant, signerDeviceId: check.peerDeviceId, peerDeviceId: check.ownDeviceId, n,
    signerKey: peerKey, peerKey: role === "answer" ? own.publicKey : none, signerNonce, peerNonce: check.ownNonce,
  });
  if (!(await verifyDevice(check.peerPublicKey, theirs, binding.signature))) throw new Error("the signature does not verify");

  const ours = await tunnelBindingMessage({
    role: role === "offer" ? "answer" : "offer", grant, signerDeviceId: check.ownDeviceId, peerDeviceId: check.peerDeviceId, n,
    signerKey: own.publicKey, peerKey: role === "offer" ? peerKey : none, signerNonce: check.ownNonce, peerNonce: signerNonce,
  });
  const [offer, answer] = role === "offer" ? [theirs, ours] : [ours, theirs];
  const salt = await sha256(new Uint8Array([...offer, ...answer]));
  const secret = new Uint8Array(await crypto.subtle.deriveBits({ name: "ECDH", public: peerPoint }, privateKey, 256));
  const base = await crypto.subtle.importKey("raw", secret, "HKDF", false, ["deriveKey"]);
  secret.fill(0);
  const derive = (end: "host" | "controller", usage: "encrypt" | "decrypt") => crypto.subtle.deriveKey(
    { name: "HKDF", hash: "SHA-256", salt, info: text.encode(`remvanta/tunnel/v1 ${end}`) }, base, { name: "AES-GCM", length: 256 }, false, [usage],
  );
  const [mine, others] = role === "offer" ? (["controller", "host"] as const) : (["host", "controller"] as const);
  return { send: new Sealer(await derive(mine, "encrypt")), receive: new Opener(await derive(others, "decrypt")) };
}

/** The peer's key: exactly 65 bytes, uncompressed, and a point on the curve. */
async function importPoint(raw: Bytes): Promise<CryptoKey> {
  const refused = "the key is not a 65-byte point on the curve";
  if (raw.length !== 65 || raw[0] !== 4) throw new Error(refused);
  try {
    return await crypto.subtle.importKey("raw", raw, ecdh, false, []);
  } catch {
    throw new Error(refused);
  }
}

/** The first bytes of a frame, which are also the data the seal covers unencrypted. */
function header(kind: number, counter: number): Bytes {
  const out = new Uint8Array(headerSize);
  out[0] = kind;
  out.set(u64(counter), 1);
  return out;
}

function algorithm(head: Bytes) {
  const iv = new Uint8Array(12);
  iv.set(head.subarray(1), 4);
  return { name: "AES-GCM", iv, additionalData: head };
}

const known = (kind: number) => Number.isInteger(kind) && kind >= 1 && kind <= 6;

/** Seals what this side sends. Only `tunnelKeys` makes one: a second one for the same key would use its counters twice. */
export class Sealer {
  private next = 0;
  private last: Promise<unknown> = Promise.resolve();

  constructor(private readonly key: CryptoKey) {}

  /**
   * One frame. The counter and the content are those of the moment of the call, and results come
   * in the order of the calls. What is refused here uses up no counter, so the tunnel goes on.
   */
  seal(kind: number, data: Bytes): Promise<Bytes> {
    let why = "";
    if (!known(kind)) why = "unknown kind of frame";
    else if (data.length > maxContent) why = "too much for one frame";
    else if (this.next > Number.MAX_SAFE_INTEGER) why = "the tunnel has no counters left";
    if (why) return this.last.then(() => { throw new Error(why); });
    const head = header(kind, this.next++);
    const sealing = crypto.subtle.encrypt(algorithm(head), this.key, data);
    const frame = inOrder(this.last, sealing).then((sealed) => {
      const out = new Uint8Array(headerSize + sealed.byteLength);
      out.set(head);
      out.set(new Uint8Array(sealed), headerSize);
      return out;
    });
    this.last = frame;
    return frame;
  }
}

/** Opens what the other side sends. Only `tunnelKeys` makes one. */
export class Opener {
  private next = 0;
  private last: Promise<unknown> = Promise.resolve();

  constructor(private readonly key: CryptoKey) {}

  /**
   * The kind and content of the next frame, in the order of the calls. Anything but exactly the
   * next one is refused, and with it every call that waits behind it or comes later: the caller
   * ends the tunnel.
   */
  open(frame: Bytes): Promise<{ kind: number; data: Bytes }> {
    const kind = frame[0] ?? 0;
    const opened = inOrder(this.last, this.decrypt(frame)).then((data) => ({ kind, data: new Uint8Array(data) }));
    // A refused frame stays the last one, so everything after it is refused too.
    this.last = opened;
    return opened;
  }

  /** Runs without a wait up to the call of the browser, which copies the frame at once. */
  private async decrypt(frame: Bytes): Promise<ArrayBuffer> {
    if (this.next > Number.MAX_SAFE_INTEGER) throw new Error("the tunnel has no counters left");
    if (frame.length < headerSize + tagSize || frame.length > headerSize + maxContent + tagSize) throw new Error("a frame of a wrong size");
    const kind = frame[0]!;
    if (!known(kind)) throw new Error("unknown kind of frame");
    const head = header(kind, this.next);
    if (!sameBytes(head, frame.subarray(0, headerSize))) throw new Error("not the next frame");
    this.next++;
    return crypto.subtle.decrypt(algorithm(head), this.key, frame.subarray(headerSize));
  }
}

/** The result of `work` once everything before it has come, or the failure of what came before. */
function inOrder<T>(before: Promise<unknown>, work: Promise<T>): Promise<T> {
  // Its failure is told through the result: when an earlier one failed, nobody waits for this.
  work.catch(() => {});
  return before.then(() => work);
}
