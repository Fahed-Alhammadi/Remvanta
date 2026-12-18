# Changelog

Newest first. Remvanta has no release yet.

## Unreleased

**Phase 1, part D: settings, passkeys, app sign-in, backup and restore.**

- Settings can now be changed in the console and apply without a restart: organization name, session
  lengths, sign-in limits, the relay address, how long history is kept, and backups.
- Old audit entries and ended sessions are removed after the time set in Settings (one year by default).
- Risky changes (revoking a device, changing a role, changing settings, adding a passkey, allowing an app)
  ask for your code again when the last proof is older than ten minutes.
- Added passkeys: add them under Account, then sign in with no password and no code. HTTPS only.
- Added sign-in for desktop apps through the browser (authorization code with PKCE). Apps get short-lived
  access tokens and refresh tokens that work once; a reused refresh token ends that sign-in. Account lists the
  apps signed in as you.
- Added `Idempotency-Key` on calls that create something, so a repeated call does not create it twice.
- Added backups: one every day (the newest seven are kept), on demand from Settings, or with
  `docker exec remvanta remvanta backup - > file.tar`.
- Added restore: `docker exec -i remvanta remvanta restore - < file.tar`, then restart the container.
  It replaces everything on the server. A backup that cannot be loaded leaves the data as it was.
- A shorter session time in Settings now also ends sessions that were already open.
- `REMVANTA_ORGANIZATION` and `REMVANTA_RELAY_HOST` still work. They are the starting values until you save
  something else in Settings.
- Not yet: a desktop app that uses the new sign-in.

**Phase 1, part C: the web console.**

- Added the web console. It is built into the server and opens on port 8080: sign-in, two-step setup,
  Overview, Devices, device details, Groups and members, Sessions, Users and invitations, Policies, the audit
  log with CSV export, Settings (read only for now) and Account. Light and dark, and it works on a phone.
- Added `GET /overview` (counts and server health) and a `status` filter on `GET /devices`.
- Sessions now carry the user's display name.
- Added an end-to-end test that drives the console in a real browser against the server or the built image
  (`scripts/e2e-console.sh`), with simulated devices (`server/cmd/remvanta-sim`, a development tool that is not
  in the image).
- The console cannot start a session. That needs the desktop apps.

**Phase 1, part B: sessions, signaling and relay credentials.**

- Added sessions: a request from an enrolled app, approval by the person at the host (who can approve less
  than was asked), a signed grant for both ends, and the full state machine with its timeouts.
- Added signaling over a WebSocket at `/ws/v1`, with leases: an end that cannot renew its lease must stop.
- Added short-lived relay credentials. The smoke test sends traffic through coturn with them.
- Live sessions end at once when a device is revoked, a user is disabled or changes role, a policy changes, a
  group's members change, or an admin ends them.
- A device that is hosting a session shows as busy.
- Added test vectors for every signed message (`contracts/vectors/signed-messages.json`).
- Not yet: unattended sessions, the browser viewer, relay over TLS.

**Phase 1, part A: the server's foundation and the single container.**

- Added the API contract (`contracts/openapi.yaml`). The server's tests check every response against it.
- Added the Go server: sign-in with a password, TOTP and recovery codes, forced two-step setup for owners and
  admins, users and invitations, roles, groups, policies, device enrollment with proof of the device key,
  device sign-in and heartbeat, and the audit log with CSV export.
- Added the single image: the server, PostgreSQL 17 and coturn in one container that runs as `PUID:PGID` with
  no capabilities after startup. `docker-compose.yaml` and `.env.example` are the two files a user edits.
- The container creates its own keys. The owner's credentials can come from files
  (`REMVANTA_ADMIN_USERNAME_FILE`, `REMVANTA_ADMIN_PASSWORD_FILE`) for Docker secrets.
- Added `scripts/smoke.sh` and CI jobs for the server, the image and `govulncheck`.
- Not yet: sessions and signaling, the web console, passkeys, backup and restore.

**Phase 0: project foundations and the WebRTC proof.**

- Added decision records for scope, deployment, licensing, the WebRTC library and peer verification
  (`docs/adr/`).
- Added the peer verification design (`docs/security/peer-binding.md`).
- Added `core/proof`, a test program that captures a Mac screen with libwebrtc and shows it in a browser.
  Seen working on one Mac: H.264 and VP8, direct, and relayed through coturn over UDP and TCP.
