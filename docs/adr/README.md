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
| [0007](0007-core-as-a-c-library.md) | The apps link the Rust core as a C library and talk to it in JSON |
| [0008](0008-unattended-access.md) | Unattended access needs the policy, the host's own switch and a recent proof (its "known controller" rule was replaced by 0013) |
| [0009](0009-browser-viewer.md) | Replaced by 0012. The browser viewer was a view-only device with its own key |
| [0010](0010-updates-on-windows-and-linux.md) | The Windows and Linux apps update themselves through the core, with the Tauri updater as a library |
| [0011](0011-rdp-vnc-through-the-server.md) | Computers without the app are reached by RDP or VNC through the server, with guacd inside the image |
| [0012](0012-browser-controls.md) | A browser controls a computer that runs the app: view, control and clipboard |
| [0013](0013-unattended-trusts-the-server.md) | With nobody there, the host trusts its server's signed word about who is asking; being in the group is the permission |
| [0015](0015-updates-installed-with-nobody-asked.md) | A computer may install an update with nobody asked, when its switch is on and nobody is connected (0014 is kept for the one desktop app) |
