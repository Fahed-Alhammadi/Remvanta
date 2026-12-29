import { readFileSync } from "node:fs";
import { beforeAll, describe, expect, it } from "vitest";
import { fromBase64Url, fromHex, newDeviceKey, publicKeyBytes, sign, toBase64Url, toHex, verifyDevice, type Bytes, type Grant } from "./protocol";
import {
  maxContent, Sealer, tunnelBindingMessage, TunnelKey, tunnelKeys, type TunnelBinding, type TunnelCheck, type TunnelDescription,
} from "./tunnel-crypto";

// The same vectors the apps' core (Rust) and the server's tests (Go) are held to.
const vectors = JSON.parse(readFileSync(new URL("../../../../contracts/vectors/tunnel.json", import.meta.url), "utf8"));
const uuid = (hex: string) => hex.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, "$1-$2-$3-$4-$5");

type Name = "host" | "controller";
const other = (name: Name): Name => (name === "host" ? "controller" : "host");
const names: Name[] = ["host", "controller"];
const deviceId = (name: Name) => uuid(vectors[name].device_id_hex);
const devicePublic = (name: Name) => fromBase64Url(vectors[name].device_public_key_base64url);
const nonce = (name: Name) => fromHex(vectors[name].nonce_hex);
const tunnelPublic = (name: Name) => fromBase64Url(vectors[name].tunnel_public_key_base64url);
const n: number = vectors.n;

const grant: Grant = {
  sessionId: uuid(vectors.session_id_hex), hostDeviceId: deviceId("host"), controllerDeviceId: deviceId("controller"),
  capabilities: vectors.capabilities, policyRevision: vectors.policy_revision, grantExpiry: vectors.grant_expiry_unix,
};

/** A private key of the vectors, as the browser takes it. */
function privateKey(hex: string, publicKey: Bytes, algorithm: "ECDSA" | "ECDH"): Promise<CryptoKey> {
  const jwk = {
    kty: "EC", crv: "P-256", d: toBase64Url(fromHex(hex)), x: toBase64Url(publicKey.subarray(1, 33)), y: toBase64Url(publicKey.subarray(33)),
  };
  return crypto.subtle.importKey("jwk", jwk, { name: algorithm, namedCurve: "P-256" }, false, algorithm === "ECDSA" ? ["sign"] : ["deriveBits"]);
}

const tunnelKey = async (name: Name) =>
  new TunnelKey(await privateKey(vectors[name].tunnel_private_key_hex, tunnelPublic(name), "ECDH"), tunnelPublic(name));

function binding(signer: Name, change: Partial<TunnelBinding> = {}): TunnelBinding {
  const peer = other(signer);
  return {
    role: signer === "host" ? "offer" : "answer", grant, signerDeviceId: deviceId(signer), peerDeviceId: deviceId(peer), n,
    signerKey: tunnelPublic(signer), peerKey: signer === "host" ? new Uint8Array(0) : tunnelPublic("host"),
    signerNonce: nonce(signer), peerNonce: nonce(peer), ...change,
  };
}

/** What an end sends, with the signature of the vectors. */
function sent(name: Name, change: Partial<TunnelDescription> = {}): TunnelDescription {
  return {
    n, key: vectors[name].tunnel_public_key_base64url,
    binding: { v: 1, device_id: deviceId(name), nonce: toBase64Url(nonce(name)), signature: vectors[name].signature_base64url }, ...change,
  };
}

/** The same, signed now, for a description the vectors do not have. */
async function signedNow(name: Name, key: Uint8Array, change: Partial<TunnelBinding> = {}): Promise<TunnelDescription> {
  const device = await privateKey(vectors[name].device_private_key_hex, devicePublic(name), "ECDSA");
  const signature = await sign(device, await tunnelBindingMessage(binding(name, { signerKey: key, ...change })));
  return sent(name, { key: toBase64Url(key), binding: { ...sent(name).binding, signature } });
}

/** How `own` checks what the other end sent. */
function check(own: Name, change: Partial<TunnelCheck> = {}): TunnelCheck {
  const peer = other(own);
  return {
    grant, role: peer === "host" ? "offer" : "answer", ownDeviceId: deviceId(own), peerDeviceId: deviceId(peer), peerPublicKey: devicePublic(peer),
    ownNonce: nonce(own), peerNonce: nonce(peer), now: 1_700_000_000, lastN: n - 1, ...change,
  };
}

const keys = async (own: Name) => tunnelKeys(check(own), sent(other(own)), await tunnelKey(own));
const bytes = (length: number, value = 0) => new Uint8Array(length).fill(value);

describe("the tunnel's keys and frames match the shared vectors", () => {
  it.each(names)("builds the message the %s signs, and the vector's signature verifies", async (name) => {
    const message = await tunnelBindingMessage(binding(name));
    expect(toHex(message)).toBe(vectors[name].message_hex);
    expect(await verifyDevice(devicePublic(name), message, vectors[name].signature_base64url)).toBe(true);
  });

  it.each(names)("derives the keys of the %s, and seals and opens the vector's frames", async (name) => {
    const { send } = await keys(name);
    const { receive } = await keys(other(name));
    // The same content gives the same frame only with the same key.
    const vectorKey = await crypto.subtle.importKey("raw", fromHex(vectors[name].key_hex), "AES-GCM", false, ["encrypt"]);
    const withVectorKey = new Sealer(vectorKey);
    expect(vectors[name].frames.length).toBe(2);
    for (const f of vectors[name].frames) {
      expect(toHex(await withVectorKey.seal(f.kind, fromHex(f.data_hex)))).toBe(f.frame_hex);
      expect(toHex(await send.seal(f.kind, fromHex(f.data_hex)))).toBe(f.frame_hex);
      const opened = await receive.open(fromHex(f.frame_hex));
      expect([opened.kind, toHex(opened.data)]).toEqual([f.kind, f.data_hex]);
    }
  });
});

describe("a browser's own key for a tunnel", () => {
  it("is new each time, cannot be read out, and is used once", async () => {
    const own = await TunnelKey.generate();
    expect(own.publicKey.length).toBe(65);
    expect(toHex(own.publicKey)).not.toBe(toHex((await TunnelKey.generate()).publicKey));
    expect(Object.values(own)).toEqual([own.publicKey]);
    const page = await tunnelKeys(check("controller"), sent("host"), own);
    await expect(tunnelKeys(check("controller"), sent("host"), own)).rejects.toThrow("used");

    const answer = await signedNow("controller", own.publicKey);
    const host = await tunnelKeys(check("host"), answer, await tunnelKey("host"));
    for (const data of [bytes(0), bytes(1, 7), bytes(maxContent, 7)]) {
      const frame = await host.send.seal(5, data);
      expect(frame.length).toBe(data.length + 25);
      expect(toHex((await page.receive.open(frame)).data)).toBe(toHex(data));
      expect(toHex((await host.receive.open(await page.send.seal(1, data))).data)).toBe(toHex(data));
    }
  });

  it("refuses a private key that could be read out", async () => {
    const pair = await crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, ["deriveBits"]);
    expect(() => new TunnelKey(pair.privateKey, tunnelPublic("host"))).toThrow();
  });
});

describe("there are no keys without the check", () => {
  const refused = async (own: Name, change: Partial<TunnelCheck>, received: TunnelDescription, why: string) =>
    expect(tunnelKeys(check(own, change), received, await tunnelKey(own))).rejects.toThrow(why);

  it.each(names)("refuses what was not signed for this tunnel, at the %s", async (own) => {
    const good = sent(other(own));
    const signature = "signature";
    await refused(own, { peerPublicKey: await publicKeyBytes((await newDeviceKey()).publicKey) }, good, signature);
    await refused(own, { grant: { ...grant, sessionId: deviceId("host") } }, good, signature);
    await refused(own, { grant: { ...grant, capabilities: [...grant.capabilities, "files"] } }, good, signature);
    await refused(own, { grant: { ...grant, policyRevision: 8 } }, good, signature);
    await refused(own, { grant: { ...grant, grantExpiry: grant.grantExpiry + 1 } }, good, signature);
    await refused(own, { ownNonce: bytes(32, 9) }, good, signature);
    await refused(own, {}, { ...good, n: n + 1 }, signature);
    await refused(own, {}, { ...good, binding: { ...good.binding, signature: "" } }, signature);
    // A key the server put in place of the peer's.
    await refused(own, {}, { ...good, key: toBase64Url((await TunnelKey.generate()).publicKey) }, signature);
  });

  it.each(names)("refuses another version, sender, nonce, number or role, and an expired grant, at the %s", async (own) => {
    const good = sent(other(own));
    await refused(own, {}, { ...good, binding: { ...good.binding, v: 2 } }, "version");
    await refused(own, {}, { ...good, binding: { ...good.binding, device_id: deviceId(own) } }, "another device");
    await refused(own, { peerNonce: bytes(32, 9) }, good, "nonce");
    await refused(own, { now: grant.grantExpiry }, good, "expired");
    for (const lastN of [n, n + 1]) await refused(own, { lastN }, good, "number");
    for (const wrong of [0, -1, 1.5, 2 ** 32 + n, NaN, "258"]) await refused(own, { lastN: 0 }, { ...good, n: wrong as number }, "number");
    await refused(own, { role: own === "host" ? "offer" : "answer" }, good, "both devices");
    await refused(own, { ownDeviceId: uuid(vectors.session_id_hex) }, good, "both devices");
    await expect(tunnelKeys(check(own), {} as TunnelDescription, await tunnelKey(own))).rejects.toThrow();
  });

  it("refuses an answer to an earlier offer", async () => {
    await expect(tunnelKeys(check("host"), sent("controller"), await TunnelKey.generate())).rejects.toThrow("signature");
  });

  it("refuses a key that is not a whole point on the curve, also when the peer signed it", async () => {
    const good = tunnelPublic("host");
    const changed = (at: number, value: number) => { const key = good.slice(); key[at] = value; return key; };
    const odd = good[64]! & 1;
    const wrong = [changed(40, good[40]! ^ 0xff), changed(0, 2 + odd).slice(0, 33), changed(0, 6 + odd), good.slice(0, 64), new Uint8Array([...good, 0]), bytes(1), bytes(0)];
    await expect(tunnelKeys(check("controller"), await signedNow("host", good), await tunnelKey("controller"))).resolves.toBeDefined();
    for (const key of wrong) await refused("controller", {}, await signedNow("host", key), "point");
  });
});

describe("frames", () => {
  let frames: Bytes[];
  let next: Bytes;
  beforeAll(async () => {
    const { send } = await keys("host");
    frames = await Promise.all([0, 1, 2, 3].map((i) => send.seal(1, bytes(20, i))));
    next = frames[2]!;
  });
  const opener = async () => {
    const { receive } = await keys("controller");
    for (const i of [0, 1]) expect((await receive.open(frames[i]!)).data).toEqual(bytes(20, i));
    return receive;
  };

  it("opens nothing more after any wrong frame", async () => {
    const wrong: [string, Bytes][] = [
      ["the first again", frames[0]!], ["the last again", frames[1]!], ["one skipped", frames[3]!],
      ["one byte more", new Uint8Array([...next, 0])], ["another kind", new Uint8Array([2, ...next.slice(1)])],
      ["too much content", new Uint8Array([...next.slice(0, 9), ...bytes(maxContent + 17)])],
    ];
    for (let i = 0; i < next.length; i++) {
      const changed = next.slice();
      changed[i]! ^= 1;
      wrong.push([`byte ${i} changed`, changed], [`cut to ${i} bytes`, next.slice(0, i)]);
    }
    for (const [name, frame] of wrong) {
      const receive = await opener();
      await expect(receive.open(frame), name).rejects.toThrow();
      await expect(receive.open(next), `after ${name}`).rejects.toThrow();
    }
  });

  it("refuses a frame of the other direction", async () => {
    const { send, receive } = await keys("host");
    await expect(receive.open(await send.seal(1, bytes(3)))).rejects.toThrow();
  });

  it("closes for all that wait behind a wrong frame, and not for those before it", async () => {
    for (const wrong of [frames[0]!, new Uint8Array([...next.slice(0, -1), next.at(-1)! ^ 1])]) {
      const { receive } = await keys("controller");
      const results = await Promise.allSettled([frames[0]!, frames[1]!, wrong, next, frames[3]!].map((f) => receive.open(f)));
      expect(results.map((r) => r.status)).toEqual(["fulfilled", "fulfilled", "rejected", "rejected", "rejected"]);
    }
  });

  it("gives results in the order of the calls, with the content of the moment of the call", async () => {
    const { send } = await keys("host");
    const { receive } = await keys("controller");
    // A large one first: on its own it would be the last to finish.
    const contents = [bytes(maxContent, 1), bytes(1, 2), bytes(maxContent, 3), bytes(0), bytes(5, 4)];
    const wanted = contents.map(toHex);
    const order: string[] = [];
    const sealing = contents.map((data, i) => send.seal(5, data).then((frame) => { order.push(`sealed ${i}`); return frame; }));
    for (const data of contents) data.fill(0xee);
    const sealed = await Promise.all(sealing);
    expect(sealed.map((frame) => frame[8])).toEqual([0, 1, 2, 3, 4]);
    const opening = sealed.map((frame, i) => receive.open(frame).then(({ data }) => { order.push(`opened ${i}`); return toHex(data); }));
    for (const frame of sealed) frame.fill(0xee);
    expect(await Promise.all(opening)).toEqual(wanted);
    expect(order).toEqual([0, 1, 2, 3, 4].map((i) => `sealed ${i}`).concat([0, 1, 2, 3, 4].map((i) => `opened ${i}`)));
  });

  it("seals and opens only known kinds and sizes", async () => {
    const { send } = await keys("host");
    const { receive } = await keys("controller");
    for (const kind of [0, 7, 255, 256, 257, 1.5, NaN]) await expect(send.seal(kind, bytes(1))).rejects.toThrow("kind");
    await expect(send.seal(1, bytes(maxContent + 1))).rejects.toThrow("too much");
    // What was refused used up no counter.
    for (let kind = 1; kind <= 6; kind++) expect(await receive.open(await send.seal(kind, bytes(1)))).toEqual({ kind, data: bytes(1) });

    // Sealed with the right key by an end that does not keep to the rules.
    const key = await crypto.subtle.importKey("raw", fromHex(vectors.host.key_hex), "AES-GCM", false, ["encrypt"]);
    for (const [kind, length] of [[0, 1], [7, 1], [1, maxContent + 1]] as const) {
      const header = new Uint8Array([kind, ...bytes(8)]);
      const sealed = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv: bytes(12), additionalData: header }, key, bytes(length)));
      await expect((await keys("controller")).receive.open(new Uint8Array([...header, ...sealed]))).rejects.toThrow();
    }
  });

  it("never starts the counter again", async () => {
    const { send } = await keys("host");
    const { receive } = await keys("controller");
    for (const end of [send, receive] as unknown as { next: number }[]) end.next = Number.MAX_SAFE_INTEGER;
    const last = await send.seal(1, bytes(1));
    expect(toHex(last.slice(1, 9))).toBe("001fffffffffffff");
    expect((await receive.open(last)).kind).toBe(1);
    for (let i = 0; i < 2; i++) await expect(send.seal(1, bytes(1))).rejects.toThrow("counters");
    const beyond = last.slice();
    beyond.set(fromHex("0020000000000000"), 1);
    await expect(receive.open(beyond)).rejects.toThrow("counters");
  });
});
