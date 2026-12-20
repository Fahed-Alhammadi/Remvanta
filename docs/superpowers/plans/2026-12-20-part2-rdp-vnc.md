# RDP and VNC from the browser (0.2.0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A person signed in to the console adds a computer by its address, clicks Connect, and controls it in the browser over RDP or VNC, with nothing of ours installed on that computer.

**Architecture:** Guacamole's `guacd` 1.6.0 is compiled into the image and runs as the PUID user on `127.0.0.1:4822`. The Go server owns the Guacamole handshake (it fills in the address and the sign-in), then passes messages between guacd and a WebSocket the console opens. The console draws the screen with `guacamole-common-js` 1.6.0. An RDP/VNC computer is a row in `devices` with `connection` = `rdp` or `vnc`; a session with it is a row in `sessions` with route `gateway`.

**Tech Stack:** Go 1.27 (stdlib net, coder/websocket), PostgreSQL 17, guacd 1.6.0 (FreeRDP 3 and LibVNCClient from Debian 13), React 19 + TypeScript, guacamole-common-js 1.6.0, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-20-browser-first-design.md`, Part 2 and "Settled after a builder's review".

## Global Constraints

- One container stays the default. guacd is in the image, started and watched by `docker/run.sh`, runs as PUID, listens on loopback only.
- A sign-in for a remote computer (user name, password) never reaches the browser, a log line or the audit log. Stored ones are sealed with `master.key` (`s.sealer`, purpose `"gateway"`).
- Only owner and admin add or change an RDP/VNC computer, with step-up (`q.requireRecent()`).
- The address must not be loopback, unspecified, link-local, multicast or one of the container's own addresses. Private network addresses are allowed: they are the main use.
- Opening one needs: the group's policy allows unattended access, the user has two-step sign-in, and a recent proof (`q.requireRecent()`). A desktop app's token never passes.
- The server enforces the policy, not the page: without `control` it sets read-only and drops input messages; without `clipboard` it turns copy and paste off and drops clipboard messages.
- The console's strict content security policy stays: no inline script or style, no `data:` URLs. The end-to-end test fails on any console error.
- Routes are listed in three places (`Handler`, `Routes()`, `contracts/openapi.yaml`). Unknown request fields are refused. Every change and its audit line go in one transaction.
- Existing 0.1.x data loads; existing apps and their sessions behave as before. `contracts/vectors/` do not change.
- Non-goals: SSH, Telnet, recording, RDP drive, printer or sound, file transfer, a helper as a bridge.
- Plain sentences, no em dashes, in every text a person reads.
- Where things run: all builds and tests of this part run on the VM (`ssh claude-vm`) after rsync. Nothing here needs the Mac.

## Review Focus

1. A server restart while an RDP session is open: the session row must not stay active and block the computer until its time limit. Expected: ended at the next start.
2. A name that resolves to an allowed address when saved and to `127.0.0.1` at connect time. Expected: refused at connect; guacd is given the checked address, not the name, whenever the certificate is not checked by name.
3. A browser that sends messages it has no right to (keys in a view-only session, `connect`, file or pipe messages). Expected: dropped by the server, the session goes on.
4. A wrong password or an unreachable address. Expected: the page says which, within seconds, and the session row has that reason.
5. An admin revokes the computer or the user while a session is open. Expected: the picture stops at once.

Each has a test in the task that owns the code (Tasks 2 and 4).

---

### Task 1: guacd in the image

**Files:**
- Modify: `Dockerfile`, `docker/run.sh`, `scripts/smoke.sh`

**Interfaces:**
- Produces: guacd on `127.0.0.1:4822` inside the container; env `REMVANTA_GUACD=127.0.0.1:4822` for the server (set in the Dockerfile's `ENV`).

- [ ] **Step 1: the failing check.** In `scripts/smoke.sh` add a check after the "runs as PUID" checks: a process named `guacd` exists, its owner is the PUID, and port 4822 is bound to `127.0.0.1` only. Run `sh scripts/smoke.sh remvanta:test` on the VM against the current image. Expected: FAIL at the new check.
- [ ] **Step 2: build stage.** New stage `guacd` from `debian:trixie-slim`: install `build-essential pkg-config libcairo2-dev libjpeg62-turbo-dev libpng-dev libwebp-dev uuid-dev freerdp3-dev libvncserver-dev libssl-dev curl ca-certificates`; download `https://downloads.apache.org/guacamole/1.6.0/source/guacamole-server-1.6.0.tar.gz`, check sha256 `8bc45675da96d7b6f39728160181e3d4ff3c08f460f6d26de5805b642bf13f2b`; `./configure --prefix=/opt/guacd --disable-guacenc --disable-guaclog --disable-static --without-pulse --without-ssh --without-telnet --without-kubernetes --without-terminal CFLAGS="-Wno-error=deprecated-declarations"`; `make`, `make install`. (The flag is needed: FreeRDP 3.6 marks a function guacd 1.6.0 still calls as deprecated. Proven in a trial on 2026-12-20.)
- [ ] **Step 3: final stage.** Add runtime packages `libfreerdp-client3-3 libvncclient1 libcairo2 libjpeg62-turbo libpng16-16t64 libwebp7 libuuid1`; `COPY --from=guacd /opt/guacd /opt/guacd`; write `/etc/ld.so.conf.d/guacd.conf` with `/opt/guacd/lib` and run `ldconfig`; add `/opt/guacd/sbin` to `PATH`; `ENV REMVANTA_GUACD=127.0.0.1:4822`.
- [ ] **Step 4: run.sh.** After coturn: `HOME="$RUN_DIR/guacd" guacd -f -b 127.0.0.1 -l 4822 -L info &` (make the folder first, mode 700), keep `guacd_pid`, add it to `stop_all` and to the watch loop's condition.
- [ ] **Step 5:** `docker build --check .`, build `remvanta:test`, run smoke. Expected: PASS, and `shellcheck docker/*.sh scripts/smoke.sh` clean. Note the image size before and after.
- [ ] **Step 6: Commit** "Image: Guacamole's guacd 1.6.0, built in and run as the PUID user".

### Task 2: the Guacamole protocol in Go

**Files:**
- Create: `server/internal/guac/guac.go`, `server/internal/guac/guac_test.go`

**Interfaces:**
- Produces:
  - `func Encode(parts ...string) string` gives `4.size,4.1024,3.768;` (lengths count Unicode code points).
  - `func Decode(instruction string) ([]string, error)` for one whole instruction.
  - `type Reader` with `func NewReader(r io.Reader, limit int) *Reader` and `func (*Reader) Next() (raw string, parts []string, err error)`: one instruction at a time from a stream; error when one is longer than `limit`.
  - `type Settings struct { Protocol, Host string; Port int; Username, Password, Domain, Security string; IgnoreCertificate, ReadOnly, NoClipboard bool; Width, Height, DPI int }`
  - `func Handshake(conn io.ReadWriter, s Settings) (*Reader, error)`: sends `select`, reads `args`, sends `size`, `audio` (none), `video` (none), `image` (png, jpeg, webp), then `connect` with a value for each named argument and the protocol version echoed back; waits for `ready`. An `error` instruction from guacd becomes `*StatusError{Code int, Message string}`.
  - `func Allowed(opcode string, control, clipboard bool) bool`: what the browser may send after the handshake. Always: `sync`, `nop`, `disconnect`, `size`, `ack`. With control: `mouse`, `key`, `touch`. With clipboard: `clipboard`, `blob`, `end`. Nothing else.
  - `func Detail(code int) string`: 769 and 771 give `sign_in_refused`; 514, 519 and 520 give `unreachable`; 521 gives `taken_over`; anything else `gateway_failed`.

- [ ] **Step 1: tests first** (table tests): Encode/Decode round trip with `"héllo"` (length 5) and with a value holding `;` and `,`; Decode refuses a wrong length and a missing `;`; Reader splits two instructions that arrive in one read and one instruction that arrives in three reads, and refuses one over the limit; Handshake against a fake guacd (a `net.Pipe` goroutine that sends `args,VERSION_1_5_0,hostname,port,username,password,domain,security,ignore-cert,read-only,disable-copy,disable-paste,future-option`) sends exactly `VERSION_1_5_0`, the address, port, sign-in, `"true"` for the three switches when set, and `""` for `future-option`; a fake that answers `error,Nope,769` gives `StatusError{769}`; `Allowed` for every row of the list above (Review Focus 3: `connect`, `select`, `file`, `pipe`, `put`, `get`, `argv`, `audio` are refused in every mode; `key` and `mouse` are refused without control; `clipboard`, `blob`, `end` refused without clipboard); `Detail` for each code.
- [ ] **Step 2:** run `go test ./internal/guac/` on the VM. Expected: FAIL (package does not compile).
- [ ] **Step 3:** implement. RDP always also gets `disable-audio=true`, `resize-method=display-update`, `enable-drive=""`. VNC gets no domain or security. Without clipboard both `disable-copy` and `disable-paste` are `true`.
- [ ] **Step 4:** run again. Expected: PASS. `gofmt -l` empty, `go vet` clean.
- [ ] **Step 5: Commit** "Server: the Guacamole protocol, its handshake and what a browser may send".

### Task 3: RDP/VNC computers in the API

**Files:**
- Create: `server/internal/api/migrations/0008_gateway.sql`, `server/internal/api/gateway.go`, `server/internal/api/gateway_test.go`
- Modify: `server/internal/api/devices.go`, `http.go`, `overview.go`, `contracts/openapi.yaml`

**Interfaces:**
- Produces:
  - Columns on `devices`: `connection text NOT NULL DEFAULT 'app'` (`app`, `rdp`, `vnc`), `gateway_host text`, `gateway_port integer`, `gateway_options jsonb`, `gateway_secret bytea` (sealed JSON `{"username","password"}`); `public_key` and `key_protection` may be NULL; platform may be `other`. A check: a gateway row has a host and a port and no key; an app row has a key and no host.
  - `sessions.controller_device_id` may be NULL; `route` may be `gateway`.
  - Device JSON gains `connection` and, for RDP/VNC, `gateway: {host, port, security, ignore_certificate, domain, credentials}` with `credentials` = `"stored"` or `"ask"`. `public_key`, `key_fingerprint`, `verification_code`, `key_protection` are left out for them. Status is `GATEWAY`, or `BUSY` while in a session.
  - `POST /devices` (owner, admin; step-up): `{name, group_id, connection, host, port?, security?, ignore_certificate?, domain?, username?, password?}`. Port defaults 3389 (RDP) or 5900 (VNC). `security` one of `any`, `nla`, `tls`, `rdp`; default `any`. `ignore_certificate` defaults true for RDP (most Windows computers have a certificate nobody else can check). Capabilities are set to `view, control, clipboard`. Audit `device.added` with connection and host, never the sign-in.
  - `PATCH /devices/{id}` also takes `host, port, security, ignore_certificate, domain` and `credentials: {username, password}` (both empty = ask each time) for an RDP/VNC computer, with step-up when any of them is present; refused with a field error on an app device.
  - `func checkAddress(ctx, host string, own []netip.Addr) ([]netip.Addr, error)` in `gateway.go`: resolves, refuses when any answer is loopback, unspecified, link-local, multicast or in `own`.
  - `func (s *Server) gatewayTarget(ctx, id uuid.UUID) (guac.Settings, bool, error)`: the stored settings with the sign-in opened; the bool says whether a sign-in is stored.

- [ ] **Step 1: tests first** in `gateway_test.go`: an admin adds an RDP computer and reads it back (no password or user name anywhere in the answer, `credentials` is `stored`, status `GATEWAY`); the row's `gateway_secret` does not contain the password bytes; a technician gets 403; without step-up 403 `STEP_UP_REQUIRED`; `host` of `127.0.0.1`, `localhost`, `::1`, `169.254.169.254`, `0.0.0.0` each give a field error; an unknown `connection` and an unknown field are refused; PATCH with empty credentials turns it to `ask`; PATCH of `host` on an app device is a field error; listing still shows app devices exactly as before (compare with the existing device test's expectations); the contract test (`Routes()` against `contracts/openapi.yaml`) passes with the new route.
- [ ] **Step 2:** run the server suite on the VM (`sh scripts/test-server-in-docker.sh`). Expected: the new tests FAIL.
- [ ] **Step 3:** migration, code, contract. `scanDevice` reads the new columns; key fields are filled only when there is a key. `deviceStatusSQL` and `deviceStatus` put the connection first. Overview counts RDP/VNC computers as their own number, not as online or offline.
- [ ] **Step 4:** run again. Expected: whole suite PASS.
- [ ] **Step 5: Commit** "Server: computers reached by RDP or VNC, with their sign-in sealed".

### Task 4: sessions through the gateway

**Files:**
- Create: `server/internal/api/tunnel.go`, `server/internal/api/tunnel_test.go`
- Modify: `server/internal/api/sessions.go`, `http.go`, `server.go`, `contracts/openapi.yaml`, `contracts/gateway.md` (new)

**Interfaces:**
- Consumes: `guac.Handshake`, `guac.Allowed`, `guac.Detail`, `guac.Reader`, `s.gatewayTarget`, `checkAddress`.
- Produces:
  - `POST /sessions` with the id of an RDP/VNC computer needs only the cookie (no device token) and may carry `credentials: {username, password}` when none are stored. The session is created `AUTHORIZED` with route `gateway`, `unattended` true, no controller device and no leases, deadline 20 s, grant end = now + policy's maximum. Denials: `UNATTENDED_NOT_ALLOWED` ("Unattended access is not allowed for this computer's group. An owner or admin can allow it in the group's policy."), `MFA_REQUIRED`, `STEP_UP_REQUIRED`, `CREDENTIALS_REQUIRED` (409, when none are stored and none were sent). Audit `session.gateway`.
  - `GET /ws/v1/gateway/{id}` (WebSocket, subprotocol `guacamole`, cookie, same-origin; query `width`, `height`, `dpi`): only the session's own user, only while `AUTHORIZED`. Moves to `NEGOTIATING`, checks the address again, runs the handshake, moves to `CONNECTED`, then passes messages. Messages with opcode `""` from the browser are answered by the server itself (`ping` is echoed) and never reach guacd. The first message to the browser is `Encode("", <session id>)`.
  - Ends: the browser closes: `ENDED`, `ended_by_controller`. guacd fails before `ready`: `FAILED`, `connection_failed`, detail from `guac.Detail`. guacd ends after `ready`: `ENDED`, `ended_by_host`, detail when there was an error. Any server-side end (revoke, time limit) closes the tunnel after the commit: `s.tunnels.close(sessionID)` called from `inTx` for `session.ended` and `session.revoked`.
  - `endDetails` gains `sign_in_refused`, `unreachable`, `taken_over`, `gateway_failed`.
  - `func (s *Server) endOrphanTunnels(ctx) error`, called at the start of `Run()`: every active gateway session is finished `FAILED`, `server_restarted`.
  - Credentials sent with the request live in memory only (`s.tunnels.hold(sessionID, user, password)`), are taken once by the tunnel, and are dropped when the session ends.
  - A fresh server's default policy is created with `unattended_allowed = true`.
  - `Config.Guacd string` from `REMVANTA_GUACD` (default `127.0.0.1:4822`); tests point it at a fake.

- [ ] **Step 1: tests first** in `tunnel_test.go`, with a fake guacd (a TCP listener in the test that speaks the handshake, records what it was sent, then echoes or sends what the test tells it):
  - an admin with step-up opens a session and the tunnel; the fake received the stored user name and password; nothing the WebSocket or the HTTP answers carried contains the password; the session becomes `CONNECTED` with route `gateway`;
  - a policy without unattended: `UNATTENDED_NOT_ALLOWED`; a user without two-step sign-in: `MFA_REQUIRED`; no recent proof: `STEP_UP_REQUIRED`; an auditor: `ACCESS_DENIED`; a member of another group: 404;
  - a policy without `control`: the fake was sent `read-only=true`, and a `key` and a `mouse` message from the browser never arrive while a `sync` does (Review Focus 3, with `connect` and `file` too);
  - a policy without `clipboard`: `disable-copy` and `disable-paste` are `true`, `clipboard` is dropped;
  - the fake answers `error,..,769`: the session is `FAILED`, `connection_failed`, detail `sign_in_refused` (Review Focus 4); nothing listening: detail `unreachable`;
  - "ask each time": without credentials 409 `CREDENTIALS_REQUIRED`; with them the fake receives them and no row holds them;
  - revoking the computer closes the WebSocket and the session is `REVOKED` (Review Focus 5); the time limit ends it with `max_duration` (fake clock + `sweep()`);
  - `endOrphanTunnels` ends an active gateway session and leaves an app session alone (Review Focus 1);
  - the address is checked again at connect: a computer whose stored host is changed in the table to `127.0.0.1` is refused with detail `unreachable`, and the fake is never dialled (Review Focus 2);
  - another user's cookie on the tunnel gets 404; a second tunnel for the same session is refused;
  - a fresh server's default policy allows unattended access;
  - existing app-session tests still pass unchanged.
- [ ] **Step 2:** run the suite. Expected: the new tests FAIL.
- [ ] **Step 3:** implement. `sessionFrom` uses `LEFT JOIN devices c`; `ControllerDeviceID` stays a `uuid.UUID` that is zero for gateway sessions and is left out of JSON (`omitzero`); `controller_platform` is `browser`. When the certificate is not checked by name (VNC, or `ignore_certificate`), guacd is given the checked IP address instead of the name.
- [ ] **Step 4:** run again. Expected: whole suite PASS, `gofmt`, `go vet`, govulncheck clean.
- [ ] **Step 5: Commit** "Server: sessions to RDP and VNC computers through guacd".

### Task 5: the console adds and shows these computers

**Files:**
- Modify: `apps/console/src/api.ts`, `src/format.ts`, `src/ui.tsx`, `src/pages/devices.tsx`, `src/pages/device.tsx`, `src/pages/overview.tsx`, `src/pages/sessions.tsx`, `src/endtext.ts`, `src/endtext.test.ts`
- Create: `apps/console/src/gateway/form.ts`, `src/gateway/form.test.ts`

**Interfaces:**
- Produces: `Device.connection`, `Device.gateway`; `gatewayBody(form): object` and `defaultPort(connection): number` in `form.ts`; route badge `gateway` = "Through the server"; status `GATEWAY` = "Through the server"; four new end texts.

- [ ] **Step 1: tests first:** `form.test.ts` (default ports 3389 and 5900; an empty user name and password are left out of the body; `ignore_certificate` is sent only for RDP; a port outside 1 to 65535 is refused); `endtext.test.ts` rows for `sign_in_refused` ("The computer refused the sign-in."), `unreachable` ("The server could not reach that computer."), `taken_over` ("Someone else signed in to that computer."), `gateway_failed` ("The connection through the server failed."), and that `connection_failed` with one of these details shows the detail's text.
- [ ] **Step 2:** run vitest on the VM (`sh scripts/test-console-in-docker.sh`). Expected: FAIL.
- [ ] **Step 3:** implement. "Add device" opens with two choices: "Install the Remvanta app" (today's code flow) and "Use RDP or VNC" (name, group, RDP or VNC, address, port, user name, password with the hint "Leave both empty to be asked each time.", and for RDP "Do not check the computer's certificate" ticked, with the hint "Most Windows computers have a certificate nobody else can check. On your own network that is normal."). The list and the device page show a "Nobody is asked" badge and RDP or VNC for these computers; the device page shows address, sign-in ("Stored on the server, sealed" or "Asked each time"), a "Connect" button (Task 6), Edit with the same fields, and no key or permissions sections.
- [ ] **Step 4:** typecheck, vitest, build. Expected: PASS.
- [ ] **Step 5: Commit** "Console: add a computer by RDP or VNC, and show that nobody is asked there".

### Task 6: the console controls the screen

**Files:**
- Create: `apps/console/src/gateway/remote.ts`, `apps/console/src/pages/connect.tsx`, `apps/console/src/gateway/guacamole.d.ts` (only if the package ships no types)
- Modify: `apps/console/package.json`, `pnpm-lock.yaml`, `src/app.tsx`, `src/app.css`, the console's notices file

**Interfaces:**
- Consumes: `POST /sessions`, `GET /ws/v1/gateway/{id}`, `finalReason`, `endText`.
- Produces: page `/devices/:id/connect`; `class Remote` with `start(credentials?)`, `end()`, `sendCtrlAltDel()`, and a state callback `{phase: "asking"|"connecting"|"connected"|"ended", reason, detail, message}`.

- [ ] **Step 1:** add `guacamole-common-js` 1.6.0 (exact version). Check how it exports and whether Vite bundles it without a `data:` or inline-style need.
- [ ] **Step 2:** `Remote`: asks for credentials first when the computer has none stored; `POST /sessions` with `view, control, clipboard` (the server trims to what is allowed; the page reads `granted_capabilities` and says "View only" when control is not among them); `Guacamole.WebSocketTunnel` on the tunnel address with the stage's size; the display element goes into the stage and is scaled to fit on resize; mouse and keyboard are attached only with control; the pointer is drawn by the display itself (no `data:` cursor); clipboard both ways only with `clipboard` and only when `navigator.clipboard` exists; `pagehide` and leaving the page end the session. The step-up dialog comes up by itself through `api.post`.
- [ ] **Step 3:** `connect.tsx`: breadcrumb, title "Connect to <name>", badges ("Through the server", "View only" when so, "Nobody is asked there"), buttons Disconnect, "Ctrl+Alt+Del" (RDP with control), Full screen; the ended state shows `endText` and "Connect again". One line under the stage: "The picture and what you type pass through your server. This is not end to end encrypted like a connection to the Remvanta app."
- [ ] **Step 4:** typecheck, vitest, build. Expected: PASS. Behaviour is proven by Task 7.
- [ ] **Step 5: Commit** "Console: control an RDP or VNC computer in the browser".

### Task 7: end-to-end test and CI

**Files:**
- Create: `scripts/e2e-gateway.sh`, `scripts/gateway/xrdp.Dockerfile`, `scripts/gateway/vnc.Dockerfile`, `apps/console/e2e/gateway.spec.ts`
- Modify: `.github/workflows/ci.yml` (job `image`), `apps/console/playwright.config.ts` if a second project is needed

- [ ] **Step 1:** the script (POSIX sh, names start with `remvanta-e2e-gw`, cleans up with `docker rm -fv` and removes its network): builds the two test computers (xrdp + Xorg + openbox + an xterm that writes what is typed to `/tmp/typed`; TigerVNC `Xvnc` with a password + the same xterm), starts `remvanta:test` on one Docker network with them, makes the owner with `remvanta-testowner`, then runs Playwright in the official Playwright image on the same network (no published ports).
- [ ] **Step 2:** the spec: sign in with two-step; add the RDP computer through the dialog; Connect; the canvas shows the test background colour; type `remvanta-typed-1` and Enter, and the script later finds it in `/tmp/typed` of the RDP computer; no response body and no WebSocket frame held the RDP password; a technician whose group policy has no `control` connects, sees "View only", types, and the file does not change; the same add, connect and type for VNC; a wrong password ends with "The computer refused the sign-in."; no console error at any point.
- [ ] **Step 3:** run it on the VM: `sh scripts/e2e-gateway.sh remvanta:test`. Expected: PASS. Then break one thing on purpose (make `guac.Allowed` return true for `key` without control), rebuild, run: the view-only check must FAIL; undo.
- [ ] **Step 4:** add the script to the `image` job in `ci.yml`; `actionlint` and `shellcheck` clean.
- [ ] **Step 5: Commit** "Tests: an RDP and a VNC computer controlled from a real browser".

### Task 8: decisions and words

**Files:**
- Create: `docs/adr/0011-rdp-vnc-through-the-server.md`
- Modify: `README.md`, `CHANGELOG.md`, `SECURITY.md`, `Website/index.html`, `.env.example` (only if a setting was added), `docs/README` index of ADRs if there is one

- [ ] **Step 1:** ADR 0011: guacd in the image (why not a second container), the server sees the screen and the sign-in for these computers (not end to end), who may add and open them, the address rule, what is not built (the Non-goals), licenses of what is added (guacd and FreeRDP Apache 2.0, LibVNCClient GPL 2.0 or later, FFmpeg libraries as Debian packages them), image size before and after. Mark ADR 0009 as partly replaced (a browser can control RDP/VNC computers; it still only watches app computers until 0.3.0).
- [ ] **Step 2:** README: feature, "Add a computer by RDP or VNC" steps, what has and has not been tested (real Windows RDP: not tried by Claude), known limitations, license section, and the "consent-based" sentence changed as the spec's call 6 says. CHANGELOG `## Unreleased` with a "Before you update" note (the image is larger; existing policies do not allow unattended access until an owner turns it on). Website feature line.
- [ ] **Step 3:** `python3 scripts/check-links.py`. Expected: "links ok".
- [ ] **Step 4: Commit** "Notes and decision record for RDP and VNC".

## After the last task

- Run on the VM: server suite, console suite, `smoke.sh`, `e2e-console.sh` with `REMVANTA_E2E_NO_AGENT=1`, `e2e-gateway.sh`, `e2e-linux-app.sh`. All must pass.
- Clean up the VM (containers with volumes, old image copy by ID, the trial folder `_vm/guacd-spike`).
- Not released by this plan: version bump, tag and release wait for the owner.
