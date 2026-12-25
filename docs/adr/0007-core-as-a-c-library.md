# 0007: The apps link the core as a C library and talk to it in JSON

Date: 2026-12-19. Status: replaced by [0014](0014-one-desktop-app.md) on 2026-12-20. The one desktop app links
the core as a Rust crate; the C library is gone. The commands and events are the same.

## Decision

1. The Rust core is built as one dynamic library with a small C interface (`core/crates/ffi`). Commands and
   events are JSON text. Only video frames cross as raw memory.
2. The same interface serves SwiftUI, WinUI 3 (C#, P/Invoke) and Qt (C++).
3. The host creates the WebRTC offer, after it has the controller's nonce.
4. The device key is a file in the state folder that only the user can read. Every session says so
   (`key_protection: software`) and the apps show it when codes are compared.
5. On macOS the core keeps one screen capturer for the life of the process. (No longer: since 2026-12-25 it is let go
   of after every session, see `docs/core-interface.md`.)

## Why

- Three apps in three languages need one description of the core. A generated binding per language (UniFFI,
  cxx, csbindgen) would be three tools to keep working. JSON over seven C functions is easy to read, easy to
  log without payloads, and the command-line agent uses the same commands, so the end-to-end test covers what
  the apps use.
- JSON costs little here: a few messages a second. Pointer moves are small. Frames do not go through JSON.
- The host offers because the host owns the media: it adds the screen track and opens the data channels, and it
  must not send anything before it has checked the controller.
- A hardware-held key (Secure Enclave, TPM) needs signed, provisioned builds on each platform. Decision record
  0005 allows a software key if it is shown honestly. Hardware keys come with the release work in Phase 5.
- The capturer is kept because dropping it broke capture for other libwebrtc programs (see
  `docs/core-interface.md`).

## Cost

- The interface is stringly typed: a misspelled field is found at run time. The apps keep the JSON in one file
  each, and the core answers an unknown command with an `error` event.
- The macOS library is about 26 MB.
- A software key can be copied by anything that runs as the user.
