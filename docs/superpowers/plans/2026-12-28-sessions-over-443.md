# Sessions over port 443 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A computer can be used from the web page with only port 443 open at the owner's reverse proxy: picture, mouse, keys, clipboard, files and sound.

**Architecture:** The browser and the computer each open a second WebSocket to the server (`/ws/v1/tunnel`), and the server passes sealed frames between them that it cannot read. Every session starts there, so there is a
picture at once, and moves to WebRTC when that connects. When WebRTC fails or breaks, the session goes on through the tunnel.

**Tech Stack:** Rust (`openh264` 0.9.10 built from source with `nasm`, `aes-gcm`, `hkdf`, `p256` ECDH), Go (`coder/websocket`), TypeScript (WebCodecs, WebCrypto).

**Spec:** `docs/superpowers/specs/2026-12-26-one-server-one-page-design.md`, part 3

## What the trial showed (2026-12-28, thrown away after)

A drawn desktop of 1920 x 1080, one encoder for all systems, limit 33 ms a picture. "Work" is typing and scrolling, "motion" is the whole screen changing.

| | Work, median | Motion, median | Without `nasm` (work / motion) |
|---|---|---|---|
| Mac (Apple chip) | 9 to 10 ms | 15 ms | not needed there |
| Linux | 9 to 11 ms | 19 ms | 23 to 26 / 47 ms |
| Windows | 9 to 11 ms | 21 ms | 35 to 59 / 90 ms |

- Linked into one program with libwebrtc on all three systems, and both encoders ran at the same time.
- Mac to Chrome 159 and Firefox 162 on the same computer: 28 to 30 pictures a second, 14 to 19 ms from taken to shown.
- The encoder does not keep to its bitrate for motion: 25 Mbit/s when 6 were asked for. On a line of 4 Mbit/s that gave 3.6 pictures a second, 560 ms late. Task 4 is there for this.
- **Not tried:** Safari, a real screen, sound, a proxy or the internet in between.

## Global Constraints

- The server never sees picture, sound, input, clipboard or files. It logs no content and no names; it may count bytes.
- Signed messages keep their version. `remvanta/peer-binding/v1` and the vectors that exist do not change; new vectors go in a new file.
- Nothing leaves a computer before the peer's signature was checked, on the tunnel as on WebRTC.
- Older apps with the new server, and the new app with an older server, work as they do today over WebRTC.
- The server stays plain HTTP on 8080 behind the proxy. No new port. The console keeps its strict CSP and no UI framework.
- Lease, Stop, revoking and the banner end a tunnel exactly as they end WebRTC.
- `cargo` builds for x86_64 stop with a clear message when `nasm` is missing: a slow encoder must never be shipped unnoticed.
- Port 3478 stays in the image. The compose example has it commented out only after Task 9 passed.

## Decisions made here (the spec left them open)

| Question | Decision | Why |
|---|---|---|
| Keys | A fresh P-256 ECDH pair on each side for each tunnel connection, signed with the device key; HKDF-SHA256; AES-256-GCM, one key for each direction | All of it is in every browser's WebCrypto |
| VP8 as a second format | **No** (changes the spec) | A browser that cannot decode H.264 with WebCodecs keeps today's WebRTC path. A second encoder is not worth it for that |
| Who chooses the path | The page. It says `path` on the tunnel once WebRTC shows its first picture, or when it breaks | One side decides, so the two never disagree |
| Where files go | On the path in use at the first file message, for the rest of the session. The page waits up to 5 s for WebRTC first | A transfer never moves between paths in the middle |
| Sound | Opus at 128 kbit/s if `libopus` links beside libwebrtc on all three systems (Task 6, step 1), else 16-bit samples, silence left out | Not tried yet |
| How it is announced | The page adds `"tunnel": 1` to `rtc.hello`. Hosts before 0.14 read only the nonce there. A new host offers a tunnel only after seeing it | The page always comes from the server, so the server has the route too |
| Testing it at home | A switch "Always through the server" on the page of a computer. The path is always shown | At home the two connect directly, which would hide the new path |

## The tunnel on the wire

**Signaling** (opaque to the server, passed on like `rtc.offer`): `tunnel.offer` from the host, `tunnel.answer` from the page, each `{"n": N, "key": "<65 bytes, base64url>", "binding": {v, device_id, nonce, signature}}`. `n` starts at 1 and
grows by one with each new tunnel of the session; a number not higher than the last one is refused.

**Signed bytes** (length-prefixed fields as in `docs/security/peer-binding.md`): label `remvanta/tunnel-binding/v1`, role `offer` or `answer`, session id, signer's device id, peer's device id, capability hash, policy revision, grant expiry, `n` (4 bytes),
signer's ECDH key (65 bytes), peer's ECDH key (65 bytes in the answer, empty in the offer), signer's nonce, peer's nonce.

**Keys:** `HKDF-SHA256(secret = ECDH x coordinate, salt = SHA-256(offer's signed bytes || answer's signed bytes), info)`, 32 bytes, with info `remvanta/tunnel/v1 host` for what the host sends and `remvanta/tunnel/v1 controller` for the other way.

**Frame:** one binary WebSocket message: 1 byte kind, 8 bytes counter (big-endian, from 0), then the sealed data. IV: 4 zero bytes and the counter. The first 9 bytes are the additional data. The receiver takes only exactly the next counter; anything else ends the
tunnel. At most 32,768 bytes of content in a frame.

| Kind | Content |
|---|---|
| 1 `control` | The messages of `contracts/control.md`, and `path` (`{"t":"path","to":"tunnel"\|"rtc"}`), `ack` (`{"t":"ack","n":N}`), `key` (`{"t":"key","n":N}`: send a whole picture; N is the last picture that arrived, shown or not, 0 for none) |
| 2 `clipboard` | 1 byte "last piece", then a piece of the message |
| 3 / 4 `files` text / binary | As on the files channel, pieces as above |
| 5 `picture` | 1 byte flags (1 = last piece, 2 = whole picture), 4 bytes picture number, then a piece of H.264 (Annex B) |
| 6 `sound` | 4 bytes number, then one packet of 20 ms |

The host sends waiting frames in the order control, sound, clipboard, picture, files.

## Review Focus

- The proxy or Wi-Fi cuts the tunnel for a few seconds: the page shows "reconnecting", a new tunnel with new keys comes up, no key stays held down (Task 5).
- The laptop with the browser sleeps for an hour and wakes: the session has ended, nothing is replayed and nothing is shown from before (Task 7).
- A browser tab in the background stops decoding: the host stops encoding within 2 s instead of filling memory, and starts with a whole picture (Task 4).
- The screen changes size, or another screen is chosen, while on the tunnel: the picture follows and clicks land in the right place (Task 7).
- WebRTC goes up and down again and again: the picture never goes black for longer than 1 s and the path label is right (Task 5).

### Task 1: The encoder in the core
**Files:** Create `core/crates/engine/src/encode.rs`, `core/crates/engine/build.rs`; modify `core/Cargo.toml`, `core/build.Dockerfile`, `apps/desktop/build.Dockerfile`, `.github/workflows/{ci,release}.yml`, `apps/desktop/build.ps1`, `CONTRIBUTING.md`
**Interfaces:** Produces `Encoder::new(width: u32, height: u32) -> Result<Encoder>`, `encode(&mut self, picture: &I420Buffer, whole: bool) -> Result<Option<Encoded>>`, `set_kbps(&mut self, kbps: u32)`, `struct Encoded { data: Vec<u8>, whole: bool }`

- [ ] Test `first_picture_is_whole_and_decodes`: encode 3 pictures of the test pattern; the first has `whole == true` and holds SPS, PPS and IDR; `openh264`'s decoder gives 3 pictures of the same size
- [ ] Test `a_whole_picture_on_request`: picture 10 with `whole = true` gives `Encoded.whole == true`
- [ ] Test `runs_beside_libwebrtc`: a libwebrtc H.264 loopback decodes at least 10 pictures while `Encoder` encodes 60
- [ ] `build.rs`: on x86_64 without `nasm` stop with "Remvanta needs nasm to build a fast video encoder: https://www.nasm.us"
- [ ] `nasm` in both Dockerfiles and all Windows and Linux jobs, from a fixed version with a checked SHA-256 where it is downloaded; licences of openh264 in the notices
- [ ] Core tests green on Linux, Windows and Mac; commit

### Task 2: Keys and frames, written twice and held to vectors
**Files:** Create `core/crates/protocol/src/tunnel.rs`, `apps/console/src/viewer/tunnel-crypto.ts`, `contracts/vectors/tunnel.json`; modify `docs/security/peer-binding.md`, `server/internal/secure` tests (third check of the signed bytes)
**Interfaces:** Rust `TunnelBinding::message() -> Vec<u8>`, `struct Keys`, `Sealer::seal(kind: u8, data: &[u8]) -> Vec<u8>`, `Opener::open(&mut self, frame: &[u8]) -> Result<(u8, Vec<u8>), Error>`; TypeScript `tunnelBindingMessage`, `class Sealer { seal(kind, data) }`, `class Opener { open(frame) }` with the same meaning

- [ ] Vectors with fixed test keys: both signed messages, both derived keys, two sealed frames each way. Written once
- [ ] Tests in both languages: vectors match; a changed byte, a repeated, skipped or older counter, a frame of the other direction, a cut frame, and a key that is not on the curve are all refused, and after one refusal the `Opener` opens nothing more
- [ ] Commit

### Task 3: The server passes frames
**Files:** Create `server/internal/api/tunnel.go`, `tunnel_test.go`, `migrations/0016_tunnel_route.sql`; modify `http.go`, `signal.go`, `sessions.go`, `overview.go`, `contracts/openapi.yaml`, `docs/guides/https.md`
**Interfaces:** `GET /ws/v1/tunnel?session=<id>` with a device token, subprotocol `remvanta.tunnel.v1`; `rtc.state` accepts route `server`; relay types `tunnel.offer`, `tunnel.answer`

- [ ] Tests: two ends of a granted session pass 1,000 binary messages each way in order; a third device, a session not granted, an ended session and a text message are refused; the answer for "not yours" and "not there" is the same 404
- [ ] Test: a slow reader slows the sender (at most 4 messages of memory for each direction), and a reader that takes nothing for 10 s is cut
- [ ] Test: `finish()`, `revokeSessions()`, a lost lease and a removed device each cut both ends within 1 s
- [ ] Test: a new connection of the same device for the same session replaces the old one; messages over 40 KB are refused
- [ ] Route becomes the last one reported, so a session that moves to WebRTC shows it; the overview counts `server`; migration adds `server` to the check
- [ ] `go test -race` green; commit

### Task 4: Speed that fits the line
**Files:** Create `core/crates/engine/src/pace.rs`
**Interfaces:** `Pace::new(now: Instant)`, `may_encode(&mut self, now) -> bool`, `sent(&mut self, n: u32, bytes: usize, now)`, `acked(&mut self, n: u32, now)`, `kbps(&self) -> u32`, `max_width(&self) -> u32`

Rules: start at 4,000 kbit/s, between 300 and 12,000. A picture that took over 150 ms longer than the fastest so far: rate x 0.7, at most once every 300 ms. All under 60 ms for 1 s: rate x 1.05. After a picture of B bytes the next one waits B x 8 / rate, so motion that the
encoder does not hold to its rate costs pictures and not delay. At most 3 pictures without an `ack`; none for 2 s: stop, and start with a whole picture. Under 1,500 kbit/s the picture is at most 1,280 wide, back to 1,920 above 2,500.

- [ ] Tests with a simulated line: 4 Mbit/s with the encoder's real sizes for motion stays under 300 ms in 95 of 100 pictures; 20 Mbit/s reaches 12,000 within 30 s; from 20 to 1 Mbit/s recovers within 3 s; no acks stops within 2 s
- [ ] Commit

### Task 5: The computer's side
**Files:** Create `core/crates/engine/src/tunnel.rs` (the socket, order of sending, pieces); modify `capture.rs` (a picture goes to one or two takers), `runtime.rs`, `rtc.rs`, `wire.rs`, `files.rs`, `docs/core-interface.md`, `contracts/control.md`
**Interfaces:** `trait PictureSink: Send { fn picture(&self, p: &VideoFrame<I420Buffer>); }` for both paths; `tunnel::start(url, token, keys, emit) -> Tunnel`; events reach the session loop as today's `RtcEvent` so that every rule there (verified, connected, granted, limits) stays in one place

- [ ] Tests with a test server: input before the answer was verified does nothing; control without the grant does nothing; WebRTC failing while the tunnel is up does not end the session; both failing ends it with `connection_lost`; keys are released on a cut and on every change of path
- [ ] Test: a new tunnel uses `n + 1` and new keys; an old answer is refused
- [ ] Capture and encoding run only while a path needs them; the encoder stops within 1 s of `path: rtc`
- [ ] The socket trusts what the signaling socket trusts (`system_trust`); it is not opened for a page that did not say `tunnel`
- [ ] Commit

### Task 6: Sound
**Files:** Create `core/crates/engine/src/sound_out.rs`; modify `audio.rs`, `apps/console/src/viewer/tunnel.ts`
- [ ] Step 1, a trial of an hour at most: `libopus` from source beside libwebrtc on the three systems. It decides the format, and the result is written into this plan
  - **Result (2026-12-28): yes, Opus.** The crate `opus` 0.4.0 (`opusic-sys` 0.7.9, libopus 1.6.1, needs CMake) links and runs beside libwebrtc on the Mac (arm64), Linux and Windows (x86_64, crt-static): a tone of 440 Hz went through both at the same time.
    libwebrtc has a copy of Opus of its own (it does not say which version). In the link maps of the test programs on all three systems every part of Opus comes from ours, none from the other copy, so today's sound over WebRTC uses 1.6.1 too. No symbol was defined twice.
- [ ] Tests: a 440 Hz tone is heard as 440 Hz on the page; `nosound` stops recording; sound that is more than 200 ms late is dropped, not played late
- [ ] Commit

### Task 7: The page
**Files:** Create `apps/console/src/viewer/tunnel.ts`, `picture.ts` (decoder to canvas); modify `viewer/session.ts`, `viewer/files.ts`, `pages/{control,sessions,overview}.tsx`, `api.ts`
**Interfaces:** `class Tunnel { send(kind, data): void; readonly buffered: number; close(): void }`; `Files` takes `{ send, bufferedAmount }` instead of a data channel; `SessionState.route: "" | "direct" | "relay" | "server"`

- [ ] Tests: a tunnel offer with a wrong key, nonce, number or signature ends in `peer_unverified`; without `VideoDecoder` or H.264 the page does not say `tunnel`; a decoder error asks once for a whole picture; WebRTC's first picture sends `path: rtc`, its loss sends `path: tunnel`
- [ ] Shown words: "Direct", "Through the relay", "Through the server (443)". Switch: "Always through the server", kept in this browser for each computer
- [ ] Clicks land right on canvas and video alike, also after a change of size; the canvas has the same label for screen readers
- [ ] Commit

### Task 8: Tests of the whole way, in CI
**Files:** Create `scripts/e2e-tunnel.sh`; modify `scripts/{ci-plan.sh,ci-plan-test.sh,e2e-browser-control.sh,e2e-linux-pc.sh,e2e-windows-service.sh}`, `.github/workflows/ci.yml`
- [ ] Only 8080 published, behind nginx and behind Caddy, no other port reachable, with real Chrome and Firefox (Playwright's own Chromium may lack H.264: check first). Picture, input, clipboard, a 50 MB file each way with its checksum, sound
- [ ] Network cut for 5 s; line held to 4 Mbit/s and 100 ms; 30 minutes at one go with memory of host, server and page not growing
- [ ] The switch from tunnel to WebRTC and back, 20 times
- [ ] An old app (0.13.1) with the new server, and the new app with a 0.13.1 server
- [ ] Commit

### Task 9: Security review, real systems, words, release 0.14.0
- [ ] Fresh security review of Tasks 2, 3 and 5; everything it finds is fixed
- [ ] By hand on the test machines: a real screen on Windows (also the lock screen through the service), Linux and Mac; Safari 26 or later on the Mac; every release test in the private notes
- [ ] ADR 0024 (replaces point 11 of 0021 and the VP8 line of the spec); `install.md` (ports), `https.md`, `features.md`, `tested.md`, README, website, pictures; and **Before you update** in the changelog: who has these ports open may close them once all computers run 0.14.0
- [ ] The list of open and untested points is empty or accepted by the owner before the tag
- [ ] Right after the image is published: comment out 3478 and 49160 to 49179 in `docker-compose.yaml` on `main` (ADR 0024, point 8)
- [ ] After the release: two real computers, through a real reverse proxy, with "Always through the server" on, from home and from another network
