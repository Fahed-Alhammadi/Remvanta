# 0018: Two apps reach each other by address and password, with no server

Date: 2026-12-22. Status: accepted. The owner asked for what Remmina does, chose the Remvanta app at both ends
and a password for each computer, and approved the design
([`docs/superpowers/specs/2026-12-22-direct-connection-design.md`](../superpowers/specs/2026-12-22-direct-connection-design.md)).
The messages are in [`contracts/direct.md`](../../contracts/direct.md).

## Decision

1. **A computer can take connections by its address.** Off until a person turns it on and sets a password of ten
   characters or more. It then listens on TCP port 47820. Nobody there is asked; the banner shows.
2. **The password is for the first time only.** After it, both computers know each other by keys that never leave
   them, and one click is enough. The password is proved with OPAQUE and never sent, and neither side stores it.
3. **Own network only.** Both ends refuse addresses that are not private, link-local or unique local.
   100.64.0.0/10 counts over a VPN interface only.
4. **The session is the one there was.** Same picture, input, clipboard, files, sound and signed peer binding. Only
   the way the two sides find and trust each other is new. `judge()` still wants the server's signature for
   every session of a server.
5. **An identity of its own.** The id and key for direct connections are not the ones a server knows, so joining or leaving a
   server changes nothing about them. Since 2026-12-25 a computer that is also on a server proves to a caller it lets in which one
   it is there, so that the app lists it once ([design](../superpowers/specs/2026-12-25-one-entry-per-computer-design.md)).
   The server is still told nothing. When the service took over from the app, the entry stays one on the server's word alone
   (`handover_from`) until the service is reached directly. The key a computer proved to have
   on the server is kept like that of any computer met through it, so a server cannot name another one later.
6. **Where the system service shares the PC, it keeps them.** It takes them over from the app: the app's key signs that
   the service's key takes its place, and other computers notice nothing. Each change needs an administrator.

## Ways turned down

- **Trust handed out by the server.** Safer to manage, but it needs a server first, which is what this is to work without. It
  can be added later: it would fill the same list of known computers.
- **Sending the password through an encrypted connection.** The first time nothing proves who is at the other end, so a
  false computer would be handed it.
- **RDP or VNC from the app.** Windows Home has no RDP service, and VNC is often not encrypted.

## What is given up

- Who knows the password controls the computer. There is no second step.
- Each computer is looked after by itself: no groups, no policy, no central log. A server the computer is also on
  does not see these connections and cannot stop them.
- A laptop with the switch on also listens on a hotel's or cafe's network. The password, the limits on wrong ones and
  the own-network rule are what protects it there.
- Someone on the same network can keep the door busy, so that a new computer has to wait. Computers that connected before have places kept for them.

## Reviewed and tested

A fresh reviewer read the core before the pages were built and found two important faults, both fixed with tests: a login begun with the old
password still counted after a change, and another computer could take a saved one's place by claiming its id.
A second fresh reviewer read the whole and found that setting up the service on a PC without a server could leave it
unreachable; that and four other faults are fixed. No outside security review has been done.

- `core/crates/engine/src/direct/`: a lying host, a lying caller, someone in the middle, replays, limits with a
  clock of their own. The signed messages have vectors that a second implementation in Go checks.
- `scripts/e2e-direct.sh`: computers in containers with no server at all.
- `scripts/e2e-direct-app.sh`: the app, used with the mouse and keyboard, as both ends.
- By hand on 2026-12-22, with development builds: the app on one Windows 11 test PC as both ends, driven through its window, and on one Mac as
  the near end with its key in the Secure Enclave, each with a Linux test program at the other end. A firewall rule that blocks, as Windows'
  own question leaves one, was found and removed.
- `scripts/e2e-linux-service.sh` and `scripts/e2e-windows-service.sh`: the service on both systems, on Windows through its real firewall.

## Two known advisories in a library

`opaque-ke` 4.0.1, the newest stable release, is built on older versions of `curve25519-dalek` and `crypto-bigint` that have
advisories (RUSTSEC-2026-0620, RUSTSEC-2026-0387). The first needs a nightly compiler, the second concerns curves that are
not used here, so neither touches this code. The audit ignores exactly these two, with the reasons, in
[`.cargo/audit.toml`](../../.cargo/audit.toml). They go when `opaque-ke` 5 is released.

## Not tested

- Two real computers of a person, Windows Home, a VPN, Mac to Mac.
- The administrator's question on Windows (UAC) and on Linux (`pkexec`), answered by a person, and with it the move from the app to
  the service in one go. Its two halves are tested apart.
- A Linux firewall that is on, IPv6 between two computers, a network where computers cannot see each other.
