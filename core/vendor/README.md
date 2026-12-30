# A library that is carried here for a while

`openh264-sys2` is the unchanged package 0.9.10 from crates.io (SHA-256 of the package:
`b8de206369120cab1be98e587adad1389e2ec00b63c62cdb3c13238000c1290a`, without its `Cargo.lock` and `Cargo.toml.orig`), with one repair of
OpenH264's makers on it: [cisco/openh264#4046](https://github.com/cisco/openh264/pull/4046) of 2026-11-20, here as `openh264-task-teardown.patch` without its tests.

**Why.** All encoders of a process share one group of threads. When one closed while another was still open, it did not wait for its last thread, which
then wrote into memory that was free again. Now and then the program ended. Remvanta has two encoders at such moments: on Linux and Windows its own, for
pictures through the server, and the one in libwebrtc, for which the linker takes this library too; on every system the old and the new one when the size of the picture changes. The makers repaired it after their version 2.7.0, and no version has the repair yet.
The test `one_closes_while_another_goes_on` in `crates/engine/src/encode.rs` does what went wrong.

**When it can go.** As soon as `openh264-sys2` comes with an OpenH264 that has the repair: take the new version, then delete this folder, the two `[patch.crates-io]` parts
(`core/Cargo.toml`, `apps/desktop/src-tauri/Cargo.toml`) and `"vendor"` under `exclude`. `scripts/openh264-repair.sh` says when, and the weekly audit asks it.
