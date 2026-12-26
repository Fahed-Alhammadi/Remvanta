# 0011: Computers without the app are reached by RDP or VNC through the server

Date: 2026-12-20. Status: replaced on 2026-12-26 by [0021](0021-one-server-one-page.md): RDP and VNC were removed in 0.11.0.
Before that: accepted (part 2 of the browser-first design the owner approved on 2026-12-20,
`docs/superpowers/specs/2026-12-20-browser-first-design.md`; built on the owner's word "continue with the
RDP/VNC part").

## Why

The first releases needed the Remvanta app on both computers. The owner tried that between a Mac and a
Windows PC and found it too hard. Most computers already have a remote desktop service: Windows has Remote
Desktop (RDP), Linux has xrdp or a VNC server, a Mac has Screen Sharing (VNC). A browser can show those when
a server in the middle translates, the way Apache Guacamole does.

## Decision

1. **guacd inside the image.** `guacd` 1.6.0, the part of Apache Guacamole that speaks RDP and VNC, is
   compiled from the Apache source release (checksum pinned) with FreeRDP 3 and LibVNCClient from Debian.
   SSH, telnet, Kubernetes, sound and recording are left out. It runs as the `PUID` user and listens on
   `127.0.0.1:4822` inside the container only. It is never published.
2. **The Go server speaks to guacd itself.** It does the Guacamole handshake (`internal/guac`), so the
   computer's address and sign-in never reach a browser. The browser gets a WebSocket
   (`/ws/v1/gateway/{session}`) that carries Guacamole instructions. No Java, no Guacamole web application.
3. **The server filters what a browser may send.** Only whole instructions, and only those the session's
   grant allows: with view only, no keys and no mouse; without clipboard, no clipboard. A browser can never
   send `connect`, `select`, or anything about files, pipes, printing or sound.
4. **Such a computer is a device** with `connection` `rdp` or `vnc`, an address, a port and options. Its
   sign-in is either sealed with the server's master key and never given out again, or typed at each
   connection and kept in memory only until the tunnel opens.
5. **A connection is a session** like any other: it is in the session list and the audit log, has a time
   limit, and ends when the policy, the group or the person's rights change. Its route is `gateway`.
6. **Nobody at that computer is asked,** because nothing of ours runs there. So these sessions follow the
   rules of unattended access: the group's policy must allow unattended access, the person needs two-step
   sign-in, and a fresh proof that it is them. One person at a time per computer.
7. **Which addresses.** The server refuses its own addresses (loopback, the container's own interfaces,
   unspecified, multicast, link-local). Private network addresses are allowed: that is where these computers
   are. A name is looked up at each connection and checked again. guacd is given the checked address, not
   the name, unless the computer's certificate is to be compared with the name.
8. **Honest failure reasons.** Before guacd is asked, the server opens a plain connection to the computer.
   If nothing answers, the session ends as `unreachable`. guacd alone calls a switched-off computer a
   refused sign-in. A VNC server gives no reason when it turns a password down, so once the computer has
   answered, guacd's "could not connect" on VNC is recorded as `sign_in_refused`.
9. **The browser side** uses `guacamole-common-js` 1.6.0 from npm (Apache-2.0). That package is a community
   repackaging of Apache's own JavaScript, pinned by exact version and by the lockfile's hash. It is loaded
   only on the Connect page. Pictures are decoded without `data:` URLs, so the console's content rules stay
   as strict as before.

## What this gives up

- **The server sees the screen and the keys** of these sessions. Sessions between two Remvanta apps stay
  encrypted between the two computers; these do not. The README and the website say so.
- **The stored sign-in is as safe as the server.** Somebody with the server's data folder and its master key
  can read it. "Ask each time" avoids storing it.
- **The RDP certificate is not checked by default,** as in most RDP clients on a local network. The traffic
  is encrypted, but the server does not check which computer answers. There is a switch to check it.
- **VNC is often not encrypted** between the server and the computer. It belongs on a trusted network.

## Not decided here

- Controlling a computer that runs the Remvanta app from the browser (part 3).
- File transfer, sound and printing over RDP. They are off.
- ADR 0009 (browser viewer, view only) still stands until part 3 replaces it.

## Known gaps

- When the certificate is checked, guacd looks the name up a second time itself. Between the two look-ups
  the name could be pointed somewhere else by whoever controls it.
- Not tried against a real Windows PC or a Mac's Screen Sharing. The tests use xrdp and TigerVNC.
- The image grew from about 390 MB to about 600 MB.
