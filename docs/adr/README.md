# Decision records

Remvanta started from the owner's private implementation kit: a written plan with ideas and guidance. The kit
is not part of this repository. Each file here records one decision made while turning it into a product, with
the reason. Where a record and the kit disagree, the record wins.

| No. | Decision |
|---|---|
| [0001](0001-scope-and-order.md) | First release covers the server and the desktop apps; macOS first; mobile later |
| [0002](0002-single-container.md) | The server ships as one container in the two-file Compose style |
| [0003](0003-license-signing-distribution.md) | MIT, public repository, no Windows code signing |
| [0004](0004-libwebrtc-source.md) | libwebrtc comes from the `libwebrtc` Rust crate for now |
| [0005](0005-peer-binding.md) | How two devices verify each other |
| [0006](0006-api-contract-gaps.md) | What the API contract still lacks, as the Phase 1 work list |
| [0007](0007-core-as-a-c-library.md) | Replaced by 0014. The apps linked the Rust core as a C library and talked to it in JSON |
| [0008](0008-unattended-access.md) | Unattended access needs the policy, the host's own switch and a recent proof (its "known controller" rule was replaced by 0013) |
| [0009](0009-browser-viewer.md) | Replaced by 0012. The browser viewer was a view-only device with its own key |
| [0010](0010-updates-on-windows-and-linux.md) | The Windows and Linux apps update themselves from a signed feed with one project key (the updater itself is Tauri's own since 0014) |
| [0011](0011-rdp-vnc-through-the-server.md) | Replaced by 0021. Computers without the app were reached by RDP or VNC through the server, with guacd inside the image |
| [0012](0012-browser-controls.md) | A browser controls a computer that runs the app: view, control and clipboard (files and sound too since 0021) |
| [0013](0013-unattended-trusts-the-server.md) | With nobody there, the host trusts its server's signed word about who is asking; being in the group is the permission |
| [0014](0014-one-desktop-app.md) | One desktop app for Mac, Windows and Linux, built with Tauri around the Rust core; the three separate apps are gone (since 0021 it only shares its computer) |
| [0015](0015-updates-installed-with-nobody-asked.md) | A computer may install an update with nobody asked, when its switch is on and nobody is connected |
| [0016](0016-system-service-on-windows.md) | A system service makes a Windows PC reachable before anyone signs in (proposed, built in part) |
| [0017](0017-system-service-on-linux.md) | A system service makes a Linux PC reachable at its sign-in screen (proposed); a Mac at its login window is not built |
| [0018](0018-direct-connection.md) | Replaced by 0021. Two apps reached each other by address and password, on the own network, with no server |
| [0019](0019-try-before-install.md) | A new version is tried on the computer before it is installed |
| [0020](0020-found-on-the-network.md) | Replaced by 0021. Computers that took direct connections found each other on one network |
| [0021](0021-one-server-one-page.md) | One server and one web page: the app only shares its computer, a computer asks and is accepted, and direct connections, RDP and VNC are gone (its point 11, port 3478, was replaced by 0024) |
| [0022](0022-email-and-several-windows.md) | Email through the owner's mail server; one browser controls several computers in windows of their own; a computer that is removed leaves the list |
| [0023](0023-a-panel-beside-the-icon.md) | The icon in the menu bar or the tray opens a small panel; a double click opens the window; GNOME gets a short menu |
| [0024](0024-sessions-through-the-server.md) | A session goes through the server, sealed from end to end, when nothing else gets through: port 443 is enough |
| [0025](0025-server-and-apps-apart.md) | The server and the apps are released apart, each with a version of its own |
| [0026](0026-each-system-alone.md) | Windows, Linux and the Mac are released alone, each with a feed of its own |
