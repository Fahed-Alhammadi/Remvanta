# 0005: How two devices verify each other

Date: 2026-12-18. Status: accepted with conditions (below). An outside review is still required before 1.0.

## Decision

Adopt the design in [`docs/security/peer-binding.md`](../security/peer-binding.md):

- One ECDSA P-256 key per enrolled installation, held in the system key store.
- Each native peer signs its DTLS fingerprint together with the session, both device ids, the approved
  capabilities, the policy revision, the expiry and both sides' nonces.
- The bytes that are signed use length-prefixed fields, not JSON.
- Peer keys are pinned on first use. "Device verified" is shown only after a person has compared the
  verification code. Before that the session shows "Encrypted · Not yet verified".
- A changed key never connects without a deliberate action.

## What this adds to the kit

- A new signaling message, `rtc.hello`, that carries each side's nonce.
- A `binding` object on `rtc.offer` and `rtc.answer`.
- A third trust label, "Encrypted · Not yet verified".
- A challenge step before `POST /agent/enroll`, and challenge-based device sign-in.

## Why P-256 and not Ed25519

Hardware key stores on all three desktop systems support P-256. They do not support Ed25519. Keeping the private
key in hardware matters more here than the choice of curve.

## Conditions of acceptance

1. Every signed message keeps its version number, so the design can change without breaking installed apps.
2. Two independent implementations (Rust in the core, Go in the server's tests) must agree on fixed test vectors
   before any real session relies on this.
3. A device with no Secure Enclave or TPM uses a software key in the system keychain, and the app shows that the
   key is software-protected.
4. An outside review happens before 1.0. Until then the README says the design is unreviewed.

## Not decided here

The organization-signed device list is left for a later release.

## Update, 2026-12-19: where the key is kept

Condition 3 is built, with one change. The key is made in the Secure Enclave on a Mac and in the TPM on Windows.
Where there is no such hardware, or it gives no usable key, the key is a file in the app's state folder that only
the user's account can read, not an item in the system keychain: a keychain item is shared by name with any other
build of the app on the same computer, and a file in the state folder is not. Linux always uses the file. Every
app shows which of the two it is, for itself and for the other device in a session. The Mac half was tested on
one Mac; the Windows half has never run.
