import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  bindingMessage, capabilityHash, deviceAuthMessage, fromBase64Url, fromHex, grantMessage, newDeviceKey, publicKeyBytes, sdpFingerprint, sign,
  signedFields, toBase64Url, toHex, userStatementMessage, verificationCode, verifyDevice, verifyServer,
} from "./protocol";

// The same vectors the server (Go) and the apps' core (Rust) are held to.
const vectors = JSON.parse(readFileSync(new URL("../../../../contracts/vectors/signed-messages.json", import.meta.url), "utf8"));
const uuid = (hex: string) => hex.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, "$1-$2-$3-$4-$5");
const deviceKey = fromBase64Url(vectors.device_public_key_base64url);

describe("the signed messages match the shared vectors", () => {
  it("encodes and decodes", () => {
    expect(toBase64Url(deviceKey)).toBe(vectors.device_public_key_base64url);
    expect(toHex(fromHex("00ff10"))).toBe("00ff10");
    expect(toHex(signedFields([new Uint8Array([1, 2]), new Uint8Array([])]))).toBe("00000002010200000000");
  });

  it("hashes capabilities in sorted order", async () => {
    expect(toHex(await capabilityHash(vectors.capability_hash.capabilities))).toBe(vectors.capability_hash.sha256_hex);
    expect(toHex(await capabilityHash([...vectors.capability_hash.capabilities].reverse()))).toBe(vectors.capability_hash.sha256_hex);
  });

  it("builds the device sign-in message, and the vector's signature verifies", async () => {
    const v = vectors.device_auth;
    const message = deviceAuthMessage(uuid(v.device_id_hex), fromHex(v.nonce_hex));
    expect(toHex(message)).toBe(v.message_hex);
    expect(await verifyDevice(deviceKey, message, v.signature_base64url)).toBe(true);
    message[message.length - 1]! ^= 1;
    expect(await verifyDevice(deviceKey, message, v.signature_base64url)).toBe(false);
  });

  const grant = (v: { session_id_hex: string; capabilities: string[]; policy_revision: number; grant_expiry_unix: number }) => ({
    sessionId: uuid(v.session_id_hex), hostDeviceId: uuid(vectors.authorization.host_device_id_hex),
    controllerDeviceId: uuid(vectors.authorization.controller_device_id_hex), capabilities: v.capabilities,
    policyRevision: v.policy_revision, grantExpiry: v.grant_expiry_unix,
  });

  it("builds the grant message, and only the server's signature verifies", async () => {
    const v = vectors.authorization;
    const message = await grantMessage(grant(v));
    expect(toHex(message)).toBe(v.message_hex);
    expect(await verifyServer(vectors.server_signing_key_base64url, message, v.signature_base64url)).toBe(true);
    expect(await verifyServer(vectors.server_signing_key_base64url, await grantMessage({ ...grant(v), capabilities: ["view", "control"] }), v.signature_base64url)).toBe(false);
    expect(await verifyServer("not a key", message, v.signature_base64url)).toBe(false);
  });

  it("user statement matches the vector", async () => {
    const v = vectors.user_statement;
    const said = { sessionId: uuid(v.session_id_hex), userId: uuid(v.user_id_hex), role: v.role, verifiedAt: v.verified_at_unix };
    const message = userStatementMessage(said);
    expect(toHex(message)).toBe(v.message_hex);
    expect(await verifyServer(vectors.server_signing_key_base64url, message, v.signature_base64url)).toBe(true);
    expect(await verifyServer(vectors.server_signing_key_base64url, userStatementMessage({ ...said, role: "owner" }), v.signature_base64url)).toBe(false);
    expect(await verifyServer(vectors.server_signing_key_base64url, userStatementMessage({ ...said, verifiedAt: 0 }), v.signature_base64url)).toBe(false);
  });

  it("builds the peer binding message, and the vector's signature verifies", async () => {
    const v = vectors.peer_binding;
    const message = await bindingMessage({
      role: v.role, grant: grant(v), signerDeviceId: uuid(v.signer_device_id_hex), peerDeviceId: uuid(v.peer_device_id_hex),
      fingerprint: fromHex(v.dtls_fingerprint_hex), signerNonce: fromHex(v.signer_nonce_hex), peerNonce: fromHex(v.peer_nonce_hex),
    });
    expect(toHex(message)).toBe(v.message_hex);
    expect(await verifyDevice(deviceKey, message, v.signature_base64url)).toBe(true);
  });

  it("derives the verification code", async () => {
    expect(await verificationCode(deviceKey)).toBe(vectors.device_verification_code);
  });
});

describe("the browser's own key", () => {
  it("signs what the others can verify, and cannot be exported", async () => {
    const pair = await newDeviceKey();
    const publicKey = await publicKeyBytes(pair.publicKey);
    expect(publicKey.length).toBe(65);
    const message = deviceAuthMessage("01920000-0000-7000-8000-000000000001", new Uint8Array(32));
    const signature = await sign(pair.privateKey, message);
    expect(fromBase64Url(signature).length).toBe(64);
    expect(await verifyDevice(publicKey, message, signature)).toBe(true);
    await expect(crypto.subtle.exportKey("pkcs8", pair.privateKey)).rejects.toThrow();
  });
});

describe("the certificate fingerprint of a session description", () => {
  const print = Array.from({ length: 32 }, (_, i) => i.toString(16).padStart(2, "0").toUpperCase()).join(":");
  it("is read when there is exactly one", () => {
    expect(toHex(sdpFingerprint(`v=0\r\na=fingerprint:sha-256 ${print}\r\nm=video 9\r\na=fingerprint:SHA-256 ${print}\r\n`))).toBe(toHex(Uint8Array.from({ length: 32 }, (_, i) => i)));
  });
  it("is refused when missing, different twice, or not SHA-256", () => {
    expect(() => sdpFingerprint("v=0\r\n")).toThrow();
    expect(() => sdpFingerprint(`a=fingerprint:sha-256 ${print}\r\na=fingerprint:sha-256 ${print.replace("00", "FF")}\r\n`)).toThrow();
    expect(() => sdpFingerprint(`a=fingerprint:sha-1 ${print}\r\n`)).toThrow();
  });
});
