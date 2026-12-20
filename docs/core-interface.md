# The core and how an app uses it

The Rust core (`core/`) does everything that must behave the same on every platform: the device key,
enrollment, sign-in, the connection to the server, session rules, peer verification, WebRTC, screen capture
and input. A desktop app is the windows around it.

| Crate | What it is |
|---|---|
| `crates/protocol` | Signed messages, codes and checks. No network. Tested against `contracts/vectors/`. |
| `crates/engine` | The running core: one background task per installation. |
| `crates/ffi` | The C interface an app links (`libremvanta_core`, header `include/remvanta_core.h`). |
| `agent` | A command-line program over the same engine, for tests and development. |

## The C interface

Small on purpose. Everything else is JSON, so that three apps in three languages share one description.

```c
RemvantaEngine *remvanta_engine_start(const char *config_json, void *context,
                                      remvanta_event_fn on_event, remvanta_frame_fn on_frame);
int  remvanta_engine_send(RemvantaEngine *engine, const char *command_json);
void remvanta_engine_stop(RemvantaEngine *engine);
void remvanta_set_key_store(remvanta_key_fn function, void *context);  /* secure hardware, see below */
int  remvanta_permission_screen(void);   /* 1 allowed, 0 not, -1 not known */
int  remvanta_permission_control(void);
void remvanta_request_screen(void);      /* shows the system's own prompt */
void remvanta_request_control(void);
/* The control channel's name of a physical key ("KeyA"). Returns its length, or 0. 33 bytes are enough. */
size_t remvanta_key_from_evdev(uint16_t number, char *out, size_t capacity);                  /* Linux */
size_t remvanta_key_from_windows(uint16_t scan, int32_t extended, char *out, size_t capacity); /* Windows */
```

- `config_json`: `state_dir`, `platform`, `os_version`, `app_version`, `computer_name`, `can_host`,
  `system_input`, `clipboard` (false makes the core never touch the clipboard; default true), `files_dir` (the folder
  received files go to; without it the device passes no files), `audio` (false makes the core neither offer this
  computer's sound nor play another computer's; default true), `updates` (true only in a released Windows or Linux
  app: the core then looks for updates, see ADR 0010; default false), `update_feed` (another feed address, for tests;
  what it serves is still checked against the key in the core).
- `on_event` gets one JSON event at a time, on a core thread. Copy it and return; do not block.
- `on_frame` gets the remote screen as BGRA rows with a stride and the session id. The memory is valid only
  during the call.
- A Rust panic never crosses into the app: the call returns an error instead.
- `REMVANTA_ABI_VERSION` changes when a call changes. An app refuses a library with another number.

## Commands (app to core)

`{"cmd": "<name>", ...}`

| Command | Fields | What it does |
|---|---|---|
| `set_server` | `url` | Checks the address and remembers the server and its signing key. |
| `forget_server` | | Ends sessions, signs out, forgets the enrollment and the server. |
| `enroll` | `code`, `name` | Adds this installation with a one-time code. Makes the device key. |
| `join` | `line`, `name`, `unattended` | Adds this computer with the one line the console shows (`<server address>#<one-time code>`): does what `set_server` and `enroll` do, then turns the unattended switch on unless `unattended` is `false`. `name` may be empty (the computer's own name). Errors: `BAD_LINE`, and those of `set_server` and `enroll`. |
| `add_this_device` | `name` | The same, as the signed-in person, without typing a code. Needs a role that may add devices. |
| `unenroll` | | Forgets the device key and the pinned keys of other devices. |
| `sign_in` | | Starts sign-in in the browser. Answered with `sign_in_url`. |
| `sign_out` | | Ends this app's sign-in on the server. |
| `devices` | | Asks for the device list. Answered with `devices`. |
| `connect` | `device_id`, `capabilities`, `unattended` | Asks to see (and control) a device. With `unattended: true` nobody there is asked; see decision record 0008. |
| `decide` | `session_id`, `approve`, `capabilities` | The host's answer to a request. May allow less than was asked. |
| `end` | `session_id` | Ends a session, from either side. |
| `input` | `session_id`, `input` | Mouse and keyboard for the remote computer, see `contracts/control.md`. |
| `verify_peer` | `device_id` | The person compared the codes and they match. |
| `set_hosting` | `enabled` | Whether this computer accepts requests at all. |
| `file_send` | `session_id`, `path` | Offers a file to the other computer. Answered with `file` events. |
| `file_accept` | `session_id`, `transfer_id` | Controller: takes a file the host offered. A host needs no such step. |
| `file_cancel` | `session_id`, `transfer_id` | Stops a transfer in either direction, or declines an offered file. What was received of it is removed. |
| `clipboard_send` | `session_id` | Controller: puts this computer's clipboard text on the other computer's clipboard. Answered with a `clipboard` event. |
| `clipboard_fetch` | `session_id` | Controller: puts the other computer's clipboard text on this computer's clipboard. Answered with a `clipboard` event. |
| `update_check` | | Looks for a newer version of the app now. Answered with `update` events. |
| `update_install` | | Puts the downloaded version in place, after an `update` event with state `ready`. On Linux the app starts itself again when the answer is `installed`; on Windows the installer takes over and the app ends. |
| `update_automatic` | `enabled` | Whether the app looks for updates by itself (a few seconds after it starts, then once a day). On until someone turns it off; stored in `update.json` in the state folder. |
| `audio_mute` | `session_id`, `muted` | Controller: stops or resumes playing the other computer's sound here. Nothing is sent to the host. |
| `display_select` | `session_id`, `display_id` | Controller: shares another of the host's screens (an `id` from the `displays` event). Answered with a `displays` event. |
| `set_unattended` | `enabled` | Whether this computer may be reached while nobody answers. Off by default, stored on this computer. Turning it off ends unattended sessions. |
| `state` | | Asks for a `state` event. |

## Events (core to app)

`{"event": "<name>", ...}`

| Event | Fields |
|---|---|
| `state` | `server`, `organization`, `enrolled`, `device_id`, `device_name`, `verification_code`, `signed_in`, `user`, `online`, `hosting`, `unattended`, `key_protection`, `log_file` |
| `sign_in_url` | `url`: open it in the browser |
| `devices` | `items` |
| `session_requested` | `session_id`, `user_name`, `controller_name`, `controller_platform`, `capabilities`, `expires_at`: show the question. `controller_platform` is `browser` when the request comes from the web console, which can only watch; say so. |
| `session` | `session_id`, `role`, `state`, `peer_device_id`, `peer_name`, `verification_code`, `trust`, `key_protection`, `capabilities`, `route`, `reason`, `width`, `height`, `unattended` |
| `file` | `session_id`, `transfer_id`, `direction`, `name`, `size`, `done`, `state`, `error`, `path` | One file transfer changed. `transfer_id` is `out-N` (this device sends) or `in-N` (it receives), empty when a file could not even be offered. `state` is `offered`, `active`, `done`, `failed` or `cancelled`. `path` is where a received file was saved. Progress comes at most four times a second. |
| `clipboard` | `session_id`, `direction`, `bytes`, `error` | One clipboard transfer finished or failed. `direction` is `sent` or `received` on the controller, `written` or `read` on the host. `error` is empty or one of `not_allowed`, `empty`, `not_text`, `too_large`, `busy`, `failed`. The text itself is never in an event. |
| `update` | `state`, `version`, `notes`, `error`, `automatic` | Where the app's own update stands: `idle`, `checking`, `current` (this is the newest), `downloading`, `ready` (downloaded and its signature checked: offer "Restart to update"), `installed` (start the app again), `manual` (a newer version exists and this build cannot replace itself: link to the release page), `failed`, `unsupported` (a build without updates). The core never restarts the app. |
| `audio` | `session_id`, `playing`, `hertz` | Controller, in a session granted `audio`: sound from the other computer started or stopped. `hertz` is the pitch of a steady tone and is there for tests. |
| `displays` | `session_id`, `displays`, `current` | Controller: the host's screens (`id`, `name`) in its system's order and the `id` of the one that is shared. Comes once after connecting and after each `display_select`. An empty list means the host offers no choice; show a way to choose only when there are two or more. A `name` may be empty: label screens by their place in the list. After a change the `session` event comes again with the new `width` and `height`. |
| `error` | `code`, `message`, `session_id` |

`state` of a session: `requested`, `connecting`, `connected`, `reconnecting`, `ended`.

`log_file` in `state` is the path of the core's log (`logs/remvanta.log` in the state folder, with the two files
before it kept as `.1` and `.2`, each at most about 1 MiB). Offer "Show log file" when it is not empty. The log
says what happened and why; it never holds a token, a key, a password, clipboard text, a file name or a typed key.

`reason` of an ended session is one word, and an `ended` event comes once for each session. It is the most
specific thing known: the server's reason (`ended_by_host`, `ended_by_controller`, `max_duration`,
`device_revoked` and so on), or, when one side stopped the session and said why, that side's own word:
`lease_expired`, `peer_unverified`, `unattended_refused`, `connection_failed`, `connection_lost`,
`permission_missing`, `capture_failed`, `app_closed`, `unenrolled`, `unattended_off`, or `unknown` for a word this
version does not know. `ended_here` means the person at this computer pressed Stop. The error
`PERMISSION_MISSING` comes with `permission_missing` (macOS only) and `CAPTURE_FAILED` with `capture_failed`.
`trust`: `unverified` (first time, shown as "Encrypted · Not yet verified"), `pinned`, `verified`.
`route`: `direct` or `relay`. `key_protection` (of the other device in `session`, of this one in `state`):
`hardware` when the key was made in the computer's secure hardware and cannot leave it, `software` when it is
a file only the user can read. The apps say which.

### The device key in secure hardware

An app that can reach the computer's secure hardware calls `remvanta_set_key_store` once, before it starts an
engine, with one function that can make a P-256 key, give its public key, sign with it and delete it (the
four operations are in the header). The core then makes the device key there at enrollment and keeps only a
handle (`device.hwkey`). The function must never ask the person for anything: sessions start while nobody is
at the computer.

- macOS: the Secure Enclave, through CryptoKit. The handle is a sealed copy only that Mac's Secure Enclave can
  use; nothing goes in a keychain. Tested on one Apple silicon Mac.
- Windows: the TPM, through the Microsoft Platform Crypto Provider. The handle is the key's name. Never run.
- Linux: none. The key is a file.

The core tries a new hardware key once before it relies on it, and checks every signature the hardware gives
before sending it. If the hardware gives no usable key, the key is a file, and the apps say so. A device
that enrolled with a file key keeps it until it is enrolled again. A handle is no use on another computer:
copied files leave a device that has to enroll again.

## Rules the core keeps, whatever the app does

- The screen leaves the host only after the grant is checked, the other device's key is checked against the
  connection itself, and the connection is up.
- Input is applied only in a verified, connected session whose grant includes `control`. Everything held down
  is released when a session ends or stalls.
- A device whose key differs from the pinned one is refused (`PEER_UNVERIFIED`).
- The host creates the WebRTC offer. The controller never does.
- Clipboard text moves only on a `clipboard_send` or `clipboard_fetch` command, never by itself. The host
  serves the clipboard only in a connected session that was granted `clipboard`, and the channel for it does
  not exist otherwise. A controller takes text only as the answer to its own request, so a host cannot push
  text onto it. The host tells the server about each transfer (direction and size, not the text).
- Files pass only in a connected session that was granted `files`, on a channel that does not exist
  otherwise. The sender offers a name and a size; a host takes what it was granted to take, a controller
  takes a file only after `file_accept`. Nobody can ask the other side for a file: each file leaves a
  computer because the person there chose it. A received file is written under a temporary name in
  `files_dir`, checked against its size and SHA-256, and only then named; a name can never leave that
  folder or replace a file. A session that ends removes what is unfinished.
- A host goes on with a session it did not approve itself only when its own unattended switch is on and the
  server's `user_statement` verifies: signed by the pinned server key for this session and this person, with a
  second sign-in step proved in the last seven days. Otherwise it ends the session (`UNATTENDED_REFUSED`) and
  its log says which condition failed. The controller may be an app or a web browser, and need not have been
  here before. The host does not trust the server's `unattended` field for this; that field only tells the
  controller what to show. Whether the person may use this computer at all (its group, the policy) is the
  server's decision: see decision record 0013.
- A web browser as controller gets what the grant holds (view, control, clipboard), like an app.

## Files in the state folder

`identity.json` (server, device id, name, the unattended switch), `device.key` (or `device.hwkey`, the handle of a key in secure hardware), `pins.json` (other devices' keys), `refresh.token`.
The folder is mode 0700 and the files 0600.

## Things found while building it

- **A still screen sends no pictures.** libwebrtc reports "nothing new" while the screen does not change. The
  first version took that for a refused permission and ended the session. Now the newest picture is sent again
  four times a second, and only five seconds with no picture at all counts as a refusal.
- **One screen capturer per process, kept for good.** Letting go of libwebrtc's capturer on macOS left screen
  capture unusable for other programs built on libwebrtc until the process quit (seen 2026-12-19 with two
  copies of the test agent; the system's own screenshot tool was not affected). The core now makes one
  capturer at the first session and keeps it idle between sessions. Not checked: whether macOS keeps showing
  its screen-recording indicator while the capturer is idle. A person has to look at that.
- Hardware H.264 encoding and Retina-resolution capture are still unproven (the questions from Phase 0).
- **Linux needs clang 21 or newer and lld.** The prebuilt libwebrtc is made with a newer clang than Debian 13
  ships, and GNU ld needed more than 2 GB to link it. The build image takes clang and lld from apt.llvm.org.
  libwebrtc's screen-sharing code for Wayland also needs GLib and GIO at link time (`engine/build.rs`).
- **Linux input is X11 only.** XTEST moves the pointer and presses keys by key number (the kernel's number
  plus 8). A Wayland session has no such call for a normal program, so there the core says "control not
  available" and a host is watch only. The remote-desktop portal would be the way; it is not built.
- **Windows is unproven.** `engine/src/windows.rs` (SendInput with scan codes) type-checks for the Windows
  target and has never run. Capture on Windows has never run either.
- **Quitting a Qt app with a signal.** `QCoreApplication::quit()` first asks every window, and the main window
  asks the person. The signal handler uses `exit()` so that logout and shutdown are not held up.

## Tests

- `cargo test` in `core/`: the signed messages against the shared vectors, replays and wrong keys.
- `scripts/e2e-core.sh <image>`: two real cores and a real server in the image. Enrollment, sign-in, a real
  WebRTC session with pictures, peer verification, input, a changed key. `REMVANTA_E2E_RELAY=<LAN address>`
  forces everything through the relay. `REMVANTA_E2E_PATTERN=1` sends a drawn picture instead of the screen,
  for machines with no screen permission.
- `remvanta-agent --state DIR capture-check` says what screen capture gives on this computer.
- `scripts/e2e-linux.sh <image> <LAN address>`: this computer controls a Linux container with a virtual X11
  screen. The pointer position, a click and a key are read back from the Linux X server.
- `scripts/e2e-linux-app.sh <image>`: the Qt app on a virtual screen, as controller and as host.
- `apps/windows/scripts/check-on-linux.sh`: compiles the Windows app's C# code. It runs nothing.
