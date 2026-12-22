# Direct connection: use one computer from another by its address, with no server

Date: 2026-12-22. Status: approved by the owner on 2026-12-22. Not built yet.

"Decided" marks what the owner said. Everything else is a proposal by Claude that he can change.

## What it is for

Today two Remvanta apps need a Remvanta server to find and trust each other. The owner asked for what
Remmina does: type the address of a computer and use it, on macOS, Windows and Linux. The benefit he named:
install the app on two computers and get remote access without running a server at all.

Decided:
- Both ends run the Remvanta app. This is not an RDP or VNC client.
- The far computer has its own password ("Password per PC"). The server plays no part in this trust.

It must also fit the project's main goal: after the setup, nobody has to walk to the far computer.

## What a person sees

**On the far computer, page This computer, new part "Direct connections"** (also on a computer that is on no server)

```
 Direct connections                                          [ On ]
 Other computers on your network or VPN can use this one
 with its password. Nobody here is asked.

 Address     192.168.1.20   (also: 100.80.1.4)          [Copy]
 Password    Set                                      [Change…]

 Computers that may connect without the password
 Fahed's MacBook       last used today 14:10          [Remove]

 Recent connections                                     [Show]
```

- Off until a person turns it on. Turning it on asks for a password first. The app suggests a strong one that can
  be read and typed easily; the person may choose their own, 10 characters or more.
- The password is never shown again. It can only be changed. "Change" has a box "Also remove the computers
  that connect without it", ticked at first.
- Removing a computer, or turning the switch off, ends its session at once.
- The banner with Stop shows during a session, as today.

**On the near computer, page Computers, new part "By address"**

```
 By address
 [ 192.168.1.20                    ]  [Connect]

 Office PC        192.168.1.20        [Connect] [ … ]
 Living room      100.80.1.4          [Connect] [ … ]
```

- An IP address or a name, with an optional port (`192.168.1.20:47820`).
- The first time the app asks for the password. After that the two computers know each other by their keys and
  one click is enough. The password itself is never saved.
- `…` holds Rename, Change address and Remove. What to ask for (control, clipboard, files, sound, or view only)
  is chosen as for the other computers.
- The session window is the one there is now, with everything it has.

**First page of a new install:** a second choice, "Use without a server", next to pasting the console's line. It
leads to the main window with Computers, This computer and Settings. A server can be added later, and both ways
then work side by side.

**When it fails, the app says which of these it is:** nothing answers at this address (is Remvanta running
there, is direct connection on, is a firewall in the way); wrong password; too many wrong passwords, with the time
to wait; somebody is connected already; this is not the computer that was here before; the other app is too old or too new;
this is an internet address.

## Goals

- Two fresh installs reach a working session with no server, no account and no internet.
- The same in all nine pairs of macOS, Windows and Linux, Windows Home included. A Linux computer can be the far
  one only with an X11 desktop, as today; with any desktop it can be the near one.
- It works after a restart of the far computer with nobody there, as far as the app does today: at
  sign-in through the app's own start, at the sign-in screen through the system service (Windows, Linux on X11).
- Nothing changes for computers on a server.

## Not part of it

- RDP, VNC or SSH from the app.
- Trust handed out by the server. It can be added later: it would fill the same list of known computers.
- Connections over the internet without a VPN, port forwarding, or a relay.
- Finding computers on the network by themselves. A later step.
- The web browser as the near computer.
- The Mac at its login window (not built for the server way either).
- A Linux computer with a Wayland desktop as the far computer. The app cannot type or click there today, and Wayland
  asks a person before the screen is shared. The switch cannot be turned on there and the page says why.

It has failed if: a password can be learned by listening or by posing as the far computer; a person must accept at the
far computer; or turning it on opens a computer to the internet.

## Ways considered

| Way | For | Against |
|---|---|---|
| **Password per PC (chosen by the owner)** | No server at all, closest to Remmina | Each computer is looked after by itself; who knows the password gets in |
| Trust handed out by the server | No password, one place to add and remove | Needs a server first |
| Both together | Covers everything | More to build; the owner chose the password alone |
| The whole server inside each app | Reuses the server as it is | A database and accounts on every PC to connect two of them |

For the password itself: sending it through an encrypted connection was turned down. On a first connection
nothing proves who is at the other end, so a false computer at that address would be handed the password. A
password-authenticated key exchange (OPAQUE) proves it on both sides without sending it.

## How it works

**Identity.** The app makes a direct device id and a P-256 key the first time direct connection is used (Secure
Enclave, TPM, or file, as in `devkey.rs`). They are separate from the enrollment, because leaving a server
destroys that key and must not break direct connections. They stay until the person resets them.

**Listening.** While the switch is on, the core listens on TCP port 47820 on IPv4 and IPv6 (the builder checks that
the port is unassigned; it can be changed on the page). It accepts only callers from private and link-local
addresses and IPv6 unique local ones. 100.64.0.0/10 is used by Tailscale but also by internet providers, so it counts
only when it arrives on a VPN interface of this computer. The near side refuses other addresses too, after looking up a
name. Both use one shared rule, starting from `api::is_own_network`. There is no list of approved networks: a laptop
with the switch on also listens on a hotel's or cafe's network, where the password and the limits below protect it.
The page says so next to the switch.

**Handshake.** Length-prefixed messages over TCP, at most 64 KiB each, with a version in the first:

1. Noise `NN` (crate `snow`) gives an encrypted channel that proves nobody's identity yet, and a handshake hash.
2. Inside it, one of two proofs, each bound to that hash so it cannot be passed on to another connection:
   - *Known computer:* the host signs the hash, its role and its own device id with its direct key. The caller
     checks that against the key it has stored, and only then signs the hash, its role and both device ids. The host
     checks that against its list. So any allowed caller can learn the host's id and key, but nothing about who calls it.
   - *Password:* OPAQUE (crate `opaque-ke`, with Argon2id), with the hash as its context. Then each side sends
     its device id, name, platform and public key, with a signature, under the key OPAQUE produced. Both store the other.
   - *Replaced key:* a host whose key was replaced when the system service took over (below) also sends a statement
     signed by the old key that names the new one. A near computer that knows the old key accepts it and stores the new key.
3. The host sends the session: a new session id, the capabilities, and an expiry. The host lets in what was asked for.

Signed messages get their own labels (`remvanta/direct/v1`) and fixed test vectors, as ADR 0005 asks.

**The session.** From there it is today's session: `rtc.hello`, `rtc.offer`, `rtc.answer`, `rtc.ice` and `session.end` travel over this
channel instead of the server's socket, with the same signed peer binding. There are no STUN or TURN servers.
The grant has policy revision 0 and no server signature: the channel vouches for it. `judge()` in `grant.rs` is not
loosened; a grant from a server still needs the server's signature, and direct sessions have their own code path.
The channel carries a sign of life every 5 seconds; 30 seconds without one ends the session on both sides.

**One at a time.** While a computer is being controlled, by either way, another direct caller hears "busy", and a
session from the server is refused. Controlling another computer does not count. The server, its API and the console are
not changed: the refused session ends there with a reason they already know, and the console can show the computer as online
while a direct session runs. The same near computer connecting again replaces its own old session, so a dropped connection
does not lock it out.

**Wrong passwords and floods.** An attempt that does not finish counts as wrong. After 5 from one address in 15 minutes
that address waits; after 30 in an hour from all addresses password sign-in rests for 15 minutes. Known computers still get
in. Counts are kept across a restart. A caller has 10 seconds to prove itself. At most 8 may be unproven at once, 2 from one
address, and 4 more places are kept for addresses a known computer has connected from before. Someone on the same network who
uses many addresses can still get in the way; that is accepted.

**Stored on the far computer** (in the state folder, readable by its owner only): the OPAQUE record, never the password; the
list of known computers; the last 200 connections and refused attempts (time, name, address, length). **On the near computer:** names,
addresses and the far computers' keys.

## What changes in the project

- **Core:** new `direct` module (listener, caller, handshake, limits, stores). In `runtime.rs` each session gets its own identity
  (`own device id`, key) and its own way out (server socket or direct channel); both are global today. New commands
  (switch, set password, connect, forget, rename, change address) and events (direct state, known computers); session events say which way they came.
- **App:** the two parts and the first page above. Start at sign-in, and "install updates without asking", also count
  a computer with direct connection on, not only one on a server. The Computers page shows without a server.
- **Test agent:** options to host and connect directly.
- **System service:** where it is installed, the service listens, not the app, so the sign-in screen is reachable. It keeps its own
  identity, password and list. Changing them needs an administrator, as its switch does today. It can be set up
  without a server. The password reaches the elevated program over a private pipe, never on a command
  line or in a file.
  When the service is set up on a computer that already uses direct connection, it takes over the switch, the port,
  the password record and the list of known computers. The app's key belongs to the person's account and cannot move, so it signs
  the statement above for the service's new key. Near computers go on with one click. Removing the service does not hand
  anything back: the app starts with direct connection off, and the uninstall step says so first.
  The names of known computers and when they were last used can be read by anyone signed in on that computer, like the
  service's status today. Addresses and recent connections need an administrator.
- **Firewall:** Windows blocks the listener until an administrator allows it. Turning the switch on starts one administrator
  step that adds a rule for this program and port, for the own-network ranges only; the uninstaller removes it. If it is
  refused, the switch stays on and the page says other computers cannot reach this one yet. On Linux the page shows the
  command for `ufw` or `firewalld` when one is active. macOS asks by itself where its firewall is on.
- **macOS:** a usage text for the local network question, which the near Mac shows at the first connection.
- **Documents:** an ADR, the message contract, README, website, privacy page, changelog, screenshots.

## What is given up, said plainly

- Who has the password controls the computer. There is no second sign-in step.
- A lost laptop must be removed on each far computer it was used with.
- No groups, no policy, no central log. A server's admin does not see direct sessions and cannot stop them. The page says
  so on a computer that is on a server.
- On a hotel's or cafe's network, others there can reach the port and try passwords, within the limits.
- No outside security review has been done, as for the rest of the project.

## How it is tested

- Unit tests with a lying other side: wrong password, replayed or passed-on handshake, changed key, a true and a
  forged statement about a replaced key, a known computer that was removed, wrong version, oversized and half-sent messages, limits with a fake clock, addresses inside and outside the rule.
- On the Linux VM: two containers and no server; first connection by password, second without, removal ends the session,
  busy, restart of the far app, picture, typing, clipboard, file. In CI too.
- On the Windows VM: as far computer with the firewall rule, with and without the service, and as near computer.
- On the Mac: as near and as far computer. Mac to Mac needs a second Mac and is not tested until there is one.
- By hand, by the owner: Windows Home, a VPN, and two real computers in his home.
- A review by a fresh agent before the release, for security above all.

## Order and release

1. Core and test agent, with the tests between two containers.
2. The app's pages on all three systems, the firewall step, start at sign-in and updates.
3. The system service.
4. Documents, screenshots, security review.

All of it is built locally on one branch, then one push and one release (0.7.0), when the owner asks.
The AppImage fixes he wanted in the next update are separate work and are not described here.

## Settled after a reviewer read this

The reviewer asked seven questions. Claude settled them; the owner can change any: what moves to the system service; who signs
first; no server or console change for "busy"; which networks may call, and no list of approved ones; no Wayland as far
computer; what is accepted about floods; what others on a shared computer may read.

## Left to the builder

Module and message names, exact texts, how the pipe to the elevated program is made, how the list of addresses is
found, layout details within the app's present style.
