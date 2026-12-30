# Versions

The versions in use, as the lock files have them on 2026-12-29. Check again before pinning anything new; do not rely on this table.

| Item | Version | Used for |
|---|---|---|
| Go | 1.27.5 | Server |
| Rust | 1.100.1 stable (the development Mac has 1.99.1) | Core |
| `libwebrtc` crate | 0.5.2 (`webrtc-sys` 0.4.2) | Core, see decision record 0004 |
| `openh264` crate | 0.9.10 (with `openh264-sys2` 0.9.10, repaired: [core/vendor](../core/vendor/README.md)) | Core: its own H.264 encoder, built from source |
| nasm | 3.02 on the Windows test machine and in CI (its own site or the Internet Archive), Debian 13's package in the Linux build images | Building `openh264` for x86_64 |
| `opus` crate | 0.4.0 (with `opusic-sys` 0.7.9, libopus 1.6.1) | Core: the sound encoder for the tunnel, built from source |
| CMake | 4.x on the Macs and the Windows test machine, Debian 13's package in the Linux build images | Building `opus` |
| Ninja (Windows) | 1.x, from Visual Studio or on the PATH (GitHub has it) | Building `opus`: without it the sound encoder is not optimised |
| tokio | 1.55.0 | Core |
| tokio-tungstenite | 0.30.0 | Core signaling, proof |
| p256 / ed25519-dalek / sha2 | 0.14.0 / 3.0.0 / 0.11.3 | Core: device key, grant check, hashes |
| reqwest / rustls | 0.13.5 / 0.23.49 | Core: API calls |
| rustls-platform-verifier | 0.7.1 | Core: the signaling socket trusts the system's certificates, as reqwest already does |
| core-graphics | 0.25.0 | Core on macOS: input and permission checks |
| serde / serde_json / uuid | 1.0.230 / 1.0.157 / 1.30.0 | Core |
| maxim-lobanov/setup-xcode | 1.7.0 | CI |
| PostgreSQL | 17.12 | Server image |
| pgx | 5.14.1 | Server |
| coturn | 4.6.1 (Debian 13 package; upstream is 4.19.2) | Server image. Debian's package is used for its security updates. To revisit in Phase 1 part B. |
| Debian | 13 (trixie) slim | Server image base |
| tini | 0.19.0 | Server image |
| golang.org/x/crypto | 0.62.0 | Server |
| google/uuid | 1.6.0 | Server |
| coder/websocket | 1.8.17 | Server signaling |
| go-webauthn/webauthn | 0.18.2 | Server, passkeys |
| fxamacker/cbor | 2.10.0 | Server tests (comes with go-webauthn) |
| kin-openapi | 0.154.0 | Server tests |
| govulncheck | 1.11.0 | CI |
| Node.js | 26.15.1 LTS | Console build |
| pnpm | 12.30.1 | Console build. The lockfile also pins pnpm itself. |
| React | 19.3.1 | Console |
| Vite | 8.4.6 (`@vitejs/plugin-react` 6.4.0) | Console build |
| TypeScript | 7.1.2 | Console |
| Vitest | 5.1.2 | Console unit tests |
| Playwright | 1.66.1 | Console end-to-end test |
| Caddy, nginx (test images only) | 2.11.9, 1.30.9 | `scripts/e2e-browser-control.sh` with `REMVANTA_E2E_PROXY`, `scripts/e2e-tunnel.sh`: the reverse proxy in front of the server |
| Alpine (test image only) | 3.25.1 | `scripts/e2e-tunnel.sh`: makes a line slow, or cuts it |
| Inter (`@fontsource-variable/inter`) | 6.0.1 | Console typeface, served by the server itself |
| `@noble/hashes` | 2.5.1 | Console: the check of a file that comes from a computer |
| qrcode-generator | 2.0.4 | Console, the two-step setup code |
| Xcode | 27.2 on the development Mac, `^27.0` in CI | Desktop app on a Mac (its Swift part) |
| x11rb | 0.14.0 | Core on Linux: mouse and keyboard through XTEST. Desktop app on Linux: the service's banner and question |
| Debian cloud image, QEMU (test only) | Debian 13 "generic", QEMU from Debian 13 | `scripts/e2e-linux-pc.sh`: the small virtual PC with a sign-in screen |
| windows-sys | 0.101.0 | Core on Windows: mouse and keyboard through SendInput. Desktop app on Windows: the device key in the TPM |
| clang and lld | 21.1 (apt.llvm.org) | Linux build: the prebuilt libwebrtc needs clang 21 or newer |
| cargo-about | 0.9.3 | Third-party license texts in the desktop app |
| Tauri | 2.13.1 (`@tauri-apps/cli` 2.13.1) | Desktop app |
| Tauri plugins | updater 2.14.1, opener 2.7.3, single-instance 2.5.5 | Desktop app |
| windows-registry | 0.101.0 | Desktop app on Windows: the start-up entry |
| NSIS | 3.13 on the Windows test machine; what `choco` gives in CI | Windows installer |

GitHub Actions are pinned by commit in the workflow files, with the version in a comment.
