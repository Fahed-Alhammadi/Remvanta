# The core and how an app uses it

The Rust core (`core/`) does everything that must behave the same on every platform: the device key,
enrollment, sign-in, the connection to the server, session rules, peer verification, WebRTC, screen capture
and input. A desktop app is the windows around it.

| Crate | What it is |
|---|---|
| `crates/protocol` | Signed messages, codes and checks. No network. Tested against `contracts/vectors/`. |
| `crates/engine` | The running core: one background task per installation. |
| `agent` | A command-line program over the same engine, for tests and development. |

## How the app holds it

The desktop app (`apps/desktop`, decision record 0014) links `crates/engine` as a Rust crate.

- `Engine::start(Config, on_event, on_frame)` starts the core, and `Engine::send(Command)` talks to it. `apps/desktop/src-tauri/src/pipe.rs`
  fills the `Config`: the state folder, the system and app version, the computer's name, where received
  files go, sound, and the key store for secure hardware (see below).
- The pages send a command with the Tauri command `core_send` and get every event as the Tauri event
  `core`. Both are the JSON described below, unchanged. A window that opens late asks `core_ready` for
  what it missed. `core_send` takes only the commands a page needs, see below.
- The app only shares its computer. It gives no `on_frame`, which is where the test agent gets the pictures
  of another computer's screen.
- Before the app asks a server to add this computer it calls `look_at_server(address)`. That needs no running
  core, waits for the answer (20 seconds at most) and changes nothing. It gives the cleaned address, whether
  it is https, and whether the person here has to compare the codes too, or a code and a sentence: `BAD_ADDRESS`,
  `INSECURE_ADDRESS`, `UNREACHABLE`, `REDIRECTED`, `NOT_REMVANTA`, `SERVER_TOO_OLD` (before 0.11), or the
  server's own.
- The core's own updater (`Config.update`) is off in the app, which uses Tauri's updater. Only the test
  agent uses the core's.

Until 0.3.0 three separate apps linked the core as a C library (`crates/ffi`). That library is gone.

## Commands (app to core)

`{"cmd": "<name>", ...}`

Who sends them:

- The app's pages: `state`, `set_server`, `forget_server`, `ask_to_join`, `confirm_asking`, `stop_asking`,
  `unenroll`, `decide`, `end`, `set_unattended`, `set_files`, `sign_out`.
- The app's Rust code and the system service also: `join`, `handover`, `set_hosting`, `direct_host`, `direct_password_file`,
  `direct_port`, `direct_discoverable`, `direct_forget`, `direct_key`, `direct_mark`, `direct_give`, `direct_take`.
- Only the test agent, which also plays the controller: `enroll`, `add_this_device`, `sign_in`, `devices`,
  `connect`, `input`, `verify_peer`, `file_send`, `file_accept`, `file_cancel`, `clipboard_send`,
  `clipboard_fetch`, `audio_mute`, `display_select`, `update_check`, `update_install`, `update_automatic`,
  `direct_password`, `direct_search`, `direct_connect`, `direct_open`, `direct_saved`, `direct_remove`.

| Command | Fields | What it does |
|---|---|---|
| `set_server` | `url` | Checks the address and remembers the server and its signing key. Another server than before also takes an open request of `ask_to_join` back. |
| `forget_server` | | Ends sessions, signs out, forgets the enrollment and the server, and takes an open request of `ask_to_join` back. |
| `enroll` | `code`, `name` | Adds this installation with a one-time code. Makes the device key. |
| `join` | `line`, `name`, `unattended`, `server_key` (may be left out) | Adds this computer with an address and a code in one line (`<server address>#<one-time code>`), as the server gives for a hand-over: does what `set_server` and `enroll` do, then turns the unattended switch on unless `unattended` is `false`. `name` may be empty (the computer's own name). `server_key` is the one from the event `handover`: when the server shows another signing key, the error is `SERVER_KEY_CHANGED`, the code is not sent and nothing changes. Without it nothing says over plain http that it is the same server. A computer that is added already is refused with `ALREADY_ADDED` under the same rule as in `ask_to_join`; after a start the core knows only after the first sign-ins that the server refuses it. Errors: `BAD_LINE`, `ALREADY_ADDED`, and those of `set_server` and `enroll`. |
| `ask_to_join` | `server`, `name`, `unattended`, `request` (comes back in `asking`) | Asks that server to add this computer; an owner or admin accepts it in the console. `https://` may be left out. While it waits, `state` has `asking`. It ends with a `state` that says `enrolled`, or an `error` (`ALREADY_ADDED`, `CANNOT_HOST`, `SERVER_TOO_OLD`, `JOIN_OFF`, `JOIN_FULL`, `JOIN_REJECTED`, `JOIN_GONE`, `JOIN_TIMEOUT`, `REDIRECTED`, and those of `set_server`) and a `state` without `asking`. The request is kept: a core that is started again goes on with it. A computer that is added already may ask only while `refused` in `state` is not empty or `app_only` is true, else `ALREADY_ADDED`. Until the yes it keeps its id, key and server; the yes replaces them, also at another server. When the new ones cannot be saved it says `STORE`, keeps the old ones and the person's sign-in, and tells the server. If the old ones cannot be put back either, the yes stays valid: the server is not told, and the next start or the next `ask_to_join` (to whatever server) takes it over. |
| `confirm_asking` | `code` | The person here compared the codes. Only when `asking.confirm` is true. |
| `stop_asking` | | Takes the request back. |
| `add_this_device` | `name` | The same, as the signed-in person, without typing a code. Needs a role that may add devices. |
| `unenroll` | | Forgets the device key and the pinned keys of other devices, and takes an open request of `ask_to_join` back. |
| `handover` | | Asks the server for a line with which another key takes this computer's place: the computer added with it gets this one's name and group, and this enrollment is removed at that moment. Answered with `handover`. Error `OFFLINE` when the server is not reached. The Windows app uses it when the system service takes over the PC. |
| `sign_in` | | Starts sign-in in the browser. Answered with `sign_in_url`. |
| `sign_out` | | Ends this app's sign-in on the server. |
| `devices` | | Asks for the device list. Answered with `devices`. |
| `connect` | `device_id`, `capabilities`, `unattended`, `or_saved` | Asks to see (and control) a device. With `unattended: true` nobody there is asked; see decision record 0008. `or_saved`: the `device_id` in `saved` that is the same computer; it is called by its address when no connection to the server came about, never after an answer. |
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
| `set_files` | `enabled` | Whether sessions may pass files and look at the disk at all. On by default, stored on this computer. Turning it off stops what is under way. |
| `state` | | Asks for a `state` and a `direct` event. |
| `direct_host` | `enabled` | Whether other computers may use this one by its address and password, with no server (`contracts/direct.md`). Off by default. Turning it off ends such sessions. Errors: `PASSWORD_NEEDED`, `NOT_POSSIBLE`. |
| `direct_password` | `password`, `forget` | Sets that password, ten characters or more and not one that is tried first. It is not kept and cannot be asked for. `forget` also removes the computers that connect without it. Error `PASSWORD_NOT_SET`. |
| `direct_port` | `port` | The port to listen on, 47820 unless changed. |
| `direct_discoverable` | `enabled` | Whether others on the network can find this computer while `direct_host` is on and a password is set. On unless turned off. |
| `direct_search` | | Looks for computers on the network for the next 30 seconds, answered with `direct_found`. Send it again for as long as a person looks at the list. |
| `direct_connect` | `address`, `password`, `capabilities` | Connects to a computer by its address for the first time. Answered with `session` events or `direct_failed`. The computer is saved, the password is not. |
| `direct_open` | `device_id`, `capabilities` | Connects to a saved computer, without a password. When its saved address fails, it is also called where it was found. |
| `direct_saved` | `device_id`, `name`, `address` | Changes a saved computer. An empty name leaves it as it is. |
| `direct_remove` | `device_id` | Removes a saved computer. |
| `direct_password_file` | `file`, `forget` | `direct_password` with the password's record in its place, for the system service. |
| `direct_key` | | Asks for this program's key for direct connections. Answered with `direct_key`. |
| `direct_mark` | `id` | Answered with `direct_marked` (`id`) once everything sent before it is done. |
| `direct_give` | `public_key` | Hands direct connections over to the program on this computer that has that key. Answered with `direct_given`. |
| `direct_take` | `given` | Takes over what `direct_given` holds. Refused (`NOT_TAKEN`) unless the old key signed for this program's key. |
| `direct_forget` | `device_id` | Removes a computer that may connect to this one without the password, and ends its session. |

## Events (core to app)

`{"event": "<name>", ...}`

| Event | Fields |
|---|---|
| `state` | `server`, `organization`, `enrolled`, `device_id`, `device_name`, `verification_code`, `signed_in`, `user`, `online`, `hosting`, `unattended`, `files` (the switch of `set_files`), `key_protection`, `log_file`, `refused` and `app_only` (see below), `asking` (null, or `server`, `code` to compare, and `confirm`: the server says yes over plain http and the person here has the last word) |
| `sign_in_url` | `url`: open it in the browser |
| `handover` | `join_line`: give it to the program that takes over (`service-setup`). `server_key`: the signing key of that server as this computer has kept it. Give it along, for `join` |
| `devices` | `items` |
| `session_requested` | `session_id`, `user_name`, `controller_name`, `controller_platform`, `capabilities`, `expires_at`: show the question. Sent once for a request, also when the connection to the server is made anew before the answer. `controller_platform` is `browser` when the request comes from the web console, which can only watch; say so. |
| `session` | `session_id`, `role`, `state`, `peer_device_id`, `peer_name`, `verification_code`, `trust`, `key_protection`, `capabilities`, `route`, `reason`, `width`, `height`, `unattended`, `via` (`server`, or `direct` for a session no server knows of) |
| `file` | `session_id`, `transfer_id`, `direction`, `name`, `size`, `done`, `state`, `error`, `path` | One file transfer changed. `transfer_id` is `out-N` (this device sends) or `in-N` (it receives), empty when a file could not even be offered. `state` is `offered`, `active`, `done`, `failed` or `cancelled`. `path` is where a received file was saved. Progress comes at most four times a second. |
| `clipboard` | `session_id`, `direction`, `bytes`, `error` | One clipboard transfer finished or failed. `direction` is `sent` or `received` on the controller, `written` or `read` on the host. `error` is empty or one of `not_allowed`, `empty`, `not_text`, `too_large`, `busy`, `failed`. The text itself is never in an event. |
| `update` | `state`, `version`, `notes`, `error`, `automatic` | Where the app's own update stands: `idle`, `checking`, `current` (this is the newest), `downloading`, `ready` (downloaded and its signature checked: offer "Restart to update"; with `refused` true it was tried on this computer and did not work), `trying` (the desktop app tries it, and nobody can connect meanwhile), `installed` (start the app again), `manual` (a newer version exists and this build cannot replace itself: link to the release page), `failed`, `unsupported` (a build without updates). The core never restarts the app. |
| `audio` | `session_id`, `playing`, `hertz` | Controller, in a session granted `audio`: sound from the other computer started or stopped. `hertz` is the pitch of a steady tone and is there for tests. |
| `displays` | `session_id`, `displays`, `current` | Controller: the host's screens (`id`, `name`) in its system's order and the `id` of the one that is shared. Comes once after connecting and after each `display_select`. An empty list means the host offers no choice; show a way to choose only when there are two or more. A `name` may be empty: label screens by their place in the list. After a change the `session` event comes again with the new `width` and `height`. |
| `direct` | `possible`, `enabled`, `has_password`, `port`, `discoverable`, `listening`, `problem`, `addresses`, `callers`, `saved`, `recent`: everything about direct connections, at the start and after each change. `possible` is empty, or why this computer cannot be reached this way: `service` (this program does not share it) or `wayland`. `problem` is empty or `port_taken` (tried again every ten seconds). `callers` may use this computer without the password, `saved` are the ones this computer uses; both hold `device_id`, `name`, `platform`, `address`, `last_used` (Unix seconds, 0 for `saved`) and `system` (what a saved one said it runs). `recent` holds the last 200 connections and wrong passwords, oldest first: `at`, `name`, `address`, `seconds`, `result` (`connected`, `wrong_password`, `too_many`, `not_known` or `busy`). `on_server` in `saved`: the id of the computer of this person's server that it has proven to be, or null; looked at again after each `devices` |
| `direct_key` | `public_key` |
| `direct_found` | `items`, `problem`: the computers found on the network that are not saved, after each change and after each `direct_search`. Each has `device_id`, `name`, `platform`, `address`. It is only their word: nothing is proven before a connection. `problem` is empty, `looking` while the first question is out, `no_network`, or `not_allowed` (macOS keeps the app from the local network) |
| `direct_marked` | `id` |
| `direct_given` | `given`: goes to the program that takes over and nowhere else; it holds the password's record |
| `direct_failed` | `address`, `device_id`, `code`, `wait` | A direct connection did not come about. `code`: `bad_address`, `not_own_network`, `no_answer`, `older` or `newer` (the other app is), `wrong_password`, `too_many` (wait `wait` seconds), `not_known` (it wants the password again), `busy`, `changed` (another computer than the one that was saved), `itself` (this computer's own address), `broken`. |
| `error` | `code`, `message`, `session_id` |

`state` of a session: `requested`, `connecting`, `connected`, `reconnecting`, `ended`.

`refused` in `state` says that the server does not let this computer sign in. `removed`: the server says that it
was removed there (its code `DEVICE_REMOVED`). `unknown`: refused three times in a row, and the server does not say
why; it may have been restored from an older backup. Empty otherwise, and again after a sign-in that works or a new
enrollment. The core forgets nothing because of it. It goes on trying, but more rarely: after 2 seconds, 30
seconds, and then every 5 minutes, each up to a fifth longer. It is never longer, because a refusal does not prove
that the real server said it. A server before 0.11 counts every refused sign-in by address, so there several refused
computers can keep out the others behind the same address. When the server says
"too many tries" (429), the core waits as long as it asks for (`Retry-After`, else a minute), but 5 minutes at most and also up to a fifth
longer, and that is no refusal.
A server that cannot be reached is tried again after 30 seconds at most.

`app_only` in `state` says that the server keeps this computer only as an app, because the system service took its
place: nobody can connect to it through the server. The server says it at every sign-in (one before 0.11 does not, and
then it is null: not known, which is not a no). It stays while the server is away, is null again after a new enrollment,
and is not kept in a file: after a start it is null until the first sign-in.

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

An app that can reach the computer's secure hardware gives the core a key store in `Config.hardware`: the
trait `KeyStore`, which can make a P-256 key, give its public key, sign with it and delete it. The core then makes the device key there at enrollment and keeps only a
handle (`device.hwkey`). The store must never ask the person for anything: sessions start while nobody is
at the computer.

- macOS: the Secure Enclave, through CryptoKit, in the app's small Swift part. The handle is a sealed copy
  only that Mac's Secure Enclave can use; nothing goes in a keychain. Tested on one Apple silicon Mac.
- Windows: the TPM, through the Microsoft Platform Crypto Provider (`apps/desktop/src-tauri/src/tpm.rs`). The
  handle is the key's name. Tested on one Windows 11 machine's TPM.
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

`identity.json` (server, device id, name, the switches for unattended access and for files), `asking.json` (a request to be added that is out; it also notes the yes before anything of an old enrollment is replaced and goes last, so that the next start can finish what a stop interrupted), `device.key` (or `device.hwkey`, the handle of a key in secure hardware), `pins.json` (other devices' keys), `refresh.token`.
`direct/` holds what belongs to direct connections and stays when a server is left: `book.json` (the two switches, the port,
this computer's own id, the two lists), `device.key` or `device.hwkey` (a key of its own), `password.json` (the password's
record, not the password), `limits.json` (wrong passwords), `recent.json`.
The folder is mode 0700 and the files 0600.

## Things found while building it

- **A still screen sends no pictures.** libwebrtc reports "nothing new" while the screen does not change. The
  first version took that for a refused permission and ended the session. Now the newest picture is sent again
  four times a second, and only five seconds with no picture at all counts as a refusal.
- **On macOS the screen capturer is let go of after every session.** The library has no pause, and macOS goes on
  delivering pictures to a capturer that nobody asks for any (found 2026-12-25, up to 0.8.0; the pictures were thrown
  away). Until then the capturer was kept, because letting go of it had left a second copy of the test agent without
  pictures. That happens only between two command-line programs: macOS' capture service then keeps cutting one
  connection for the other. Two apps, or an app and a command-line program, do not disturb each other. So never test
  capture with two copies of the agent on one Mac while the first one still runs.
- On Windows and Linux the capturers are kept. Not checked: whether Windows goes on capturing between sessions.
- Hardware H.264 encoding and Retina-resolution capture are still unproven (the questions from Phase 0).
- **Linux needs clang 21 or newer and lld.** The prebuilt libwebrtc is made with a newer clang than Debian 13
  ships, and GNU ld needed more than 2 GB to link it. The build image takes clang and lld from apt.llvm.org.
  libwebrtc's screen-sharing code for Wayland also needs GLib and GIO at link time (`engine/build.rs`).
- **Linux input is X11 only.** XTEST moves the pointer and presses keys by key number (the kernel's number
  plus 8). A Wayland session has no such call for a normal program, so there the core says "control not
  available" and a host is watch only. The remote-desktop portal would be the way; it is not built.
- **Windows is unproven.** `engine/src/windows.rs` (SendInput with scan codes) compiles and its unit tests
  pass on Windows, but no session has been run with a Windows computer as host in a test. Capture on
  Windows has not been seen working either.

## Tests

- `cargo test` in `core/`: the signed messages against the shared vectors, replays and wrong keys, and a computer
  that its server refuses (against a server the test plays).
- `scripts/e2e-core.sh <image>`: two real cores and a real server in the image. Enrollment, sign-in, a real
  WebRTC session with pictures, peer verification, input, a changed key. `REMVANTA_E2E_RELAY=<LAN address>`
  forces everything through the relay. `REMVANTA_E2E_PATTERN=1` sends a drawn picture instead of the screen,
  for machines with no screen permission.
- `remvanta-agent --state DIR capture-check` says what screen capture gives on this computer.
- `scripts/e2e-linux.sh <image> <LAN address>`: this computer controls a Linux container with a virtual X11
  screen. The pointer position, a click and a key are read back from the Linux X server.
- `scripts/e2e-desktop.sh <image>`: the desktop app on a virtual screen, as the computer that is used. The test agent is
  the controller.
- `scripts/e2e-core.sh` with `REMVANTA_E2E_MAC_APP=<the built app>`: the desktop app on a Mac with its
  Secure Enclave key.
