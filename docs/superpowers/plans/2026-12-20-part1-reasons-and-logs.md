# Part 1 (0.1.2): Say Why a Session Ended, and Write Logs: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every ended session shows its real reason on both computers and in the console, and every app writes a log file the owner can send.

**Architecture:** The side that stops a session puts a short code (the "detail") in `session.end`. The server checks it against a fixed list, stores it next to `end_reason`, and passes it on in `session.ended`. The core turns reason and detail into one final reason and reports a session's end exactly once. A small logger in the core writes to the state folder.

**Tech Stack:** Rust core (`core/crates/engine`), Go server (`server/internal/api`), React console, SwiftUI Mac app, and the current WinUI and Qt apps (text changes only; they are retired in 0.4.0).

**Spec:** `docs/superpowers/specs/2026-12-20-browser-first-design.md`, "Part 1".

## Global Constraints

- The detail is one of a fixed list of codes, never free text. Anything else is stored as `unknown`.
- Logs never contain tokens, keys, passwords, clipboard text, file names, typed keys or message payloads.
- A 0.1.1 app with a 0.1.2 server, and a 0.1.2 app with a 0.1.1 server, must still end sessions normally (they just show the generic text).
- `contracts/vectors/` does not change. The FFI ABI version stays 1.
- No new dependency. If one turns out to be needed, look up its newest stable version first.
- Where things run: core, server and console tests on the VM after rsync (`scripts/test-core-in-docker.sh`, `test-server-in-docker.sh`, `test-console-in-docker.sh`); the Mac app and `e2e-core.sh` on the Mac with `DOCKER_HOST=ssh://claude-vm`. Clean up after each test as `CLAUDE.md` says.
- Commit locally after each task. Do not push or tag: the owner releases.
- Text shown to people is plain and short, with no em dashes.

## The detail codes (used by every task)

`lease_expired`, `peer_unverified`, `unattended_refused`, `connection_failed`, `connection_lost`, `permission_missing`, `capture_failed`, `app_closed`, `unenrolled`, `unattended_off`, `unknown`. No detail (absent or empty) means a person pressed Stop.

Text for the person, the same in every app:

| Code | Text |
|---|---|
| `capture_failed` | The other computer could not capture its screen. |
| `unattended_off` | Connections with nobody there were turned off on that computer. |
| `unenrolled` | That computer was removed from the server. |
| `unknown` | The session ended for a reason this version does not know. |
| the others | the text each app already has for the reason of the same name |

## Review Focus

1. A 0.1.2 app ends a session against a 0.1.1 server (which ignores the payload): the session still ends on both sides. Test in Task 2 (`TestEndWithoutDetailStillEnds`) and by reading `signal.go` at 0.1.1: the payload of `session.end` is not parsed there.
2. A hostile or broken peer sends a 10 000 character or non-string detail: stored as `unknown`, nothing else changes. Test in Task 2.
3. Both sides stop at the same moment with different details: the first one the server sees is kept; neither app shows two endings. Tests in Tasks 1 and 2.
4. The state folder is read-only or the disk is full: the app runs and sessions work; logging just stops. Test in Task 4.
5. A secret reaches a log line through an error text (a URL with a token, a relay password): the end-to-end run greps the log for the test's device token, access token and relay credential and fails on a hit. Test in Task 7.

---

### Task 1: The core decides one final reason and reports an end once

**Files:**
- Create: `core/crates/engine/src/ending.rs`
- Modify: `core/crates/engine/src/lib.rs` (add `mod ending;`), `core/crates/engine/src/runtime.rs`

**Interfaces:**
- Produces: `ending::DETAILS: &[&str]` (the list above); `ending::final_reason(reason: &str, detail: &str) -> String`; `ending::Closed` with `fn note(&mut self, id: Uuid)` and `fn seen(&self, id: Uuid) -> bool` (remembers the last 64 sessions this computer closed itself); in `runtime.rs` a private `fn end(&mut self, id: Uuid, detail: &str)`.

- [ ] **Step 1: Write the failing tests** in `ending.rs`:

```rust
#[test] fn a_known_detail_wins_over_the_servers_generic_reason() {
    assert_eq!(final_reason("ended_by_host", "capture_failed"), "capture_failed");
}
#[test] fn no_detail_keeps_the_reason() {
    assert_eq!(final_reason("ended_by_host", ""), "ended_by_host");
    assert_eq!(final_reason("max_duration", ""), "max_duration");
}
#[test] fn a_detail_never_replaces_a_reason_the_server_decided() {
    // Only the two "an endpoint stopped it" reasons take a detail.
    assert_eq!(final_reason("device_revoked", "capture_failed"), "device_revoked");
}
#[test] fn an_unlisted_detail_is_unknown() {
    assert_eq!(final_reason("ended_by_host", "rm -rf"), "unknown");
}
#[test] fn closed_remembers_64_and_forgets_the_oldest() { /* note 65 ids; first is not seen, last is */ }
```

- [ ] **Step 2: Run** `REMVANTA_BUILD_JOBS=8 sh scripts/test-core-in-docker.sh` on the VM. Expected: fails to compile, `ending` not found.
- [ ] **Step 3: Implement `ending.rs`** to pass them.
- [ ] **Step 4: Use it in `runtime.rs`.**
  - Add `fn end(&mut self, id, detail)`: sends `session.end` with `{"detail": detail}` (an empty object when detail is empty), calls `close(id, "ended", <detail, or "ended_here" when empty>)`.
  - Replace every `self.send("session.end", id, json!({}))` + `close` pair with `end`. Details by place: lease expiry `lease_expired`; `unverified()` `peer_unverified` or `unattended_refused` (as line 1374 already chooses); `fail()` `connection_failed`; connection lost after connecting `connection_lost`; `Capture(false)` `permission_missing` on macOS and `capture_failed` elsewhere; engine stop `app_closed`; unenroll `unenrolled`; unattended switch turned off `unattended_off`; the user's Stop, none. Sends that only decline or cancel a request (before a grant) keep the empty payload.
  - `close()` calls `self.closed.note(id)`.
  - In the `"session.ended" | "session.revoked"` branch: read `detail` from the payload; if the session is still open, close with `final_reason(reason, detail)`; if `self.closed.seen(id)`, emit nothing; otherwise keep today's behaviour with `final_reason`.
  - Add `Config.fail_capture: bool` (honoured in debug builds only, like `REMVANTA_TOKEN_LIFE`) and the agent flag `host --fail-capture` in `core/agent/src/main.rs`: with it the host reports a failed capture one second after the picture would start. Tasks 5 and 7 use it.
  - `Capture(false)` off macOS raises the error code `CAPTURE_FAILED` with "This computer could not capture its screen." in place of the permission text.
- [ ] **Step 5: Run the core tests again.** Expected: all pass, clippy clean.
- [ ] **Step 6: Update `docs/core-interface.md`** (the `reason` values of the `session` event, the new error code) and commit: `Core: send why a session was stopped, and report its end once`.

### Task 2: The server stores the detail and passes it on

**Files:**
- Create: `server/internal/api/migrations/0007_end_detail.sql` (`ALTER TABLE sessions ADD COLUMN end_detail text;`)
- Modify: `server/internal/api/sessions.go`, `server/internal/api/signal.go`, `contracts/openapi.yaml`
- Test: `server/internal/api/sessions_test.go`

**Interfaces:**
- Consumes: the detail codes above.
- Produces: `session.EndDetail string` (`json:"end_detail,omitempty"`); `endByEndpoint(ctx, device, id, detail string)`; `change.detail`; `session.ended` payload `{"state","reason","detail"}` (detail left out when empty); audit metadata key `detail`.

- [ ] **Step 1: Write the failing tests:**

```go
func TestEndDetailIsStoredAndSentToThePeer(t *testing.T)   // host sends session.end {"detail":"capture_failed"}:
    // GET session has end_reason "ended_by_host", end_detail "capture_failed"; the controller's
    // session.ended has detail "capture_failed"; the audit line's metadata has detail "capture_failed".
func TestEndWithoutDetailStillEnds(t *testing.T)           // payload {} and no payload: end_detail absent
func TestUnlistedEndDetailBecomesUnknown(t *testing.T)     // "x", a 10 000 character string, a number, an object
func TestTheFirstEndWins(t *testing.T)                     // host ends with capture_failed, controller then
    // ends with connection_failed: reason and detail stay the host's; the second call is not an error
func TestADetailIsIgnoredBeforeAGrant(t *testing.T)        // declining with a detail stores none
```

- [ ] **Step 2: Run** `sh scripts/test-server-in-docker.sh` on the VM. Expected: the five fail.
- [ ] **Step 3: Implement.** `signal.go` parses the optional payload of `session.end` leniently (a bad shape gives `unknown`, never an error); `var endDetails` holds the list; `finish` takes the detail through `change` and writes it in `move`'s UPDATE; add `end_detail` to the session SELECT and to `Session` in the contract; `stateChanged` adds it to `session.ended`.
- [ ] **Step 4: Run the server tests.** Expected: all pass, including the test that compares routes with the contract.
- [ ] **Step 5: Commit:** `Server: keep and pass on why an endpoint stopped a session`.

### Task 3: The console shows the detail

**Files:**
- Modify: `apps/console/src/pages/sessions.tsx`, `apps/console/src/pages/watch.tsx`, the session type in `apps/console/src/` that declares `end_reason`
- Create: `apps/console/src/endtext.ts`, `apps/console/src/endtext.test.ts`

**Interfaces:**
- Produces: `endText(reason: string, detail?: string): string`, used by both pages.

- [ ] **Step 1: Failing vitest:** `endText("ended_by_host","capture_failed")` is "The other computer could not capture its screen."; `endText("ended_by_host")` is "Ended by the host"; `endText("ended_by_host","unknown")` is the `unknown` text; an unlisted reason is shown with underscores as spaces.
- [ ] **Step 2: Run** `sh scripts/test-console-in-docker.sh`. Expected: fails, module missing.
- [ ] **Step 3: Implement** and use it where `sessions.tsx` shows `end_reason` and where `watch.tsx` words the end. The browser viewer reads `detail` from `session.ended`.
- [ ] **Step 4: Run again.** Expected: pass, typecheck clean.
- [ ] **Step 5: Commit:** `Console: show why a session ended`.

### Task 4: The core writes a log file

**Files:**
- Create: `core/crates/engine/src/log.rs`
- Modify: `core/crates/engine/src/lib.rs`, `runtime.rs`, `capture.rs`, `rtc.rs`, `audio.rs`, `core/crates/ffi/src/lib.rs`, `core/agent/src/main.rs`

**Interfaces:**
- Produces: `log::init(dir: &Path)`; macro `log!(...)` (same arguments as `format!`); `log::path() -> Option<PathBuf>`; `Event::State` gains `log_file: String` (empty when there is none).
- File: `<state_dir>/logs/remvanta.log`. When it passes 1 MiB it becomes `remvanta.log.1` (and `.1` becomes `.2`); nothing older is kept. Each line: UTC time in RFC 3339, a space, the text. Lines are also written to stderr.

- [ ] **Step 1: Failing tests** in `log.rs` (each in its own temp folder): a line is written with a time; at 1 MiB the file rotates and at most three files exist; `init` on a folder that cannot be written returns without panicking and later `log!` calls do nothing; two threads writing 1 000 lines each give 2 000 whole lines.
- [ ] **Step 2: Run the core tests.** Expected: fail, `log` missing.
- [ ] **Step 3: Implement `log.rs`** (a `Mutex<Option<File>>` behind a `OnceLock`; no new dependency).
- [ ] **Step 4: Call it.** `Engine::start` calls `log::init(&config.state_dir)` and logs the app version, system and whether the key is hardware-held. The five `eprintln!` in the engine become `log!`. Add lines for: signaling connected and lost (with the error's text); a request sent, received, answered; a grant accepted or refused with `judge()`'s reason; each connection state change and the route; capture started with the screen's size; every capture failure with the place it came from (`new` returned nothing, no picture in 5 seconds, a permanent error) and the underlying error text; audio unavailable with its error; the session's end with its final reason. A panic hook logs the panic message and location.
- [ ] **Step 5: Run the core tests.** Expected: pass.
- [ ] **Step 6: Commit:** `Core: write a log file in the state folder`.

### Task 5: The Mac app shows the reason and the log

**Files:**
- Modify: `apps/macos/Remvanta/Sources/Core/Models.swift` (`endText`), `Core/AppModel.swift` (line 196 and the error handling), `Views/SessionWindow.swift`, `Views/Settings.swift`

- [ ] **Step 1:** `endText` gains the four new texts from the table.
- [ ] **Step 2:** In `AppModel`, an "ended" event never replaces a reason that is already set and specific (anything other than empty, `ended`, `ended_here`, `ended_by_host`, `ended_by_controller`). Errors that carry a session id are kept per session (`sessionErrors[id]`) and no longer dropped.
- [ ] **Step 3:** `SessionWindow` shows the warning icon for every reason outside the "a person stopped it" group, and shows the session's error text under the end text when there is one and it says something different.
- [ ] **Step 4:** Settings gets a row "Show log file" that reveals `log_file` in Finder; hidden when the path is empty.
- [ ] **Step 5: Build** with `apps/macos/build.sh`. Expected: builds with no warnings from the changed files.
- [ ] **Step 6: Check by hand with the agent:** run the Debug app as controller against `remvanta-agent host --approve --fail-capture` (Task 1 added the flag). Expected in the session window: the warning icon and "The other computer could not capture its screen." Capture the window to `screenshots/desktop/macos/` only if it replaces an existing shot.
- [ ] **Step 7: Commit:** `Mac: show why a session ended, and where the log is`. Then `cargo clean` in `core/` and delete `apps/macos/build`.

### Task 6: The Windows and Linux apps get the same texts

**Files:**
- Modify: `apps/windows/Remvanta/Core/CoreModel.cs` (the reason texts near line 707, the place the reason is stored), the Settings page in `apps/windows/Remvanta/Pages/`, `apps/linux/src/Core.cpp`, the settings QML in `apps/linux/qml/`

- [ ] **Step 1:** Add the four texts; keep the first specific reason, as in Task 5 Step 2; show a session's error in its window; add "Show log file" (Explorer `/select,`; `xdg-open` of the folder).
- [ ] **Step 2: Check on the VM:** `sh apps/windows/scripts/check-on-linux.sh` (by its exit code), `REMVANTA_BUILD_JOBS=8 apps/linux/build.sh app`, then `sh scripts/e2e-linux-app.sh remvanta:test`. Expected: all pass.
- [ ] **Step 3: Commit:** `Windows and Linux: show why a session ended, and where the log is`. The Windows change is compile-checked only; say so in the changelog.

### Task 7: End-to-end proof, and no secrets in the log

**Files:**
- Modify: `scripts/e2e-core.sh`

- [ ] **Step 1:** Rebuild the agent so it has `--fail-capture` from Task 1.
- [ ] **Step 2:** In `e2e-core.sh` add checks: with `--fail-capture` the controller's `session` event ends with reason `capture_failed`, exactly one ended event arrives for that session, `GET` of the session shows `end_detail` `capture_failed`, and both state folders have `logs/remvanta.log` with a line naming the capture failure.
- [ ] **Step 3:** In the same script, grep both log files for the run's device tokens, access token, admin password and relay credential. Any hit fails the script.
- [ ] **Step 4: Run** on the Mac: `REMVANTA_GO_HOST=claude-vm DOCKER_HOST=ssh://claude-vm REMVANTA_E2E_PATTERN=1 REMVANTA_E2E_RELAY=192.168.1.7 sh scripts/e2e-core.sh remvanta:test` (image rebuilt on the VM first, tunnel on 18082). Expected: every check passes, the new ones included.
- [ ] **Step 5: Commit:** `Tests: a failed capture is named on both sides, and logs hold no secrets`. Clean up the VM and the Mac as `CLAUDE.md` says.

### Task 8: Notes for the release

**Files:**
- Modify: `CHANGELOG.md` (`## Unreleased`), `README.md` (a short "When a session fails" part: where the reason shows and where each system's log file is), `Website/` if it describes troubleshooting, `CLAUDE.md`

- [ ] **Step 1:** Write the entries. State plainly: the Windows changes were compiled but not run on a real PC, and the cause of the black screen on the owner's Windows PC is not fixed yet.
- [ ] **Step 2:** `python3 scripts/check-links.py`. Expected: no broken link.
- [ ] **Step 3: Commit:** `Notes for 0.1.2`. Stop here. Bumping the version, pushing and tagging happen only when the owner asks.

### Task 9 (waits for a Windows machine or the owner's log): find the Windows cause

Not plannable in advance. With 0.1.2 on the Windows PC, the log's capture lines say which of the three failures happened. Follow superpowers:systematic-debugging from that line; the fix gets its own short plan.
