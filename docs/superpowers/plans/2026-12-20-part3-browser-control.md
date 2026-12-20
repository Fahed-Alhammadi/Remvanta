# Control from the browser, and fewer steps (0.3.0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A person signed in to the console clicks a computer that runs the Remvanta app and controls it in the browser, adds a new computer by pasting one line into the app, and helps someone once with a short code.

**Architecture:** The browser already registers itself as a device and watches over WebRTC (`apps/console/src/viewer/`). This part lets that device send input and clipboard text on the existing `control` and `clipboard` channels, and removes the watch-only rule in its three places (server, `core/crates/engine/src/grant.rs`, `contracts/control.md`). For unattended control the host stops asking for a controller it has met before; it trusts a new server-signed statement about who the user is. Setup shrinks to one pasted line (server address and code together). Quick help is a temporary device with no group that lives 10 minutes.

**Tech Stack:** Go 1.27, PostgreSQL 17, Rust core (libwebrtc), React 19 + TypeScript, WebRTC and WebCrypto in the browser, SwiftUI (Mac app), Playwright.

**Spec:** `docs/superpowers/specs/2026-12-20-browser-first-design.md`, Part 3 and "Settled after a builder's review".

## Global Constraints

- The signed-message vectors in `contracts/vectors/signed-messages.json` do not change. A new message gets a new entry; a test checks that every older entry is byte for byte what it was.
- The grant message (`secure.AuthorizationMessage`, `Grant` in the core, `grantMessage` in the console) stays version 1 and unchanged, so 0.1.x and 0.2.0 apps keep working with a 0.3.0 server.
- A browser can control only apps from 0.3.0 on. With an older app it can still watch, and the page says "Update Remvanta on that computer to control it". The server decides from `devices.agent_version`.
- Unattended control needs all of: the policy allows it, the host's own switch is on, the user has two-step sign-in with a recent proof, and the user is the one who added that computer or an owner or admin. The host checks the last three itself from signed data. It never takes an unsigned word for them.
- Quick help is attended only, never unattended, never in the device list of anyone but the helper, and gone with its key when the session ends or after 10 minutes.
- The console's strict content security policy stays: no inline script or style, no `data:` or `blob:` URLs. The end-to-end tests fail on any console error.
- No typed key, clipboard text or pointer position is ever logged or put in the audit log, on any side.
- Routes are listed in three places (`Handler`, `Routes()`, `contracts/openapi.yaml`). Unknown request fields are refused. Every change and its audit line go in one transaction.
- Two-step sign-in stays required for owner and admin.
- A fresh server's first policy already allows view, control, clipboard and unattended access (done in 0.2.0). Existing servers keep their policies.
- Non-goals: file transfer and sound in the browser, the Tauri helper (Part 4), changing the WinUI and Qt apps beyond what the shared core gives them, mobile.
- Plain sentences, no em dashes, in every text a person reads.
- Where things run: server, core and console builds and tests on the VM (`ssh claude-vm`) after rsync. Only the Mac app build and `e2e-core.sh` need the Mac. Windows changes are compile-checked and stay marked "not run on a real PC".

## Review Focus

1. A server that lies: it sends a user statement signed for another session, for a plain user who did not add the computer, with an old second step, or none at all. Expected: the host refuses unattended control each time and says why in its log.
2. A 0.2.0 app as host and a 0.3.0 browser: the server must offer view only and never unattended. Expected: watching works, the page says to update, and the old host never sees a grant it refuses.
3. Keys held down when the browser tab loses focus, is closed, or the connection drops. Expected: the host lets go of every key and button (`release`), and nothing stays pressed.
4. A quick-help code typed wrong many times, or by two people at once. Expected: rate limited like sign-in; the first right claim wins; the second gets "not found".
5. Clearing the browser's storage, or more than five browsers for one person. Expected: the browser registers again by itself with no prompt, and the oldest registration is removed.

Each has a test in the task that owns the code (Tasks 2, 3, 5, 7).

---

### Task 1: the signed user statement

**Files:**
- Modify: `server/internal/secure/` (the file that holds `AuthorizationMessage`), its test, `contracts/vectors/signed-messages.json`, `docs/security/peer-binding.md`
- Modify: `core/crates/protocol/src/` (next to `Grant`), its vector test
- Modify: `apps/console/src/viewer/protocol.ts`, `protocol.test.ts`

**Interfaces:**
- Produces (Go): `secure.UserStatementMessage(session uuid.UUID, user uuid.UUID, role string, verifiedAt uint64) []byte`. Fields, length-prefixed like the others: label `remvanta/user/v1`, session id (16 bytes), user id (16 bytes), role (`owner`, `admin`, `technician`, `viewer` or `auditor`, as text), second-step time as 8 bytes big-endian Unix seconds (0 = never).
- Produces (Rust): `protocol::UserStatement { session_id, user_id, role, verified_at }` with `message(&self) -> Vec<u8>` and `verify(&self, signing_key: &str, signature: &str) -> Result<()>`.
- Produces (TS): `userStatementMessage(s: UserStatement): Bytes` (the browser only needs it for the vector test and to show who it is).

- [ ] **Step 1:** Write the Go test `TestUserStatementVector`: build the message for fixed ids, role `admin`, time 1797000000, compare with a new `user_statement.message_hex` in the vectors file, and verify `user_statement.signature` with the test signing key. Add `TestOlderVectorsAreUntouched`: the SHA-256 of the file with the `user_statement` entry removed equals a constant taken from `git show HEAD:contracts/vectors/signed-messages.json`.
- [ ] **Step 2:** Run `sh scripts/test-server-in-docker.sh -run 'TestUserStatement|TestOlderVectors' ./internal/secure/`. Expected: FAIL, `UserStatementMessage` undefined.
- [ ] **Step 3:** Implement it, write the one new entry with `REMVANTA_WRITE_VECTORS=1` (it must add, never rewrite), run again. Expected: PASS.
- [ ] **Step 4:** Rust test `user_statement_matches_the_vector` and vitest `user statement matches the vector`, each red first (`REMVANTA_BUILD_JOBS=8 sh scripts/test-core-in-docker.sh`, `sh scripts/test-console-in-docker.sh`), then implement, then green.
- [ ] **Step 5:** Describe the message in `docs/security/peer-binding.md`. Commit: "Protocol: a server-signed statement of who the user is".

### Task 2: the host's new rules (core)

**Files:**
- Modify: `core/crates/engine/src/grant.rs`, `store.rs` (`Identity`), `runtime.rs` (enroll, `add_this_device`, the call to `judge`), `core/crates/protocol/src/wire.rs`
- Modify: `docs/core-interface.md`

**Interfaces:**
- Consumes: `protocol::UserStatement` (Task 1).
- Produces: `wire::SessionAuthorized.user_statement: Option<UserStatementWire>` (`role`, `verified_at` as RFC 3339 or absent, `signature`; the session and user ids come from the grant and `user.id`). `Identity.added_by: Option<Uuid>`, set from the enroll answer's `added_by`. `Here.added_by: Option<Uuid>`. `grant::UNATTENDED_PROOF_MAX_AGE = 7 days`.
- `judge()` as host, unattended, now needs: `here.hosting && here.unattended_on`; a statement that verifies for this session and this user; `verified_at` within the max age; and `role` is `owner` or `admin`, or `user.id == here.added_by`. The `pin.hosted` condition is removed, for every kind of controller. A browser peer is no longer limited to `view` and may be unattended under the same rule. Pinning on first use and the changed-key refusal stay.
- An install enrolled before 0.3.0 has no `added_by`: only an owner or admin passes. That is said in the refusal text and in the changelog.

- [ ] **Step 1:** Rewrite the two tests that pin the old rules and add the new ones, in `grant.rs`:
  - `the_server_cannot_start_an_unattended_session_by_itself`: refused with the switch off; refused with no statement; refused with a statement signed for another session; refused for a `technician` who is not `added_by`; refused when `verified_at` is 8 days old or absent; accepted for the adder; accepted for an `admin`.
  - `a_browser_may_control_what_was_approved`: a browser peer with `view, control, clipboard` is accepted when the person approved those, and refused when the grant holds more than was approved.
  - `a_browser_unattended_follows_the_same_rule` and `an_older_enrollment_trusts_only_owner_and_admin`.
- [ ] **Step 2:** Run `REMVANTA_BUILD_JOBS=8 sh scripts/test-core-in-docker.sh`. Expected: the new tests FAIL (compile errors on the new fields first, then assertions).
- [ ] **Step 3:** Implement. Each refusal keeps the `UNATTENDED_REFUSED` prefix and names the failed condition. Run again. Expected: PASS, clippy clean.
- [ ] **Step 4:** Update `docs/core-interface.md` (the `state` event gains `added_by` as a boolean "this computer remembers who added it"). Commit: "Core: a browser may control, and unattended trusts the server's signed word on the user".

### Task 3: the server lets a browser control

**Files:**
- Create: `server/internal/api/migrations/0009_added_by.sql` (`devices.added_by uuid NULL REFERENCES users(id) ON DELETE SET NULL`; filled for existing rows from `enrollment_tokens.issued_by` where known)
- Modify: `server/internal/api/sessions.go` (`requestSession`, `startUnattended`, `authorizedPayload`), `viewer.go`, `devices.go` (`agentEnroll` answers `added_by`; the add-this-device path sets it), `contracts/openapi.yaml`
- Test: `server/internal/api/sessions_test.go`, a new `browser_test.go`

**Interfaces:**
- Consumes: `secure.UserStatementMessage` (Task 1).
- Produces: `session.authorized` payload gains `user_statement: {role, verified_at, signature}` for every session. `Device` JSON gains `control_from_browser: bool` (true when `connection = 'app'` and `agent_version` is 0.3.0 or newer; compare with a small `versionAtLeast(have, want string) bool`). Function `browserMay(hostVersion string, asked []string) []string`.
- Rules in `requestSession` for a controller with platform `browser`: codes `BROWSER_VIEW_ONLY` and the browser branch of `UNATTENDED_NOT_ALLOWED` are removed. With a host older than 0.3.0 the offered capabilities are cut to `view` and `unattended: true` answers 409 `UPDATE_REQUIRED`. A browser never gets `files` or `audio` (not built in the page). Unattended from a browser needs `q.requireRecent()` (step-up), as RDP and VNC do.
- `startUnattended`: the condition "the host has met this controller" is not the server's to check and stays out; the server adds: the user is `added_by` of the host, or owner or admin, else 403 `UNATTENDED_NOT_ALLOWED` with the text "Only the person who added this computer, an owner or an admin can connect when nobody is there."
- `registerViewer` no longer calls `q.requireRecent()`. Over `maxViewers` it removes the person's oldest viewer (and ends its sessions) and registers the new one. Audit `viewer.registered` stays.

- [ ] **Step 1:** Write failing tests: `TestBrowserControlsAnAppDevice` (view, control, clipboard granted after the host approves; payload carries a statement that verifies with `secure`), `TestBrowserWithAnOlderAppOnlyWatches`, `TestUnattendedNeedsTheAdderOrAnAdmin` (technician who did not add: 403; the adder: 201 with step-up; without step-up: `STEP_UP_REQUIRED`), `TestViewerRegistersWithoutAPromptAndTheOldestGoes`, `TestEnrollAnswersWhoAddedIt`. Update the older tests that expect `BROWSER_VIEW_ONLY`.
- [ ] **Step 2:** Run `sh scripts/test-server-in-docker.sh`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement, update the contract. Run again. Expected: PASS, gofmt and vet clean, the contract test passes.
- [ ] **Step 4:** Commit: "Server: a browser controls app computers; unattended for the adder, owners and admins".

### Task 4: one line to add a computer

**Files:**
- Modify: `core/crates/engine/src/runtime.rs` (`Command::Join`), `core/agent/src/main.rs` (`enroll --line`), `core/crates/ffi` (nothing new: commands are JSON), `docs/core-interface.md`
- Modify: `apps/macos/Sources/` (the setup screens and `AppModel.swift`)
- Modify: `server/internal/api/devices.go` (`createEnrollment` answer), `contracts/openapi.yaml`

**Interfaces:**
- Produces (server): the enrollment answer gains `join_line`: `<public URL>#<enrollment code>`, for example `https://remvanta.example.com#ABCD-EFGH-2345-QRST-UVWX`.
- Produces (core): `Command::Join { line: String, name: Option<String> }`. It splits at the last `#`, runs what `SetServer` does with the left part, then `Enroll` with the right part. `name` defaults to the computer's host name. Pure helper `parse_join_line(line: &str) -> Result<(String, String)>` (trims spaces and quotes, refuses a line without `#`, an empty code, and plain http to a host that is not on the own network, like `SetServer`). Errors use the existing events.
- Mac app: the first screen has one field, "Paste the line from your Remvanta console", and one button. The older two-step path stays under "Enter the address and code separately". After enrolling, one last screen asks once "Let me connect when nobody is here" with On and Off, which sets the unattended switch; it also shows the permissions the Mac still needs.

- [ ] **Step 1:** Rust tests for `parse_join_line` (good line, spaces and quotes around it, `#` inside the path, no `#`, empty code, http to a public host). Run on the VM. Expected: FAIL, function missing. Implement. Expected: PASS.
- [ ] **Step 2:** Go test `TestEnrollmentGivesAJoinLine` (uses `REMVANTA_PUBLIC_URL`, falls back to the request's own address). Red, implement, green.
- [ ] **Step 3:** Agent: `remvanta-agent enroll --line '<line>'`. `scripts/e2e-core.sh` enrolls its host this way; run it on the Mac with the VM's Docker as the notes describe. Expected: all checks ok.
- [ ] **Step 4:** Mac app screens. Build with `apps/macos/build.sh`, start the Debug app with `REMVANTA_STATE_DIR` against the e2e server, paste a line, and take `screenshots/desktop/macos/06-add.png` and `07-unattended-question.png`. Then delete `apps/macos/build` and run `cargo clean` in `core/`.
- [ ] **Step 5:** Commit: "One pasted line adds a computer; the Mac asks once about unattended access".

### Task 5: the browser's control page

**Files:**
- Create: `apps/console/src/viewer/input.ts` + `input.test.ts`, `apps/console/src/viewer/clipboard.ts` + test
- Modify: `apps/console/src/viewer/watch.ts` (class `Watch` becomes `Session`, file renamed `session.ts`), `store.ts`, `apps/console/src/pages/watch.tsx` (renamed `control.tsx`), `connect.tsx`, `app.tsx`, `device.tsx`, `devices.tsx`, `account.tsx`, `app.css`, `api.ts`

**Interfaces:**
- Consumes: `control_from_browser` on a device, the statement in `session.authorized` (Task 3), the messages in `contracts/control.md` (unchanged: `move`, `button`, `scroll`, `key`, `release`, and the clipboard channel's messages).
- Produces: `input.ts`: `pointerMessage(event, rect): string | null` (fractions 0 to 1, clamped), `wheelMessage(event): string` (lines, clamped to 100), `keyMessage(code: string, down: boolean): string | null` (null for a code the contract refuses), `RELEASE`, and `chord(codes: string[]): string[]` (all down in order, all up in reverse) for the toolbar. `clipboard.ts`: the two message builders and the size check from the contract.
- One route for every kind of computer: `/devices/:id/connect`. `ConnectDevice` shows the RDP/VNC page for `rdp` and `vnc`, and the WebRTC page for `app`. `/devices/:id/watch` redirects there. The button is "Connect" everywhere; a viewer role, or an older app, gets "Watch".
- The page: asks for view, control and clipboard (what the policy and the role allow). A second button "Connect without asking" is shown when the device reports unattended on, the policy allows it and the person is the adder, an owner or an admin. Toolbar: Send keys (Ctrl+Alt+Del, Windows key, Alt+Tab; Ctrl+Alt+Del is left out for a Windows host, which ignores it when injected), Send text, Full screen, the screen chooser. Click the picture to type there; Ctrl+Alt+Shift gives the keyboard back, as on the RDP page. In full screen, `navigator.keyboard.lock()` is called where it exists. `release` is sent on blur, on `pagehide`, when the keyboard is given back, and before the session ends.
- The browser registers itself when a session is first asked for, with no dialog. "Browsers that can watch" on the Account page becomes "Browsers".

- [ ] **Step 1:** Vitest for `input.ts` and `clipboard.ts` (corner and out-of-range positions, wheel clamping, a key code longer than 32 characters or with other characters gives null, the chord order). Run `sh scripts/test-console-in-docker.sh`. Expected: FAIL, modules missing. Implement. Expected: PASS.
- [ ] **Step 2:** Wire the page. `pnpm typecheck` and the build pass on the VM. The proof in a real browser is Task 8.
- [ ] **Step 3:** Commit: "Console: control a computer from the browser".

### Task 6: "Add a computer" in one step

**Files:**
- Modify: `apps/console/src/pages/devices.tsx` (the app branch of `AddDevice`), `apps/console/src/format.ts`

- The dialog's first choice becomes "Install the Remvanta app". It shows three download links (fixed addresses of the latest release: `Remvanta-...-macos-arm64.zip`, `...-x64-Setup.exe`, `...-x86_64.AppImage`, taken from one constant; the link text is the system's name and the page suggests the one that matches this browser's system), then the `join_line` in a copy box with "Paste this line into the app. It works once and expires in 10 minutes.", and the group selector above it. The dialog closes by itself when the device appears in the list (poll `GET /devices` every 3 seconds while open).
- [ ] **Step 1:** Vitest for the small pure helper `suggestedDownload(userAgent: string)`. Red, implement, green.
- [ ] **Step 2:** Update `e2e/console.spec.ts` `enrollmentCode()` to read the code out of the join line. Commit: "Console: a download and one line to add a computer".

### Task 7: quick help

**Files:**
- Create: `server/internal/api/migrations/0010_quick_help.sql`, `server/internal/api/help.go`, `help_test.go`
- Modify: `http.go`, `sessions.go`, `settings.go` (general: `help_for_everyone bool`, default false), `contracts/openapi.yaml`
- Modify: `core/crates/engine/src/runtime.rs` (`Command::HelpStart`, `Command::HelpStop`, event `help`), `core/agent/src/main.rs` (`help`), `apps/macos/Sources/`
- Create: `apps/console/src/pages/help.tsx` (signed in: "Help someone"), and the public page `/help` in the console's sign-in shell

**Interfaces:**
- Migration: `devices.help_code_hash bytea NULL`, `devices.help_expires_at timestamptz NULL`, `devices.helper_user_id uuid NULL`; `devices.group_id` and `sessions.policy_id` become nullable; a check constraint says a device without a group is a browser viewer or a help device.
- `POST /agent/help` (public, rate limited per address, at most 20 waiting help devices per server): body `{name, platform, public_key, agent_version}`; makes a help device and answers `{device_id, code, expires_at}`. The code is 9 digits shown as `123-456-789`; only its hash is stored. The app then signs in as that device in the usual way.
- `POST /help/claim` (owner and admin; everyone when the setting says so; rate limited like sign-in under `help:<user id>`): body `{code}`; binds the device to the caller and answers the device. A wrong code and a used code both answer 404.
- A session with a help device: attended only (`unattended` refused with `UNATTENDED_NOT_ALLOWED`), offered capabilities view, control and clipboard, 60 minutes at most, no policy. Only `helper_user_id` sees the device or may ask for it. When the session ends, or at `help_expires_at` with no session running, `sweep()` revokes the device and deletes its key. Audit: `help.started`, `help.claimed`, and the usual session lines.
- Core: `HelpStart { line }` where the line is `<server>#help` from the public page. It uses a separate state folder inside the app's own (`help/`) so a computer that is already enrolled keeps its enrollment. Event `help { state: "waiting" | "claimed" | "ended" | "failed", code, expires_at }`. The Allow window is the normal one.
- Public page `/help`: the three downloads and the line `<server>#help` to paste, with two sentences on what will happen. No sign-in, no data from the server beyond its name.

- [ ] **Step 1:** Go tests in `help_test.go`: the whole path with a simulated device; a wrong code is 404 and counts in the limiter; a second claim is 404; an technician is refused unless the setting is on; `unattended` is refused; another admin does not see the device; `sweep()` after 10 minutes removes an unclaimed one; the device and its key are gone after the session ends; the 21st waiting device is refused with 429. Red first, then implement, then the whole suite green.
- [ ] **Step 2:** Core: tests for the separate state folder and the `help` events with the existing lying-server harness where it fits. Agent `remvanta-agent help --line <line> --approve --test-pattern` for the end-to-end test.
- [ ] **Step 3:** Console pages and the Mac app's "Get help" window (it shows the code large, the time left, and Stop). Commit: "Quick help: a ten-minute code, one attended session, nothing left behind".

### Task 8: the proof in a real browser

**Files:**
- Create: `scripts/e2e-browser-control.sh`, `apps/console/e2e/control.spec.ts`
- Modify: `.github/workflows/ci.yml` (`linux-app` job, which already builds the core in the build image), `apps/console/e2e/console.spec.ts`

- The script runs on Linux with no Mac: it starts the image, builds `remvanta-agent` in the `remvanta-linux-build` image (volumes `remvanta-linux-target`, `remvanta-linux-cargo`), and runs agents in that image on the host network: `host --test-pattern --input-log <file>` joined with a line, a second one with `--unattended`, and `help --line`. The browser runs like `e2e-gateway.sh` (on the host, or with `REMVANTA_E2E_BROWSER_IMAGE`). Ports 18089 and the relay's; names start with `remvanta-e2e-bc`.
- The test: add a computer with the pasted line; Connect; the agent approves; the picture has more than one colour; a click, a typed word and a wheel turn arrive in the input log with the right values; "Send keys" writes the chord; text sent arrives in `--clipboard-file`; the keyboard is given back with Ctrl+Alt+Shift and `release` is in the log; closing the tab ends the session and logs `release`. Then "Connect without asking" to the second agent: step-up asked, session marked unattended in the list and the audit log. Then an invited technician who did not add it is refused with the plain text. Then quick help end to end: code typed, Allow, control, session ended, device gone from every list. No console error at any point.
- `console.spec.ts`: the watch block becomes a short control check, or is removed in favour of this test. `screenshots/web/14-watch.png` is replaced by `14-control.png`, and `19-add-computer.png`, `20-help-someone.png` are added.

- [ ] **Step 1:** Write the script and the spec, run on the VM: `sh scripts/e2e-browser-control.sh remvanta:test`. Fix what it finds, each fault with a failing unit test first where one can be written.
- [ ] **Step 2:** Run the whole set again: server, core and console suites, `smoke.sh`, `e2e-console.sh`, `e2e-gateway.sh`, `e2e-linux-app.sh`, and on the Mac `e2e-core.sh` (with the Mac app) and `e2e-linux.sh`. Expected: all pass. Shellcheck and actionlint clean.
- [ ] **Step 3:** Commit: "End to end: a browser controls an app computer, unattended and quick help".

### Task 9: decisions and documents

**Files:** `docs/adr/0012-browser-controls.md` (replaces 0009), `docs/adr/0013-unattended-trusts-the-server.md` (replaces the pinned-controller rule of 0008), `docs/adr/0014-quick-help.md`, `docs/adr/README.md`, the status lines of 0008 and 0009, `contracts/control.md`, `docs/security/peer-binding.md`, `README.md`, `CHANGELOG.md`, `SECURITY.md`, `Website/index.html`, `screenshots/`

- ADR 0013 says plainly what is given up: who the user is comes from the server, so someone who takes over the server or an owner's sign-in can control every computer whose switch is on. The owner accepted this on 2026-12-20.
- README: the "consent-based" line and "Why Remvanta" change: consent applies to app computers that are not set up as unattended. "Watch from a browser" becomes control. A short "Help someone once" section. "What has been tested" and "Known limitations" updated honestly (injected Ctrl+Alt+Del on Windows, no files or sound in the browser, the WinUI and Qt apps keep their two-field setup until 0.4.0).
- CHANGELOG `## Unreleased` with a "Before you update" note: update the apps to 0.3.0 to control them from a browser; unattended access no longer needs a first attended session, and is limited to the person who added the computer, owners and admins; computers enrolled before 0.3.0 accept only owners and admins until enrolled again.
- [ ] **Step 1:** Write them, `python3 scripts/check-links.py`. Commit: "Decisions and documents for browser control".

---

## Calls made in this plan, for the owner to check

1. The host accepts unattended control for a second step up to 7 days old (the same limit the apps use today). The server asks a browser for a fresh one each time.
2. A computer enrolled before 0.3.0 does not know who added it, so only owners and admins get unattended control there until it is enrolled again.
3. The Windows and Linux apps get browser control through the shared core, but keep today's two-field setup. The one pasted line comes to them with the Tauri helper in 0.4.0.
4. The "Ctrl+Alt+Del" button is left out for Windows hosts, because Windows ignores it when an app sends it. RDP is the way to reach a Windows sign-in screen.
5. Quick help uses a 9-digit code, one session of at most 60 minutes, and at most 20 waiting requests per server.
6. A sixth browser for one person replaces the oldest one without asking.
7. The browser registers itself the first time a session is asked for, not at sign-in, so people who never connect (auditors, for example) get no browser entry. There is no prompt either way.
