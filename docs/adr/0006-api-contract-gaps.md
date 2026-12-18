# 0006: What the API contract still lacks

Date: 2026-12-18. Status: accepted as the work list for Phase 1.

The kit's API outline defines the paths and the main objects. It says that sign-in
challenges, native sign-in, passkeys and the proof format still need design. This record lists every gap found
by reading it against the kit's data, screen and interaction documents.

The project's own contract files (`contracts/`) are written in Phase 1 and cover each of these. Each gap is
closed in the contract first, then implemented. Wire types are generated from the
contract, never written by hand.

## Sign-in

| Gap | Needed for |
|---|---|
| Passkey registration and sign-in (WebAuthn options and result, two calls each) | W10, Account |
| TOTP setup: start, confirm, disable; recovery codes: create, use | W10, Account |
| Forced MFA setup at first owner sign-in (see record 0002) | First start |
| Native app sign-in: authorization code with PKCE through the system browser; token and refresh endpoints for it | Desktop apps |
| Step-up: a way to ask for recent MFA and to prove it on `POST /sessions` for unattended sessions and restart | D09 |
| Invitations: create, show once, accept, revoke; 24 hour expiry | W06 |
| Password change and reset by recovery code | Account |

## Devices and enrollment

| Gap | Needed for |
|---|---|
| Enrollment challenge before `POST /agent/enroll`; device sign-in by signed challenge (see record 0005) | Enrollment |
| Enrolling a controller installation, not only a host | Peer verification |
| A device's public key and key state in the `Device` object, for peers allowed to connect | Peer verification |
| Unenroll started by the device itself | D03 |
| Favorites per user: list, add, remove | D02 |
| Bulk group change | W02 |
| Readiness as a structured object (screen, control, audio, portal mode), not free text | D03, D11 |

## Sessions

| Gap | Needed for |
|---|---|
| The signed authorization object returned to both endpoints, with its fields named | Peer verification |
| `rtc.hello` and the `binding` object, as defined in `docs/security/peer-binding.md` | Peer verification |
| Filters on `GET /sessions`: state, route, date range, device, user | W05 |
| Route reported by an endpoint (direct or relay) and by which one | W05, audit |

## Administration

| Gap | Needed for |
|---|---|
| Group members with per-member capabilities | W04 |
| Policy `allowed_hours` with an IANA time zone; "how many sessions would this end" preview | W07 |
| Settings as typed sections: general, security, relay, retention, updates, each with an ETag | W09 |
| Overview counts and server health in one call | W01 |
| Audit filters and the fixed CSV column list | W08 |
| Server information without sign-in: name, version, protocol versions, organization name | "Connect to your server" |

## Rules that apply to all of them

- Errors use the kit's shape and its codes. A missing object and one the caller may not see both return 404.
- Lists use `items` and `next_cursor`.
- Creation calls accept `Idempotency-Key`. Settings and policy changes need `If-Match`.
- No call returns a secret after the moment it is created.
