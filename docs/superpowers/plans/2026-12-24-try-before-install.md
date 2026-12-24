# Try Before Install Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A new version is installed only after it has shown on that very computer that it starts and can be reached.

**Architecture:** `trial.rs` holds the decisions (pure), the memory of tries and the running of the child, for the app and the service. The engine gets a `trial` switch. `updater.rs` and `service/{linux,win}.rs` run the trial between download and install.

**Tech Stack:** Rust, Tauri 2, NSIS, POSIX sh, PowerShell. New direct dependency on Linux: `libc` (already in the lock file).

**Spec:** `docs/superpowers/specs/2026-12-24-try-before-install-design.md`

## Global Constraints

- Limits: 180 s to start, 90 s to be reachable, 20 s steady, 300 s in all; 3 tries, 20 hours apart.
- `works.json`: `{version, running, online, listening, no_screen}`. `trial.json`: `{version, tries, last, problem}`.
- The trial never touches the real state, the hardware key, the start-up entry, the status file or the firewall.
- `service-trial` takes no argument and uses only folders `folder_trusted` accepts.
- Test hooks only in development builds.

## Review Focus

- The server says during the trial that the device was removed: the real key must survive (engine test).
- The old program is ended during the trial: the child ends too, the old version is still installed (e2e).
- The new file is no program at all: a failed try, not a stuck updater (unit test).
- A newer version appears after one failed: it is found without restarting the app (unit test).
- The clock jumps back: a version is not locked out for ever (unit test).

### Task 1: The engine's trial switch
**Files:** `core/crates/engine/src/{store,devkey,runtime,lib}.rs`, `runtime/direct.rs`, `direct/net.rs`, `core/agent/src/main.rs`, `core/proof/src/main.rs`
**Produces:** `Config.trial: bool`; `remvanta_engine::copy_identity(from: &Path, to: &Path) -> Result<()>`; `Hardware::read_only(&self) -> Hardware`; `net::bind(port: u16, only_here: bool)`.
- [ ] Tests: `a_copy_for_a_trial_leaves_the_sign_in_behind`, `a_trial_cannot_remove_or_make_a_hardware_key`, `a_trial_listens_on_this_computer_only`. Implement. `sh scripts/test-core-in-docker.sh` passes. Commit.

### Task 2: The decisions, the memory and the child
**Files:** create `apps/desktop/src-tauri/src/trial.rs`; modify `hooks.rs`
**Produces:** `Needs`, `Works`, `Verdict`, `Watch::look`, `Tries`, `may_try`, `begin`, `forget`, `run(program: Command, folder, needs, version, stop) -> Verdict`, and for the child `stay(folder)`, `tell(folder, &Works)`.
- [ ] Tests for each rule of the spec and the Review Focus lines above. Implement. App check passes. Commit.

### Task 3: The app
**Files:** `main.rs`, `updater.rs`, `pipe.rs`, `mac.rs`, `apps/desktop/src/{core.ts,pages/settings-logic.ts,settings-logic.test.ts}`, `docs/core-interface.md`, `scripts/e2e-desktop.sh`, `scripts/e2e-appimage.sh`
**Produces:** update states `trying`; field `problem` (`""`, `trial`, `install`) in the `update` event.
- [ ] Page and Rust tests, implementation, both e2e scripts: a good version goes in; one that exits, hangs or cannot be reached leaves the installed file and the saved files unchanged. Commit.

### Task 4: The service
**Files:** `service.rs`, `service/{linux,win,host,seat}.rs`, `scripts/e2e-linux-pc.sh`, `scripts/e2e-windows-service.sh`, `windows/service-test.ps1`, `build.ps1`
**Produces:** `Word::ServiceTrial`, `helper --trial`.
- [ ] Word tests, implementation, e2e with broken versions on a virtual Linux PC (also a hard power-off) and on Windows. Commit.

### Task 5: The install step
**Files:** `windows/remvanta.nsi`, `mac.rs`, `updater.rs`, `service/linux.rs`
- [ ] Installer keeps the old program when it cannot unpack or replace, and starts it. Mac checks. Folder exchange. Commit.

### Task 6: Review and texts
- [ ] Fresh security and code review; fixes with tests. ADR 0019, corrections in 0015 to 0017, `docs/features.md`, `docs/tested.md`, `CHANGELOG.md` (Unreleased, with **Before you update**), README and website where they speak of updates. All suites green on the VMs. Commit. Nothing is pushed or released without the owner's word.
