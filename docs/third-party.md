# What Remvanta is built with

Remvanta is released under the [MIT License](../LICENSE).

The server image contains PostgreSQL (PostgreSQL License), coturn (BSD 3-Clause) and tini (MIT). The server
uses pgx (MIT), google/uuid (BSD 3-Clause), golang.org/x/crypto (BSD 3-Clause), coder/websocket (ISC) and
go-webauthn (BSD 3-Clause).
The image also contains guacd from Apache Guacamole (Apache 2.0), which uses FreeRDP (Apache 2.0) and
LibVNCClient (GPL 2.0 or later), from Debian's packages. guacd runs as a separate program next to the server.
The web console uses React (MIT), qrcode-generator (MIT), guacamole-common-js (Apache 2.0), @noble/hashes (MIT) and the Inter
typeface (SIL Open Font License).

It builds on libwebrtc (BSD 3-Clause) through the LiveKit `libwebrtc` crate (Apache 2.0). The desktop app is
built with Tauri (MIT or Apache 2.0) and React (MIT). Its AppImage carries WebKitGTK and GTK (LGPL) and the
libraries they need; on Windows and on a Mac it uses the system's web view. About, Third-party licenses in
the app lists everything inside it. The interface uses the Inter typeface (SIL Open Font License).
