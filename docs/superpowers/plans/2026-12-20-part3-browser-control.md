# Control from the browser, and fewer steps (0.3.0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A computer is added to the server once, with one pasted line, and put in a group. From then on everyone in that group uses it from the browser or the desktop app, with nobody at that computer pressing Accept, also after it restarts.

**Why (the owner, 2026-12-20):** he has many computers (Windows Pro and Home, Mac, Linux), mostly at home on one network. He will not walk to a computer to accept a connection. Being in the computer's group is the permission.

**Architecture:** The browser already registers itself as a device and watches over WebRTC (`apps/console/src/viewer/`). This part lets that device send input and clipboard text on the existing `control` and `clipboard` channels, and removes the watch-only rule in its three places (server, `core/crates/engine/src/grant.rs`, `contracts/control.md`). For unattended control the host stops asking for a controller it has met before; it trusts a new server-signed statement about who the user is. Setup shrinks to one pasted line (server address and code together) that also turns on "connect when nobody is here". The apps start with the computer. Quick help moves to a later release.

**Tech Stack:** Go 1.27, PostgreSQL 17, Rust core (libwebrtc), React 19 + TypeScript, WebRTC and WebCrypto in the browser, SwiftUI (Mac app), Playwright.

**Spec:** `docs/superpowers/specs/2026-12-20-browser-first-design.md`, Part 3 and "Settled after a builder's review".

## Global Constraints

- The signed-message vectors in `contracts/vectors/signed-messages.json` do not change. A new message gets a new entry; a test checks that every older entry is byte for byte what it was.
- The grant message (`secure.AuthorizationMessage`, `Grant` in the core, `grantMessage` in the console) stays version 1 and unchanged, so 0.1.x and 0.2.0 apps keep working with a 0.3.0 server.
- A browser can control only apps from 0.3.0 on. With an older app it can still watch, and the page says "Update Remvanta on that computer to control it". The server decides from `devices.agent_version`.
- Unattended is the normal way to connect. It needs all of: the group's policy allows it, the computer's own switch is on (the pasted line turns it on at setup), the user is in the computer's group (or is an owner or admin), and the user has two-step sign-in with a recent proof. The server checks the group and the policy. The computer checks its switch and, from signed data, the user and the recent proof. It never takes an unsigned word.
- After setup nothing needs a person at the computer: no Accept, no first attended session, no switch to flip later, and the app is running again after a restart once its user is signed in. Reaching a computer that waits at its sign-in screen needs a system service and is Part 4; say so honestly.
- A group whose policy does not allow unattended access still works the old way: the person at the computer is asked.
- The console's strict content security policy stays: no inline script or style, no `data:` or `blob:` URLs. The end-to-end tests fail on any console error.
- No typed key, clipboard text or pointer position is ever logged or put in the audit log, on any side.
- Routes are listed in three places (`Handler`, `Routes()`, `contracts/openapi.yaml`). Unknown request fields are refused. Every change and its audit line go in one transaction.
- Two-step sign-in stays required for owner and admin.
- A fresh server's first policy already allows view, control, clipboard and unattended access (done in 0.2.0). Existing servers keep their policies.
- Non-goals: file transfer and sound in the browser, the Tauri helper and its system service (Part 4), quick help for other people (a later release), mobile.
- Plain sentences, no em dashes, in every text a person reads.
- Where things run: server, core and console builds and tests on the VM (`ssh claude-vm`) after rsync. Only the Mac app build and `e2e-core.sh` need the Mac. Windows changes are compile-checked and stay marked "not run on a real PC".

## Review Focus

1. A server that lies: it sends a user statement signed for another session, with an old second step, or none at all, or the computer's switch is off. Expected: the host refuses unattended control each time and says why in its log.
2. A 0.2.0 app as host and a 0.3.0 browser: the server must offer view only and never unattended. Expected: watching works, the page says to update, and the old host never sees a grant it refuses.
3. Keys held down when the browser tab loses focus, is closed, or the connection drops. Expected: the host lets go of every key and button (`release`), and nothing stays pressed.
4. The computer restarts, or its network drops for an hour. Expected: after its user is signed in again the app is running without a click, shows online in the console within a minute, and can be connected to with nobody there. A development build never registers itself to start.
5. Clearing the browser's storage, or more than five browsers for one person. Expected: the browser registers again by itself with no prompt, and the oldest registration is removed.

Each has a test in the task that owns the code (Tasks 2, 3, 5, 7, 8).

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
- Produces: `wire::SessionAuthorized.user_statement: Option<UserStatementWire>` (`role`, `verified_at` as RFC 3339 or absent, `signature`; the session and user ids come from the grant and `user.id`). `grant::UNATTENDED_PROOF_MAX_AGE = 7 days`.
- `judge()` as host, unattended, now needs: `here.hosting && here.unattended_on`; a statement that verifies for this session and this user; and `verified_at` within the max age. Whether that user may use this computer (its group, the policy) is the server's word, which the owner accepted on 2026-12-20. The `pin.hosted` condition is removed, for every kind of controller. A browser peer is no longer limited to `view` and may be unattended under the same rule. Pinning on first use and the changed-key refusal stay.

- [ ] **Step 1:** Rewrite the two tests that pin the old rules and add the new ones, in `grant.rs`:
  - `the_server_cannot_start_an_unattended_session_by_itself`: refused with the switch off; refused with no statement; refused with a statement signed for another session; refused when `verified_at` is 8 days old or absent; accepted for a `technician` with a fresh proof and for an `admin`, with a controller this computer has never met.
  - `a_browser_may_control_what_was_approved`: a browser peer with `view, control, clipboard` is accepted when the person approved those, and refused when the grant holds more than was approved.
  - `a_browser_unattended_follows_the_same_rule`.
- [ ] **Step 2:** Run `REMVANTA_BUILD_JOBS=8 sh scripts/test-core-in-docker.sh`. Expected: the new tests FAIL (compile errors on the new fields first, then assertions).
- [ ] **Step 3:** Implement. Each refusal keeps the `UNATTENDED_REFUSED` prefix and names the failed condition. Run again. Expected: PASS, clippy clean.
- [ ] **Step 4:** Update `docs/core-interface.md`. Commit: "Core: a browser may control, and unattended trusts the server's signed word on the user".

### Task 3: the server lets a browser control

**Files:**
- Modify: `server/internal/api/sessions.go` (`requestSession`, `startUnattended`, `authorizedPayload`), `viewer.go`, `contracts/openapi.yaml`
- Test: `server/internal/api/sessions_test.go`, a new `browser_test.go`

**Interfaces:**
- Consumes: `secure.UserStatementMessage` (Task 1).
- Produces: `session.authorized` payload gains `user_statement: {role, verified_at, signature}` for every session. `Device` JSON gains `control_from_browser: bool` (true when `connection = 'app'` and `agent_version` is 0.3.0 or newer; compare with a small `versionAtLeast(have, want string) bool`). Function `browserMay(hostVersion string, asked []string) []string`.
- Rules in `requestSession` for a controller with platform `browser`: codes `BROWSER_VIEW_ONLY` and the browser branch of `UNATTENDED_NOT_ALLOWED` are removed. With a host older than 0.3.0 the offered capabilities are cut to `view` and `unattended: true` answers 409 `UPDATE_REQUIRED`. A browser never gets `files` or `audio` (not built in the page). Unattended from a browser needs `q.requireRecent()` (step-up), as RDP and VNC do.
- `startUnattended` keeps its conditions (policy, the computer's switch as it reports it, two-step sign-in, a recent proof) for every group member the policy lets connect. Nothing about the controller device is asked.
- When `unattended` is not said in the request, the server chooses: unattended when the policy and the computer's switch allow it, else attended. `unattended: false` asks the person there on purpose. The answer says which it became.
- The desktop apps get the same without a change of their own: the core leaves `unattended` out unless the person chose it, so a group member who connects from the Mac, Windows or Linux app also goes straight in. `e2e-core.sh` checks it with two agents that never met.
- `registerViewer` no longer calls `q.requireRecent()`. Over `maxViewers` it removes the person's oldest viewer (and ends its sessions) and registers the new one. Audit `viewer.registered` stays.

- [ ] **Step 1:** Write failing tests: `TestBrowserControlsAnAppDevice` (view, control, clipboard granted after the host approves; payload carries a statement that verifies with `secure`), `TestBrowserWithAnOlderAppOnlyWatches`, `TestGroupMembersConnectUnattended` (a technician in the group: 201 with step-up, no approval, from a browser the computer never met; without step-up: `STEP_UP_REQUIRED`; not in the group: 404; policy without unattended: the person is asked), `TestUnattendedIsChosenWhenItCan`, `TestViewerRegistersWithoutAPromptAndTheOldestGoes`. Update the older tests that expect `BROWSER_VIEW_ONLY`.
- [ ] **Step 2:** Run `sh scripts/test-server-in-docker.sh`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement, update the contract. Run again. Expected: PASS, gofmt and vet clean, the contract test passes.
- [ ] **Step 4:** Commit: "Server: a browser controls app computers; group members connect with nobody there".

### Task 4: one line to add a computer

**Files:**
- Modify: `core/crates/engine/src/runtime.rs` (`Command::Join`), `core/agent/src/main.rs` (`enroll --line`), `core/crates/ffi` (nothing new: commands are JSON), `docs/core-interface.md`
- Modify: `apps/macos/Sources/` (the setup screens and `AppModel.swift`)
- Modify: `server/internal/api/devices.go` (`createEnrollment` answer), `contracts/openapi.yaml`

**Interfaces:**
- Produces (server): the enrollment answer gains `join_line`: `<public URL>#<enrollment code>`, for example `https://remvanta.example.com#ABCD-EFGH-2345-QRST-UVWX`.
- Produces (core): `Command::Join { line: String, name: Option<String>, unattended: bool }` (`unattended` defaults to true). It splits at the last `#`, runs what `SetServer` does with the left part, then `Enroll` with the right part, then sets the unattended switch as asked. Pasting the line at the computer is the act of the person there that turns the switch on. `name` defaults to the computer's host name. Pure helper `parse_join_line(line: &str) -> Result<(String, String)>` (trims spaces and quotes, refuses a line without `#`, an empty code, and plain http to a host that is not on the own network, like `SetServer`). Errors use the existing events.
- Mac app: the first screen has one field, "Paste the line from your Remvanta console", and one button. The older two-step path stays under "Enter the address and code separately". Under the field, one ticked box: "People in this computer's group can connect when nobody is here". After enrolling, one last screen shows the permissions the Mac still needs, each with its button, and says plainly that these are the only things that need a person here.
- The WinUI and Qt apps get the same one field and ticked box on their first page (they send `Join`). Compile-checked for Windows, run in `e2e-linux-app.sh` for Linux.

- [ ] **Step 1:** Rust tests for `parse_join_line` (good line, spaces and quotes around it, `#` inside the path, no `#`, empty code, http to a public host). Run on the VM. Expected: FAIL, function missing. Implement. Expected: PASS.
- [ ] **Step 2:** Go test `TestEnrollmentGivesAJoinLine` (uses `REMVANTA_PUBLIC_URL`, falls back to the request's own address). Red, implement, green.
- [ ] **Step 3:** Agent: `remvanta-agent enroll --line '<line>'`. `scripts/e2e-core.sh` enrolls its host this way; run it on the Mac with the VM's Docker as the notes describe. Expected: all checks ok.
- [ ] **Step 4:** Mac app screens. Build with `apps/macos/build.sh`, start the Debug app with `REMVANTA_STATE_DIR` against the e2e server, paste a line, and take `screenshots/desktop/macos/06-add.png` and `07-permissions.png`. Then delete `apps/macos/build` and run `cargo clean` in `core/`.
- [ ] **Step 5:** Commit: "One pasted line adds a computer and lets its group connect with nobody there".

### Task 5: the browser's control page

**Files:**
- Create: `apps/console/src/viewer/input.ts` + `input.test.ts`, `apps/console/src/viewer/clipboard.ts` + test
- Modify: `apps/console/src/viewer/watch.ts` (class `Watch` becomes `Session`, file renamed `session.ts`), `store.ts`, `apps/console/src/pages/watch.tsx` (renamed `control.tsx`), `connect.tsx`, `app.tsx`, `device.tsx`, `devices.tsx`, `account.tsx`, `app.css`, `api.ts`

**Interfaces:**
- Consumes: `control_from_browser` on a device, the statement in `session.authorized` (Task 3), the messages in `contracts/control.md` (unchanged: `move`, `button`, `scroll`, `key`, `release`, and the clipboard channel's messages).
- Produces: `input.ts`: `pointerMessage(event, rect): string | null` (fractions 0 to 1, clamped), `wheelMessage(event): string` (lines, clamped to 100), `keyMessage(code: string, down: boolean): string | null` (null for a code the contract refuses), `RELEASE`, and `chord(codes: string[]): string[]` (all down in order, all up in reverse) for the toolbar. `clipboard.ts`: the two message builders and the size check from the contract.
- One route for every kind of computer: `/devices/:id/connect`. `ConnectDevice` shows the RDP/VNC page for `rdp` and `vnc`, and the WebRTC page for `app`. `/devices/:id/watch` redirects there. The button is "Connect" everywhere; a viewer role, or an older app, gets "Watch".
- The page: asks for view, control and clipboard (what the policy and the role allow) and lets the server choose: it goes straight in when nobody needs to be asked, and says "Waiting for someone at that computer" when the policy wants that. The device list and page show which it will be ("Nobody is asked" or "Someone there is asked"). Toolbar: Send keys (Ctrl+Alt+Del, Windows key, Alt+Tab; Ctrl+Alt+Del is left out for a Windows host, which ignores it when injected), Send text, Full screen, the screen chooser. Click the picture to type there; Ctrl+Alt+Shift gives the keyboard back, as on the RDP page. In full screen, `navigator.keyboard.lock()` is called where it exists. `release` is sent on blur, on `pagehide`, when the keyboard is given back, and before the session ends.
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

### Task 7: the apps start with the computer

**Files:**
- Modify: `apps/macos/Sources/` (Settings and a small `LoginItem.swift`), `apps/windows/` (Settings page, a `StartWithWindows.cs`), `apps/windows/installer/remvanta.nsi` (remove the entry on uninstall), `apps/linux/src/` and `qml/` (Settings, an autostart file)
- Modify: `core/crates/engine/src/runtime.rs` only if Step 1 finds the reconnect lacking

**Interfaces:**
- Each app gets a Settings switch "Start Remvanta when I sign in to this computer", on by default once the computer is enrolled, and started without a window (it lives in the menu bar or tray).
  - Mac: `SMAppService.mainApp.register()` and `unregister()`.
  - Windows: the value `Remvanta` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, pointing at the installed exe with `--background`.
  - Linux: `~/.config/autostart/remvanta.desktop` with `Exec=<the AppImage's own path> --background` (`$APPIMAGE`).
- A development build never registers and never removes the installed app's entry (`#if DEBUG`, `REMVANTA_DEV`): these entries are keyed by the app's name and shared with the installed app.
- This starts the app when its user signs in. A computer that restarted and waits at its sign-in screen is not reachable yet: that needs a system service, which comes with the Tauri helper in Part 4. The app's setup screen and the README say so, and suggest automatic sign-in for a computer that must come back by itself today.

- [ ] **Step 1:** Core test with the existing harness: the signaling connection is cut for a while and the server comes back; the device is online again without a command, and a session can start. If it fails, fix the reconnect loop (retry forever, at most 30 seconds apart). Extend `scripts/e2e-core.sh`: stop the server container for 40 seconds, start it, expect "online" and a session with nobody approving.
- [ ] **Step 2:** Linux: `e2e-linux-app.sh` checks that the release-flavoured app writes the autostart file when enrolled, removes it when the switch is turned off, and that a dev build writes none.
- [ ] **Step 3:** Mac and Windows code. Mac: check by hand in the Debug build that nothing is registered, and state in the report that the release behaviour is unproven until a release is installed. Windows: compile check only.
- [ ] **Step 4:** Commit: "The apps start with the computer and come back by themselves".

### Task 8: the proof in a real browser

**Files:**
- Create: `scripts/e2e-browser-control.sh`, `apps/console/e2e/control.spec.ts`
- Modify: `.github/workflows/ci.yml` (`linux-app` job, which already builds the core in the build image), `apps/console/e2e/console.spec.ts`

- The script runs on Linux with no Mac: it starts the image, builds `remvanta-agent` in the `remvanta-linux-build` image (volumes `remvanta-linux-target`, `remvanta-linux-cargo`), and runs agents in that image on the host network: `host --test-pattern --input-log <file>` joined with a line, and a second one that never approves. The browser runs like `e2e-gateway.sh` (on the host, or with `REMVANTA_E2E_BROWSER_IMAGE`). Ports 18089 and the relay's; names start with `remvanta-e2e-bc`.
- The test: add a computer with the pasted line; Connect; the agent approves; the picture has more than one colour; a click, a typed word and a wheel turn arrive in the input log with the right values; "Send keys" writes the chord; text sent arrives in `--clipboard-file`; the keyboard is given back with Ctrl+Alt+Shift and `release` is in the log; closing the tab ends the session and logs `release`. Then the main case: Connect to the second agent, which was joined with the line and never approves: the picture comes with nobody asked, the session is marked "Nobody was asked" in the list and the audit log. An invited technician in the same group connects the same way from a fresh browser profile; one outside the group does not see the computer. With the policy's unattended switch turned off, the page waits for someone there. No console error at any point.
- `console.spec.ts`: the watch block becomes a short control check, or is removed in favour of this test. `screenshots/web/14-watch.png` is replaced by `14-control.png`, and `19-add-computer.png` is added.

- [ ] **Step 1:** Write the script and the spec, run on the VM: `sh scripts/e2e-browser-control.sh remvanta:test`. Fix what it finds, each fault with a failing unit test first where one can be written.
- [ ] **Step 2:** Run the whole set again: server, core and console suites, `smoke.sh`, `e2e-console.sh`, `e2e-gateway.sh`, `e2e-linux-app.sh`, and on the Mac `e2e-core.sh` (with the Mac app) and `e2e-linux.sh`. Expected: all pass. Shellcheck and actionlint clean.
- [ ] **Step 3:** Commit: "End to end: a browser controls app computers with nobody there".

### Task 9: decisions and documents

**Files:** `docs/adr/0012-browser-controls.md` (replaces 0009), `docs/adr/0013-unattended-trusts-the-server.md` (replaces the pinned-controller rule of 0008), `docs/adr/README.md`, the status lines of 0008 and 0009, `contracts/control.md`, `docs/security/peer-binding.md`, `README.md`, `CHANGELOG.md`, `SECURITY.md`, `Website/index.html`, `screenshots/`

- ADR 0013 says plainly what is given up: who the user is, and whether they may use a computer, comes from the server. Someone who takes over the server, or the sign-in of anyone in a group, can control every computer of that group whose switch is on. The owner accepted this on 2026-12-20 and asked for group membership to be the permission.
- README: the "consent-based" line and "Why Remvanta" change: being in a computer's group is the permission; a policy can still make the person there be asked. "Watch from a browser" becomes control. A short section "Set a computer up once" (the line, the permissions, starting with the computer, automatic sign-in). "What has been tested" and "Known limitations" updated honestly (injected Ctrl+Alt+Del on Windows, no files or sound in the browser, a computer at its sign-in screen after a restart is not reachable until 0.4.0).
- CHANGELOG `## Unreleased` with a "Before you update" note: update the apps to 0.3.0 to control them from a browser; connecting with nobody there no longer needs a first attended session, and everyone in the computer's group can do it when the policy allows; on a computer set up before 0.3.0, turn on "connect when nobody is here" in the app once.
- [ ] **Step 1:** Write them, `python3 scripts/check-links.py`. Commit: "Decisions and documents for browser control".

---

## Calls made in this plan, for the owner to check

1. Being in a computer's group is the permission to use it with nobody there, when the group's policy allows it. The person still needs two-step sign-in; the server asks a browser for a fresh proof each time, and the computer accepts a proof up to 7 days old.
2. The pasted line turns on "connect when nobody is here" by default. The box can be unticked at setup.
3. A computer set up before 0.3.0 keeps its switch as it is. Turning it on there is one last click at that computer.
4. The apps start when their user signs in. A computer waiting at its sign-in screen after a restart is reachable only from 0.4.0 (system service). Until then: automatic sign-in on that computer, or RDP where the server reaches it.
5. The "Ctrl+Alt+Del" button is left out for Windows computers, because Windows ignores it when an app sends it.
6. Quick help for other people moves to a later release.
7. A sixth browser for one person replaces the oldest one without asking. The browser registers itself the first time a session is asked for.
