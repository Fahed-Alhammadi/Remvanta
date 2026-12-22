# Direct Connection (0.7.0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One Remvanta app reaches another by its address and a password kept on the far computer, with no server.

**Architecture:** A new module `core/crates/engine/src/direct/` listens on TCP, makes an encrypted channel (Noise `NN`), proves both ends inside it (OPAQUE the first time, device keys after), and then carries the same envelopes the server's socket carries. `runtime.rs` gets a per-session identity and a per-session way out; everything after `rtc.hello` stays as it is. The app adds pages, a firewall step and the hand-over to the system service.

**Tech Stack:** Rust: `snow` 0.10.3, `opaque-ke` 4.0.1 (features `argon2`, `std`; it uses `rand` 0.8 and `sha2` 0.10, so those come in under renamed entries), `if-addrs` 0.16.0. React, TypeScript, vitest. Look each version up again when it is added.

**Spec:** `docs/superpowers/specs/2026-12-22-direct-connection-design.md`

## Global Constraints

- Port 47820/TCP by default (IANA: unassigned, checked 2026-12-22). It can be changed.
- Password: 10 characters or more. It is never stored, logged, shown again, put on a command line or in a file. Test passwords reach the agent through a file made for the run.
- Limits: 5 wrong per address in 15 minutes; 30 in an hour from all rests password sign-in for 15 minutes; 10 seconds to prove; 8 unproven at once, 2 per address, 4 more places for addresses of known computers. An attempt that does not finish is a wrong one.
- One frame is at most 65535 bytes. A sign of life every 5 seconds; 30 seconds without one ends the session. The last 200 connections are kept.
- `judge()` in `grant.rs` is not changed. A session from a server never takes the direct path, nor the other way round.
- The desktop app stays one Tauri 2 app on macOS, Windows and Linux. No new framework, no separate program per system.
- Nothing in the server, its API or the console changes (a Go test for the vectors is the one new file there).
- Every command and event is described in `docs/core-interface.md` in the task that adds it.
- Texts a person reads: short plain sentences, no em dashes.
- Tests and builds that do not need macOS or Windows run on `claude-vm`, after rsync. Container names start with `remvanta-e2e-direct`. Clean up after each run.
- All commits stay on the local branch `part7-direct-connection`. No push, no tag, no version change until the owner asks.

## Review Focus

- A far computer whose clock is wrong by days: the direct session still starts (Task 4).
- A name that gives a public IPv6 and a private IPv4 address: the private one is used, and the person is not told "internet address" (Task 2).
- The far computer gets a new address from the router, and another PC now has the old one: the app says it is not the same computer, asks for no password there, and "Change address" repairs it (Task 5).
- The port is already taken (a second signed-in user, another program): the page says so and the app goes on working (Task 5).
- Leaving or joining a server while a direct session runs: the direct session and its known computers stay (Task 5).

## Files

| File | Its one job |
|---|---|
| `core/crates/protocol/src/direct.rs` | the signed messages |
| `core/crates/engine/src/direct/address.rs` | what a person typed, and which addresses count as own network |
| `core/crates/engine/src/direct/limits.rs` | wrong passwords and places, with the time given in |
| `core/crates/engine/src/direct/book.rs` | the stored identity, known callers, saved hosts, recent list |
| `core/crates/engine/src/direct/password.rs` | OPAQUE |
| `core/crates/engine/src/direct/channel.rs` | frames and Noise over any async stream |
| `core/crates/engine/src/direct/prove.rs` | both sides of the handshake |
| `core/crates/engine/src/direct/net.rs` | listener and caller on real sockets |
| `apps/desktop/src/pages/direct{,-logic}.ts(x)` | the two parts of the pages |
| `apps/desktop/src-tauri/src/firewall.rs` | the Windows rule, the Linux hint |
| `apps/desktop/src-tauri/src/service/direct.rs` | hand-over and changes for the service |

---

### Task 1: Signed messages

**Files:** Create `core/crates/protocol/src/direct.rs`, `contracts/vectors/direct-messages.json`, `server/internal/secure/direct_test.go`, `contracts/direct.md`. Modify `core/crates/protocol/src/lib.rs` (`pub mod direct;`).

**Interfaces, produces:** `pub const LABEL_DIRECT: &str = "remvanta/direct/v1"` and

```rust
pub fn host_message(handshake: &[u8], host: Uuid) -> Vec<u8>;                 // fields: label, "host", handshake, host id
pub fn caller_message(handshake: &[u8], caller: Uuid, host: Uuid) -> Vec<u8>; // label, "caller", handshake, caller id, host id
pub fn replaced_message(host: Uuid, new_public_key: &[u8]) -> Vec<u8>;        // label, "replaced", host id, new key
```

- [ ] Test `the_direct_messages_match_the_vectors`: each message's hex and a P-256 signature over it from the file; `verify_signature` accepts it, and refuses it for another role with the same fields. Vectors are written once with `REMVANTA_WRITE_VECTORS=1`.
- [ ] Run `cargo test -p remvanta-protocol` (through `scripts/test-core-in-docker.sh`): fails, no module.
- [ ] Implement with `signed_fields`; write the vectors; test passes.
- [ ] Go test `TestDirectVectors` builds the same bytes on its own (length-prefixed fields) and verifies the signatures. `sh scripts/test-server-in-docker.sh` passes.
- [ ] `contracts/direct.md`: the messages of Tasks 1 and 3, who sends which, the refusal codes, the limits.
- [ ] Commit.

### Task 2: Addresses, limits, stores

**Files:** Create `direct/mod.rs`, `direct/address.rs`, `direct/limits.rs`, `direct/book.rs`. Modify `engine/src/lib.rs`, `store.rs`, `core/Cargo.toml`, `engine/Cargo.toml`.

**Interfaces, produces:**

```rust
// address.rs
pub const PORT: u16 = 47820;
pub fn parse(text: &str) -> Option<(String, u16)>;          // "192.168.1.20", "pc.local:5000", "[fd00::1]:47820", "fd00::1"
pub fn own_network(ip: IpAddr, over_vpn: bool) -> bool;     // over_vpn matters for 100.64.0.0/10 only
pub fn vpn_interface(name: &str) -> bool;                   // utun*, tun*, wg*, tailscale*, "Tailscale", "WireGuard*"
pub fn usable(found: &[IpAddr], over_vpn: bool) -> Vec<IpAddr>;
pub fn here() -> Vec<IpAddr>;                               // this computer's addresses worth showing: no loopback, no link-local

// limits.rs
pub struct Limits;  // Serialize + Deserialize: the wrong attempts survive a restart
impl Limits {
    pub fn may_try(&mut self, from: IpAddr, now: u64) -> Result<(), u64>;  // Err(seconds to wait)
    pub fn began(&mut self, from: IpAddr, now: u64);        // counts as wrong at once
    pub fn right(&mut self, from: IpAddr);                  // takes that attempt back
}
pub struct Places;
impl Places { pub fn take(&self, from: IpAddr, known: bool) -> Option<Place>; }   // freed on drop

// book.rs, all in <state>/direct/, written with Store::write
pub struct Caller { pub device_id: Uuid, pub public_key: String, pub name: String, pub platform: String, pub last_used: u64, pub address: String }
pub struct Saved  { pub device_id: Uuid, pub public_key: String, pub name: String, pub platform: String, pub address: String }
pub struct Recent { pub at: u64, pub name: String, pub address: String, pub seconds: u64, pub result: String }
pub struct Book { pub enabled: bool, pub port: u16, pub device_id: Uuid, pub callers: Vec<Caller>, pub saved: Vec<Saved>, pub replaced: Option<Replaced> }
pub struct Replaced { pub old_public_key: String, pub signature: String }
```

`Store::direct() -> Result<Store>` opens the subfolder. Its key uses the existing `Key::load` / `Key::save` there. `forget_device()` must not touch it.

- [ ] Tests in `address.rs`: `an_address_is_read_with_and_without_a_port`; `only_the_own_network_counts` (10/8, 172.16/12, 192.168/16, 169.254/16, fc00::/7, fe80::/10, loopback yes; 8.8.8.8, 2001:db8::1 no; `::ffff:8.8.8.8` no, `::ffff:192.168.1.2` yes; 100.80.1.4 only over a VPN); `a_name_with_a_public_and_a_private_address_uses_the_private_one`.
- [ ] Tests in `limits.rs`: the 6th from one address waits 15 minutes from the first; the 31st from anywhere rests 15 minutes; `right` takes one back; counts survive `serde_json` there and back; 8 places, 2 per address, a known address gets a place when the 8 are full, a dropped place is free.
- [ ] Tests in `book.rs`: written and read again; the 201st recent entry drops the oldest; `forget_device` leaves the folder; a damaged file gives a book that is off.
- [ ] See them fail, implement, see them pass, commit.

### Task 3: Channel, password, proof

**Files:** Create `direct/channel.rs`, `direct/password.rs`, `direct/prove.rs`.

**Interfaces, produces:**

```rust
// channel.rs. The first bytes each way are b"RMVD" and one version byte (1). A host that does not speak
// the caller's version answers with its own header and closes.
pub struct Channel<S>;
impl<S: AsyncRead + AsyncWrite + Unpin> Channel<S> {
    pub async fn call(stream: S) -> Result<Self, Refusal>;
    pub async fn answer(stream: S) -> Result<Self, Refusal>;
    pub fn hash(&self) -> &[u8];
    pub async fn send(&mut self, message: &Message) -> Result<()>;
    pub async fn receive(&mut self) -> Result<Message>;
    pub fn split(self) -> (Sender<S>, Receiver<S>);         // both ends of a session work at once
}
// password.rs: OPAQUE, Ristretto255, triple DH with SHA-512, Argon2id
pub struct PasswordFile;                                    // server setup + record; Serialize, no Debug
pub fn make(password: &str) -> Result<PasswordFile, TooShort>;
// prove.rs
pub enum Message {   // JSON inside the channel, tag "t"
    HostProof { device_id, public_key, signature, replaced: Option<Replaced> },
    Login1 { data }, Login2 { data }, Login3 { data },
    CallerProof { device_id, public_key, signature, name, platform, key_protection, capabilities },
    Welcome { session_id, name, platform, key_protection, capabilities, expires_at },
    Refused { code: String, wait: u64 },
    Signal(wire::Envelope),
}
pub enum Refusal { NoAnswer, WrongPassword, TooMany(u64), Busy, Changed, Older, Newer, NotOwnNetwork, NotKnown, BadAddress, Broken }
pub struct Proven { pub peer: wire::Peer, pub capabilities: Vec<String>, pub session_id: Uuid, pub by_password: bool, pub new_key: Option<String> }
pub async fn prove_host<S>(channel: &mut Channel<S>, desk: &dyn Desk, from: IpAddr) -> Result<Proven, Refusal>;
pub async fn prove_caller<S>(channel: &mut Channel<S>, me: &Me, wanted: Wanted<'_>) -> Result<Proven, Refusal>;
pub enum Wanted<'a> { Known(&'a Saved), Password(&'a str) }
```

`Desk` (host's facts: key, password file, callers, limits, busy) and `Me` (id, key, name, platform, capabilities) are plain traits or structs the tests can fake. Order: the host sends `HostProof`; the caller checks it, then sends `CallerProof` (known) or `Login1`; after `Login3` is accepted the caller sends `CallerProof`. The handshake hash is OPAQUE's context, which ties the password proof to this channel, so what follows in the channel is under it. A known id with another key, and an id not in the list, both get `not_known`. Capabilities are cut to the five known names and must hold `view`.

- [ ] Tests over `tokio::io::duplex`, each with the real other side or a hand-made lying one:
  - `the_right_password_makes_both_know_each_other`, then `a_known_caller_needs_no_password`
  - `a_wrong_password_is_refused_and_counted`; `an_attempt_that_stops_half_way_is_counted`; `no_password_is_tried_while_the_address_waits`
  - `a_false_host_learns_nothing`: a host without the record; the caller ends with `WrongPassword`, and none of the bytes the false host received hold the password, the caller's id or its name
  - `a_proof_passed_on_to_another_channel_is_refused` (relay between two channels, for both kinds of proof)
  - `a_host_with_another_key_is_not_the_same_computer`: `Changed`, and nothing was sent after `HostProof`
  - `a_replaced_key_is_taken_only_with_the_old_keys_word`: true statement gives `new_key`; forged, or for another id, gives `Changed`
  - `a_removed_caller_is_not_known`; `a_busy_host_says_so_only_to_a_proven_caller`
  - `an_older_and_a_newer_app_are_told_apart`; `a_frame_that_is_too_big_or_cut_off_ends_it`; `garbage_never_panics` (1000 random inputs at each step)
- [ ] See them fail, implement, see them pass (`scripts/test-core-in-docker.sh`), commit.

### Task 4: A session's own identity and its own way out

**Files:** Modify `core/crates/engine/src/runtime.rs`. Test there and with the existing scripts.

**Interfaces, produces:**

```rust
struct Own { device_id: Uuid, key: Arc<Key> }
enum Way { Server, Direct(mpsc::UnboundedSender<wire::Envelope>) }
struct Live { own: Own, way: Way, /* as before */ }
fn live(role: &'static str, grant: Grant, peer: wire::Peer, own: Own, way: Way, /* … */) -> Result<Live>;  // the one place a Live is made
fn direct_allowed(kind: &str) -> bool;       // rtc.hello, rtc.offer, rtc.answer, rtc.ice, lease.renew, session.end
```

`Event::Session` gains `via: String` ("server" or "direct"). `send()` picks the way from the session; without a session it uses the server's socket. `binding()` and `description()` use `s.own`. In a direct session `lease.renew` from the other side sets `lease_until` 30 seconds ahead, `renew_every` is 5 seconds, `session.end` closes with `final_reason("ended_by_host" or "ended_by_controller", detail)`, and `BindingCheck.now` is 0, because the two clocks need not agree and the channel vouches for the grant.

- [ ] Tests: `only_session_messages_come_in_directly` (`session.authorized`, `session.requested`, `relay.credentials`, `lease.renewed` are not); `a_direct_message_for_another_session_is_dropped`; `a_server_message_never_reaches_a_direct_session`; `a_wrong_clock_does_not_stop_a_direct_session`. Make the routing a pure function `fn routed(way: &Way, from: From, kind: &str) -> bool` so they need no engine.
- [ ] Refactor. All core tests pass; `scripts/e2e-browser-control.sh remvanta:test` passes unchanged: nothing changed for servers.
- [ ] Commit.

### Task 5: Listener, caller, commands, test agent

**Files:** Create `direct/net.rs`, `scripts/e2e-direct.sh`. Modify `runtime.rs`, `core/agent/src/main.rs`, `docs/core-interface.md`, `.github/workflows/ci.yml` (job `core-linux`: the script and its shellcheck).

**Interfaces, produces:**

```rust
pub struct Secret(pub String);               // Deserialize; Debug prints "***"
Command::DirectHost { enabled: bool }        // refused without a password file
Command::DirectPassword { password: Secret, forget: bool }
Command::DirectPort { port: u16 }
Command::DirectConnect { address: String, password: Secret, capabilities: Vec<String> }
Command::DirectOpen { device_id: Uuid, capabilities: Vec<String> }          // a saved computer
Command::DirectSaved { device_id: Uuid, name: String, address: String }
Command::DirectRemove { device_id: Uuid }    // a saved computer
Command::DirectForget { device_id: Uuid }    // a caller; ends its session
Event::Direct { possible: String, enabled, has_password, port, listening: bool, problem: String,
                addresses: Vec<String>, callers: Vec<Caller>, saved: Vec<Saved>, recent: Vec<Recent> }
Event::DirectFailed { address: String, device_id: Option<Uuid>, code: String, wait: u64 }
```

`possible` is "" or why not: `wayland`, `service` (`can_host` is off). `problem` is "" or `port_taken`. Public keys are left out of the event. `code` is one of `no_answer`, `wrong_password`, `too_many`, `busy`, `changed`, `older`, `newer`, `not_own_network`, `not_known`, `bad_address`, `broken` (the connection stopped during the proof). Agent: `host --direct --direct-password-file F [--direct-port N]`; `connect --direct ADDRESS [--direct-password-file F]` (without the file it opens the saved one).

Behaviour the code must have: binds IPv6 and IPv4 apart; a caller outside `own_network` is closed before a byte is read; connecting waits 5 seconds per address found; the host makes the `Grant` itself (`policy_revision` 0, expiry 24 hours ahead) after `prove_host`; a session being hosted makes others busy, except the same caller, whose old session ends as `connection_lost`; a `session.authorized` for the host role while a direct one runs is answered with `session.end` and detail `connection_failed`. Turning off, forgetting a caller, and a password change with `forget` end the direct sessions concerned. Unenroll, join and forget-server leave direct sessions alone.

- [ ] Unit tests: `a_password_is_never_printed` (Debug of the command); `the_switch_needs_a_password`; `a_taken_port_is_said_and_the_engine_goes_on` (two engines, one port).
- [ ] `scripts/e2e-direct.sh`: two containers from `remvanta-linux-build` on a network of their own, no server image at all. Checks, one `ok:` line each:
  1. a wrong password is refused, the right one connects, frames arrive (test pattern)
  2. the second connection uses no password; a key press and clipboard text arrive; a file arrives
  3. the far agent is started again: still known
  4. a second near computer hears busy; the same one connecting again takes its place
  5. forgetting the caller ends the session; opening again gives `not_known`
  6. six wrong passwords give `too_many`; a known computer still gets in
  7. another far computer at the old address gives `changed`; `DirectSaved` with the new address repairs it
  8. the network is cut: both sides end within 35 seconds
  9. neither state folder nor log holds the password
- [ ] The script passes; `scripts/e2e-browser-control.sh` still passes; a combined check there: a direct session goes on while the same agent leaves its server.
- [ ] Commit.
- [ ] **Security review** of Tasks 1 to 5 by a fresh agent (given the spec and the code, not our opinion). Fix what it finds, with tests, before Task 6. Commit.

### Task 6: The pages

**Files:** Create `apps/desktop/src/pages/direct.tsx`, `direct-logic.ts`, `direct-logic.test.ts`. Modify `core.ts` + test, `frame-logic.ts` + test, `main.tsx`, `first.tsx`, `devices.tsx`, `thiscomputer.tsx`, `windows/session-logic.ts`, `src-tauri/src/settings.rs` (`without_server: bool`), `shell.rs` (`app_set` name `without_server`), `src-tauri/Info.plist` (local network text also names other computers), `scripts/e2e-desktop.sh`.

**Interfaces, produces:**

```ts
export function pagesFor(enrolled: boolean, withoutServer: boolean): PageName[];   // all three when either is true
export function suggestPassword(random: (n: number) => Uint8Array): string;        // "xxxx-xxxx-xxxx-xxxx", no 0 O 1 l I
export function passwordProblem(password: string): string;                         // "" or a sentence
export function failedText(failed: DirectFailed): { text: string; askPassword: boolean };
export function openFor(address: string, saved: Saved[]): Saved | null;            // a typed address that is already saved
```

`Snapshot` gains `direct: Direct | null` and `directFailed: DirectFailed | null` (cleared by `sent`).

- [ ] vitest: `reduce` for both events; `pagesFor` in all four cases; the suggestion has 16 characters from its alphabet and differs between calls; one test per failure code that its text says what to do, and that only `not_known` and `wrong_password` ask for the password; a saved address typed again with or without `:47820` is found.
- [ ] Implement as the spec's two sketches. The first page has "Use without a server". Computers shows "By address" always, and the server's list only when there is a server. Next to the switch: it works on every network this computer joins; the server's admin does not see these connections (only when enrolled). With `possible` not empty the switch is off and the reason stands there.
- [ ] `scripts/e2e-desktop.sh`, two new parts with the mouse and keyboard, no server: (a) app is the far computer: Use without a server, switch on, own password, the agent connects, the banner shows, Remove ends it; (b) app is the near one: address and password typed, the window shows the picture, the next time one click. All older parts still pass.
- [ ] Commit.

### Task 7: Firewall, start, updates

**Files:** Create `src-tauri/src/firewall.rs`. Modify `service.rs` (words `direct-firewall open <port>` and `direct-firewall close`), `main.rs`, `pipe.rs`, `shell.rs`, `autostart.rs`, `tray.rs`, `windows/remvanta.nsi`.

**Interfaces, produces:**

```rust
pub fn rule_name(dev: bool) -> &'static str;                         // "Remvanta direct connection", "Remvanta Dev direct connection"
pub fn open_commands(exe: &Path, port: u16, dev: bool) -> Vec<Vec<String>>;   // netsh advfirewall: delete this program's own block rules and old rule, add ours
pub fn linux_hint(ufw_conf: Option<&str>, firewalld: bool, port: u16) -> Option<String>;
#[tauri::command] fn firewall_open() -> Result<(), String>;          // Windows: elevates; others: Ok
#[tauri::command] fn firewall_state() -> Firewall;                   // open, blocked, hint
```

The rule: inbound, this program, all profiles, remote addresses only `LocalSubnet,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10,fc00::/7,fe80::/10`.

- [ ] Rust tests for the three pure functions; `autostart::apply(enrolled || direct_on, …)` and `installs_alone` also count `direct_on` (extend `Shell::enrolled` and `Shell::unattended` with a second flag, tested as pure functions `reachable(enrolled, direct)` and `far(unattended, direct)`).
- [ ] The switch on Windows calls `firewall_open`; when it is refused the switch stays on and the page says others cannot reach this PC yet, with a button to try again. On Linux the page shows `linux_hint`'s command with a Copy button when a firewall is on. The uninstaller runs `direct-firewall close` elevated when the rule exists.
- [ ] `apps/desktop/build.sh check` on the VM, `build.ps1` tests on the Windows VM, `check-installer-on-linux.sh`. Commit.

### Task 8: The system service

**Files:** Create `src-tauri/src/service/direct.rs`. Modify `service.rs` (word `service-direct`, `Status.direct`), `service/{win,linux,host}.rs`, `pages/{thiscomputer,direct}.tsx`, `scripts/e2e-linux-service.sh`, `scripts/e2e-windows-service.sh`, `windows/service-test.ps1`.

**Interfaces, produces:**

```rust
pub enum Ask { Switch(bool), Password { password: Secret, forget: bool }, Port(u16), Forget(Uuid), Recent,
               TakeOver { device_id, port, enabled, password_file, callers, old_public_key }, Replaced { signature } }
pub enum Answer { Done, NewKey { public_key }, Recent(Vec<Recent>), Failed(String) }
pub fn converse(words: &str, talk: impl FnMut(Option<Answer>) -> Option<Ask>) -> Result<(), String>;
pub struct DirectStatus { pub enabled: bool, pub has_password: bool, pub port: u16, pub problem: String, pub addresses: Vec<String>, pub callers: Vec<(String, u64)> }
```

One JSON line per message. Linux: the elevated program's stdin and stdout (`pkexec` keeps them). Windows: a named pipe with a random 128-bit name, open to this user and administrators only, its name given on the command line. The elevated program turns a password into a `PasswordFile` itself and leaves only that for the helper, in the folder only administrators can read. Take over: the helper makes its own key and names it, the app signs `replaced_message` with its key, the service keeps device id, port, password file and callers, and the app then turns its own switch off. All in one administrator question, the one that sets the service up.

- [ ] Rust tests: each `Ask` and `Answer` there and back; `the_status_holds_names_and_times_only`; `a_take_over_without_the_signature_changes_nothing`; `service-setup` without a line still works.
- [ ] `e2e-linux-service.sh`: a service with a password and no server is reached by the agent at the sign-in screen; after a take-over a computer that knew the app's key connects with one click; status and folders hold no password.
- [ ] `e2e-windows-service.sh`: the same on the Windows VM, with the firewall rule there and gone after removal.
- [ ] Commit.

### Task 9: Real systems, documents, last review

**Files:** Create `docs/adr/0018-direct-connection.md`. Modify `docs/adr/README.md`, `README.md`, `CHANGELOG.md` (`## Unreleased`), `SECURITY.md` if its scope needs it, `Website/`, `screenshots/desktop/`, `scripts/e2e-core.sh`.

- [ ] Windows VM: the app as far and as near computer against the Linux agent, through the GUI helper, with `C:\work\_gui.lock`; before and after the firewall step.
- [ ] Mac: the dev build as near and as far computer against the Linux agent on the VM. Note whether the local network question appears. Delete the build output afterwards.
- [ ] `e2e-appimage.sh` passes: the new crates are inside the package and the notices list them. `cargo audit` is clean for both lock files.
- [ ] ADR 0018: the decision, the ways turned down, what is given up, what is tested and what is not. README part "Without a server", with the Wayland, VPN and hotel network limits; website and privacy page; new screenshots from the test runs.
- [ ] Whole-branch review by a fresh agent. Fix, with tests.
- [ ] Everything once more: core, desktop check, `e2e-direct`, `e2e-desktop`, `e2e-browser-control`, both service tests, server suite, link check, shellcheck, actionlint. Clean up both VMs and the Mac.
- [ ] Commit. Tell the owner what is ready, what he should try on his own PCs (Windows Home, a VPN, Mac to Mac), and wait for his word to push and release.
