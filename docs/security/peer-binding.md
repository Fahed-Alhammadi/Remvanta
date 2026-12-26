# Peer verification

Status: design, version 1, built on both sides: the core in the app and the service, and the web page. Since 0.11.0 the near end is always a
browser ([ADR 0021](../adr/0021-one-server-one-page.md)); where this text speaks of an app that controls, only the test agent still does.
Not independently reviewed. An outside review is a gate for 1.0.

## The problem

WebRTC encrypts media between the two computers. Each side proves which certificate it will use by putting the
certificate's fingerprint in its offer or answer, and those messages travel through the Remvanta server. A
server that has been taken over could swap the fingerprints and sit in the middle of the session, reading the
screen (RFC 8827).

Remvanta's answer: each enrolled installation has its own long-lived key, and it signs its fingerprint with it.
The other side checks that signature against a key it already knows. A server that swaps a fingerprint cannot
produce the signature.

This protects enrolled native apps fully. A browser makes the same checks with a key of its own (ADR 0012), but
it runs code the server sends, so a server that was taken over could send code that skips them. Since 0.3.0
a host also lets a session in with nobody there on the server's signed word about who is asking (ADR 0013).
Both mean the same thing: with a browser, or with nobody at the host, the server is trusted.

## Device keys

- Every enrolled installation, host or controller, creates one key pair on the device when it enrolls.
- Algorithm: ECDSA on P-256 with SHA-256. Chosen because the macOS Secure Enclave and Windows and Linux TPMs can
  hold P-256 keys; they cannot hold Ed25519 keys.
- The private key is created in, and never leaves, the system key store: Keychain (Secure Enclave when present)
  on macOS, a TPM-backed CNG key or DPAPI on Windows, TPM or Secret Service on Linux.
- A device with no hardware key store uses a software key in the system keychain. The computer's page on the server
  says which kind of protection the key has.
- Public key encoding: the 65-byte uncompressed point (`0x04 || X || Y`), base64url without padding on the wire.
- Fingerprint: SHA-256 of those 65 bytes.
- Verification code shown to people: the first 100 bits of the fingerprint as 20 base32 characters (RFC 4648
  alphabet, uppercase) in five groups of four, for example `K7QF-2MZA-XW3D-6HBN-RT5C`.
- Signature encoding: `r || s`, 64 bytes, each value 32 bytes big-endian. Verifiers accept both high and low `s`.
- The key is replaced only by enrolling again. A changed key cancels the device's grants and must be confirmed
  again on every peer that had pinned it.

## How a device learns a peer's key

The server stores each device's public key and gives it to peers that are allowed to connect. That alone would
let a malicious server hand out its own key, so each native app keeps its own record:

| State | Meaning | Label in the session |
|---|---|---|
| New | First time this app sees the peer's key. The app pins it | Encrypted · Not yet verified |
| Pinned | The key matches the pinned one, but nobody compared it | Encrypted · Not yet verified |
| Verified | A person compared the verification code on both screens, or scanned it, and confirmed | Encrypted · Device verified |
| Changed | The key differs from the pinned one | No session. "This device's identity changed." |

- "Not yet verified" protects against a server that turns malicious later, but not one that was malicious at the
  first connection. The label says so honestly, and offers a "Verify" action.
- A changed key never connects silently. The person must remove the old pin on purpose.
- Pins are stored per installation, next to the app's other protected state.

The third label is an addition to the kit, which defines two. It is needed because the kit also forbids showing
"verified" when nothing was verified.

**Later extension, not in 1.0:** an organization key held by the owner that signs the list of device keys, so
new devices arrive already verified.

## The signed message

After the server authorizes a session, each native peer sends `rtc.hello` with a fresh 32-byte random nonce.
Then the offer and the answer each carry a `binding` object:

```json
{
  "v": 1,
  "device_id": "…signer's device id…",
  "nonce": "…signer's nonce, base64url…",
  "signature": "…base64url…"
}
```

The signature is over the following fields, in this order. Every field is written as a 4-byte big-endian length
followed by its bytes. Nothing is signed as JSON, so there is no question of key order or whitespace.

| No. | Field | Bytes |
|---|---|---|
| 1 | Label | ASCII `remvanta/peer-binding/v1` |
| 2 | Role | ASCII `offer` or `answer` |
| 3 | Session id | 16 bytes |
| 4 | Signer's device id | 16 bytes |
| 5 | Peer's device id | 16 bytes |
| 6 | Capability hash | SHA-256 of the approved capability names, sorted, joined with `\n` |
| 7 | Policy revision | 8 bytes, big-endian |
| 8 | Grant expiry | Unix seconds, 8 bytes, big-endian |
| 9 | Signer's DTLS fingerprint | 32 bytes, the SHA-256 value from the signer's own `a=fingerprint` line |
| 10 | Signer's nonce | 32 bytes |
| 11 | Peer's nonce | 32 bytes |

Only SHA-256 certificate fingerprints are accepted. An offer or answer with more than one fingerprint, or with a
different algorithm, is rejected.

## The server's grant

When the host approves, the server sends both ends the same `authorization` object: session id, host device id,
controller device id, approved capabilities, policy revision and grant expiry. It signs them with its Ed25519
signing key, whose public half is in `GET /api/v1/server/info` (`signing_key`). The signed bytes use the same
length-prefixed layout:

| No. | Field | Bytes |
|---|---|---|
| 1 | Label | ASCII `remvanta/session-authorization/v1` |
| 2 | Session id | 16 bytes |
| 3 | Host device id | 16 bytes |
| 4 | Controller device id | 16 bytes |
| 5 | Capability hash | 32 bytes, as in the binding |
| 6 | Policy revision | 8 bytes, big-endian |
| 7 | Grant expiry | Unix seconds, 8 bytes, big-endian |

This signature does not protect against a server that has been taken over: that server holds the key. It lets
each end keep proof of what it was granted, and it makes both ends sign the same values in their bindings. What
protects against a hostile server is the binding and the pinned device keys.

### Who asked (from 0.3.0)

With the grant the server also sends a `user_statement`: who asked for the session, their role, and when they
last proved a second sign-in step. It is signed with the same key, under its own label, so it cannot be mistaken
for a grant:

| No. | Field | Bytes |
|---|---|---|
| 1 | Label | ASCII `remvanta/user/v1` |
| 2 | Session id | 16 bytes |
| 3 | User id | 16 bytes |
| 4 | Role | ASCII: `owner`, `admin`, `technician`, `viewer` or `auditor` |
| 5 | Second step proved at | Unix seconds, 8 bytes, big-endian; 0 for never |

A host that lets people connect with nobody there decides from this statement: it must be signed for this
session, and the second step must be recent. Like the grant, it does not protect against a server that has been
taken over. The grant message itself is unchanged, so older apps keep working.

The server passes `rtc.hello`, the offer, the answer and ICE candidates between the two ends without reading
them. It checks only that the sender is one of the session's two devices and that the session has a grant.

## Checks before any media

Each side, on receiving the other's offer or answer:

1. The server's session authorization is valid, unexpired, and names both devices.
2. `binding.device_id` is the peer named in that authorization.
3. The signature verifies with the key pinned for that device. If the key state is Changed, stop.
4. Session id, capability hash, policy revision and expiry equal the values in its own authorization.
5. The peer's nonce field equals the nonce this side sent; the signer's nonce equals the one received in
   `rtc.hello`.
6. Field 9 equals the fingerprint in the session description it is about to apply.

libwebrtc then refuses a DTLS handshake whose certificate does not match that fingerprint.

The host starts capture only when all checks have passed and the transport is connected. Any failure ends the
session with `PEER_UNVERIFIED`, and no frame is sent. There is no fallback to an unverified native session.

## Enrollment proof

When a device enrolls, it must show it holds the private key for the public key it submits:

1. The device asks for a challenge and receives a 32-byte server nonce, valid for 60 seconds.
2. It signs, with the same length-prefixed layout: label `remvanta/enroll/v1`, the SHA-256 of the enrollment
   code, the server nonce, and its 65-byte public key.
3. The server verifies the signature, redeems the code in the same database transaction, and stores the key.

After enrollment, a device signs in to the API by signing a server challenge the same way (label
`remvanta/device-auth/v1`, device id, server nonce) and receives a short-lived device token. A device id alone is
never a credential.

## What this does not cover

- A browser controller. It trusts the server's origin (ADR 0012).
- A session with nobody at the host. The host trusts the server's signed statement of who the user is (ADR 0013).
- A compromised endpoint. If the host or controller itself is taken over, its key signs whatever the attacker
  wants.
- Session metadata. The server knows who connected to what, when, and for how long.

## Before this is called done

- Test vectors: fixed keys, fixed inputs, expected bytes-to-sign and signatures, checked by two independent
  implementations. The file is `contracts/vectors/signed-messages.json`. The Go side checks it today
  (`server/internal/secure/vectors_test.go`); the Rust side comes with the core in Phase 2.
- Replay tests: old offer, old nonce, wrong session, swapped role, wrong peer. Done for the Go code against the
  vectors; to be repeated in the apps, where the checks actually run.
- Acceptance scenario CON-07 (substituted key or fingerprint fails closed).
- An outside review of this document. None has been done.
