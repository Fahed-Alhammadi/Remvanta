# The app as a host only: implementation plan

> **For agentic workers:** steps use checkboxes. Four areas own disjoint files; the interfaces below are fixed. Do not commit; the main session does.

**Goal:** the desktop app only connects this computer to the server: one small window, with or without the system service, and no computer goes off the air by updating.

**Architecture:** the engine says when the server refused this computer and slows down then. The app works out ONE standing (`standing.rs`) from its own core, the service and the system; window, tray, start entry, update rule and "does this app share the computer" all read it. The window is one page plus Settings and About.

**Spec:** `docs/superpowers/specs/2026-12-26-one-server-one-page-design.md`, "The app" and part b.

## Global constraints

- No em dashes, short plain sentences. No new dependency. Swift, installer options and update names unchanged.
- The engine's `direct` code, `Event::Direct`, `works.json` and `try_out` stay as they are (0.8 to 0.10 look for them). Direct connections only leave the window.
- Never rename `trial`, `service-trial`, `service-*`, `direct-firewall`, `files-worker`, `/S /D= /P /R /ONLYPROGRAM /SERVICE /SERVER=`. New installer options must not begin with an existing one.
- Status, state and settings files only gain fields, with defaults.
- Nothing in a trial tells the server anything, signs out, or removes a file.
- Log lines used by scripts stay word for word.

## Decisions (Claude's calls; the first three differ from the spec's words)

1. **The app asks for the address and sets the service up, not the installer.** Same for the person: one administrator question, one address. The installer cannot show the code, see a failed setup, or hand over a PC the app has already added. `/SERVICE` and `/SERVER=` stay for scripts.
2. **The "(app)" entry is hidden on the page, but the app does not remove it yet.** Proof that the service works needs records that do not exist, and removing the entry ends the way back. It costs nothing while hidden.
3. **An http address, a Wayland screen and a Linux without systemd: the app itself asks.** Over http the person here must compare the code, which the app can ask and the service cannot. The window then offers the service.
4. "Allow access to this computer" is exactly `unattended`, in the app and in the service. `set_hosting` is not shown any more.
5. A computer the server refused may ask again without forgetting its old entry first; the old one is replaced only when the new one is accepted.

## Interfaces

**Engine (area E produces)**
- `Event::State` gains `refused: String`: `""`, `"removed"` (the server says code `DEVICE_REMOVED`) or `"unknown"` (3 refused sign-ins in a row with another 401 from `/agent/auth`). Cleared by a sign-in that works and by a new enrollment.
- `Command::AskToJoin` works on an enrolled computer when `refused` is not empty. Until the yes nothing of the old enrollment changes. Else `ALREADY_ADDED` as today.
- `pub fn look_at_server(address: &str) -> Result<ServerFound, LookFailed>`; blocking; `ServerFound { address: String, https: bool, needs_confirming: bool }`; `LookFailed { code: String, message: String }`. Uses `typed_address`, `Api::strict`, `GET /server/info`. Version below 0.11.0 gives `SERVER_TOO_OLD` with the text of `asking.rs`; a version that is no number (`dev`) is accepted. **While `core/Cargo.toml` still says 0.10.x a server that says the same version as this program is accepted too.**
- Waiting after a refusal: pure `fn next_wait(before: Duration, how: Ended, refusals: u32) -> Duration` with tests. Refusals 1, 2, 3, 4, more: 2 s, 30 s, 5 min, 15 min, 30 min, each plus up to 20 % spread added by the caller. 429: at least `Retry-After` (new `ApiError.retry_after: Option<u64>`), else 60 s, and no refusal is counted. Network and 5xx: today's 1 to 30 s. Only a 401 from `/agent/auth` is a refusal. An `Ok(Over::Closed)` does not reset the count; a finished sign-in does.

**Server (area S produces)**
- `/agent/auth`: a revoked device whose signature over the challenge is right gets 401 with code `DEVICE_REMOVED` and is not counted against the address. Everything else stays 401 and counted.
- `GET /devices` leaves `app_only` rows out unless `?app_only=true`; overview and group counts leave them out. `GET /devices/{id}` still answers.

**App (area T produces), all names fixed**
- `service::Status` gains `#[serde(default)] removed: String` (the engine's `refused`).
- `Shell`/`standing.rs`: `#[derive(Serialize)] struct Standing { kind, name, server, by_service, online, access, files, after_restart, asking, problem, connected, service_version, can_have_service, no_service_why }`, serialized snake_case:
  - `kind`: `starting | not_added | asking | connected | not_connected | removed | service_stopped | no_screen`.
  - `name`, `server`: of what really shares the PC. `server` for `not_added` is the last known one, to fill the field.
  - `by_service: bool`. `online: bool`. `access: bool` (unattended). `files: Option<bool>`.
  - `after_restart`: `yes | signed_in | no`. `yes` only for a service that is alive, set to start and added. `signed_in`: the app shares and starts at sign-in. `no`: the start switch is off or the copy cannot register itself.
  - `asking: Option<Asking>`; `problem: String`; `connected: Vec<String>`; `service_version: String`.
  - `can_have_service: bool` (Windows, or Linux with systemd, pkexec and an X11 session, and not taken over yet); `no_service_why`: `"" | mac | wayland | no_systemd | no_pkexec`.
- Tauri commands: `standing() -> Standing`; `add_here(server: String, unattended: bool, service: bool) -> Result<(), String>` (async; checks the server first, then the service or the app's own core asks); `service_repair() -> Result<(), String>` (async); `service_switch(what, on)` now waits and tells a refusal; event `standing` is emitted when it changes. `app_info`, `app_set`, `permissions`, `permission_ask`, `open_link`, `show_log`, `app_quit`, `update_*`, `core_send`, `core_ready` stay. Removed: `pick_file`, `frames_*`, `service_direct`, `service_set_up`, `firewall_*`, `service_status`.
- `core_send` takes only: `state, set_server, forget_server, ask_to_join, confirm_asking, stop_asking, unenroll, handover, decide, end, set_unattended, set_files, sign_out`; in a development build also anything (test hooks).

**Window (area W uses these)**. Sentences and control names are fixed, scripts wait for them:

| Where | Text or control |
|---|---|
| First page | title `Add this PC to Remvanta` (`this Mac`, `this computer`), label `Your server's address`, button `Connect`, checkbox `It can be reached when nobody is here`, checkbox `Also after a restart and when locked` (ticked; only when `can_have_service`; hint: `Windows asks for an administrator once.` / `The system asks for an administrator's password once.`) |
| Asking | `Waiting for you to accept this PC`, the code, `Did you accept this PC?`, `Yes, the same code`, `Cancel` (not when the service asks) |
| Main | `<name> is connected to <host of the server>` / `<name> is not connected to <host>`; row `Works after a restart and when locked` with `Yes`, `Only while you are signed in`, `No`; switch `Allow access to this computer`; switch `Whoever connects can use my files`; `Settings`; `About <app>` |
| Repair | one button at most, the first that applies: `Repair the service`, `Add this PC again`, `Allow Screen Recording`, `Allow Accessibility`, `Finish setting up the service`, `Set up the service` |
| Settings | as today without the account card; plus `Remove this computer` and `Quit <app>`; all update texts unchanged |

## Review focus

1. A PC with a service that was set up but never added: the app must go on sharing after a restart and after a failed update.
2. The helper has just started and says nothing yet: the app must not take that for "not added".
3. A service that is stopped leaves a status file that says online.
4. The administrator question is refused, on both systems: said, and nothing changed.
5. A second person on the same PC, whose app was never added, sees the service's name and is not asked for an address.

## Task E: engine (`core/**`, `docs/core-interface.md`)

- [ ] Tests first: `next_wait` table; `refused` from a scripted server for both codes; a refused computer asks again, a rejected request leaves id, key and server as before, an accepted one replaces them; `look_at_server` against a local listener: not Remvanta, too old, `dev`, redirect, http on the own network, http to the internet refused.
- [ ] Build it. `docs/core-interface.md`: `refused`, `set_files`, `files`, which commands only the test agent uses.
- [ ] `cargo fmt --check`, `clippy -D warnings`, `cargo test --locked` in `core/`.

## Task S: server and web page (`server/**`, `contracts/openapi.yaml`, `apps/console/**`)

- [ ] Go tests first: ten refusals of a removed device do not stop another device at the same address; a wrong signature for a removed device is counted and gets no `DEVICE_REMOVED`; an unknown device neither; lists and counts without `app_only`, with `?app_only=true` they are there; the way back (removing the service's entry) still works.
- [ ] Build it; contract; `remvanta-testowner devices` asks with `?app_only=true`.
- [ ] Page: no "App only" line, no link to the app's entry, `serviceNote`, `browserReach` and the texts of `control.tsx` and `readiness.ts` name the new window, and for apps before 0.11 the old places. `pnpm test`, `tsc`.

## Task T: the app's inside (`apps/desktop/src-tauri/**`, `apps/desktop/windows/remvanta.nsi`)

- [ ] `standing.rs`: pure `fn stand(facts: &Facts) -> Standing` and pure `fn app_shares(installed, status, mark) -> bool`, with a table of tests that covers every state in Review focus.
  - `app_shares`: not installed: true. Status known (version not empty): not (enrolled or its direct connections are on). Not known: true unless the mark is there. The mark is a file `service-shares` in the app's folder, written when a known status says enrolled, removed when a known one says not enrolled or the service is gone.
- [ ] `config().can_host = app_shares(..)`. A thread looks every 3 s; when the answer changes the core is started again (never while a session runs or a trial is on), and `standing` is worked out anew.
- [ ] `service::alive()`: Windows asks the service manager as an ordinary user (state and start type), Linux reads `service.pid` in the status folder and `/proc`.
- [ ] `add_here`: `look_at_server`; http or `!service` or not possible: `AskToJoin` in the own core. Else a new builder `ask_arguments(address, unattended, files)` (strict like `take_over_arguments`) gives `service-setup <address> --no-wait [--ask] [--no-files]` for `converse(false, ..)`. When the service is there already and at least 0.11, `converse(true, "service-join ..")`.
- [ ] `service_repair`: `converse(false, "service-setup")`; the program is not replaced when the installed one is newer (`install()` on both systems compares versions and then only starts it).
- [ ] Take-over: works also for a service that was set up but never added; success is `enrolled` with another device than before (`host.rs`: remember the device id at the start of a join; `Status` gains `device_id`). The NO_HTTPS check comes before `install()`.
- [ ] `converse` on Linux tells a refused question (exit 126, 127) from a crash; `service_switch` uses `converse`, and `elevate` for a service before 0.8.
- [ ] Tray, start entry and `installs_alone` read the standing. The app updates without a click when the person has not chosen and the service already runs that version or a newer one; looked at again when the service's version changes.
- [ ] A person's stored sign-in is ended once: `SignOut` when `signed_in` and (`online` or `user` is known), no session runs, not in a trial; its two errors are only logged.
- [ ] Remove: `frames.rs`, session window and `Action::OpenSession`, `pick_file` and the dialog plugin, sign-in opening, `audio_playout: false`, frames `None`, the commands named above, capabilities of the session window. Info.plist sentence about the local network.
- [ ] Hook `REMVANTA_TEST_PATTERN` (development only) for `Config.test_pattern`.
- [ ] Installer: the service page goes; `/SERVICE` and `/SERVER=` work as before; a refused question while uninstalling is told and nothing is removed (not when silent).

## Task W: the window (`apps/desktop/src/**`)

- [ ] Tests first for `main-logic.ts` (`view(standing, permissions) -> {title, lead, rows, repair, notes}`): every kind, one repair button at most and in the order of the table.
- [ ] Pages: `pages/main.tsx`, `pages/first.tsx`, `pages/settings.tsx`; `windows/allow.tsx` and `banner.tsx` stay. Delete `pages/devices*`, `pages/direct*`, `pages/thiscomputer*`, `windows/session*`, `screen/**`, `frame-logic*`, the account page, and what only they used in `core.ts`, `bridge.ts`, `app.css`.
- [ ] Hooks `COMMANDS` and `UNATTENDED` stay. `AUTOJOIN` and `AUTOCONNECT` go.
- [ ] Window fits 560 x 640, works at 460 wide, keyboard and screen reader, light and dark.

## After the four: main session

- [ ] Linux and Windows builds, scripts (`e2e-desktop.sh` turned round, `e2e-direct-app.sh` removed, `app-window.sh`, `start-check.ps1`, `service-test.ps1`, `shot.mjs`, `e2e-core.sh`, `ci.yml`), a window check on the virtual PC with the service, stopped service, removed service entry.
- [ ] Development builds of v0.10.0 and v0.8.0 take the new version: app on a server, app with its port open, service with an "(app)" entry, service set up and not added. After each, connect.
- [ ] Security review of the service and of asking again. Documents. Commit.

## After the first review (2026-12-27): decisions and added interfaces

**Engine and server**
- `/agent/auth` answers with `app_only: bool` beside the token (server); `Event::State` gains `app_only: bool` (engine, false with an older server; kept while offline; cleared by a new enrollment). `Command::AskToJoin` also works while `app_only` is true.
- The new enrollment is written before the old one is removed, asking.json last (finding E1). `Unenroll`, `ForgetServer` and a changed server take an open request back (E4). The wait after a 429 is `Retry-After`, but 5 minutes at most: asking while the address is shut costs nothing (E3). `look_at_server` leaves a hanging name lookup behind (E5).
- A refusal for a device id the server does not know is not counted against the address: several computers of one home would shut each other out after a restored backup (E2). A wrong signature for a known, live device is counted as before.
- Moving a PC to another group moves its hidden app entry (S2). **Removing a PC that the service shares also removes its hidden app entry when that app is 0.11 or newer**: such an app offers "Add this PC again", so the old way back is not needed and would only make a second entry (S3). For older apps the way back stays as it is, in the PC's group.
- Page texts: S1 (both windows named for a PC with the service), S4, S5.

**App**
- New administrator's word `service-leave`: the service forgets its server (`Command::Unenroll` in the helper, left as a wish like the switches). Tauri command `service_leave() -> Result<(), String>`.
- New Tauri command `set_up_service() -> Result<(), String>`: the whole hand-over, resolves when the service shares this PC and rejects with a sentence. `handover` leaves the list of `core_send`; the event `SERVICE_SETUP` goes.
- One action that needs an administrator at a time: a second call is rejected with "An administrator is being asked already."
- `Standing` gains `busy: String`: `""`, `"setup"` (a hand-over or a setup runs), `"asked"` (an administrator is being asked for something else).
- `app_only` and no service on this PC: kind `service_stopped`, by_service true, and `service_repair` sets the service up again with the identity it still has (T1). `app_only` and a service that is on no server: `not_added`, by_service true. A note `handed-over` in the app's folder says the same while the server is away or older.
- `install()` prepares first and stops last, and starts the old service again after any error (T2). An update waits while somebody else holds the core (T4). The mark follows the same rule as `app_shares` (T5). The comment on direct connections says what is true: they end when their move fails (T3; they are removed in the next part anyway).
- `add_here` for a service over plain http rejects with the sentence that names the command; the window shows it.

**Window**
- What runs, what was wanted and what went wrong lives in one store above the pages, and so does what was typed on the first page (W1, W2, W6, W11). While `busy` is set: one sentence, no button.
- "Add this PC again" opens the first page with the old address filled in, so that it can be changed (W3). "Remove this computer" is there for the service too and calls `service_leave`; the text says that the entry on the web page has to be removed there.
- `after_restart` is only shown as `Yes` while access is on; not shown for `no_screen` (W5). With access off the service is not offered.
- All other findings W4, W7 to W10, W12 to W14 as proposed by the review.

## After the second review: decisions

- `Event::State.app_only` becomes `Option<bool>` (None: the server did not say). A real no also removes the plain note `handed-over`.
- Under "Add this PC again" both boxes always start ticked.
- Handed over, no service, and the service cannot run or share here (Wayland, no systemd, no pkexec): `not_added` with `by_service` false, so that the app can ask.
- Everything else as the review proposes (`findings-2`): the engine's task decides nothing after the yes; a take-over that could not be put back is finished by the next start; the app's entry takes the PC's group in every case; the page names two-step sign-in and an old app as reasons; the window keeps the service's reason, never moves the focus by itself, and keeps what was typed; `trying` is said only once the trial has the core; `install()` looks at the version again after the stop and goes back only to what it moved.

## After the security review (2026-12-27): decisions

1. **An administrator's yes is good for one thing.** After its word the elevated program answers and ends. Only a hand-over (a line with `#`) takes more, and only `direct_key` and `direct_take`. `service-direct` is refused over `--talk`.
2. **A hand-over carries the server's key.** `Event::Handover` gains `server_key`, the command line `--server-key=<key>`, `join.json` and `Command::Join` a field `server_key` (default empty). When it is given and the server shows another one: `SERVER_KEY_CHANGED`, nothing changes.
3. The wait after a refusal is 5 minutes at most (2 s, 30 s, then 5 min): the server no longer counts removed and unknown devices, and a forged refusal must not keep a computer away for half an hour.
4. `/agent/auth` looks at the challenge and the signature first. A right one always gets in; the limit only answers failures. A challenge that is not known is not counted.
5. The version of an app's hidden entry is never lowered by what it says.
6. `service_repair` starts the service's own program when that is there and at least 0.11, and only else this app's.
7. `Command::Join` on an added computer is refused like `ask_to_join`, unless the server refuses it or it is an app entry.
8. Wishes for the helper are written in one step, and a switch counts as done when the status says so.
9. Requests that come through a proxy the server does not trust have a limit too: half of the places.
10. **Open:** `/agent/handover` needs only the device token, not a proof with the key (SEC3). Apps 0.8 to 0.10 cannot give one. To be required when they are no longer supported.
