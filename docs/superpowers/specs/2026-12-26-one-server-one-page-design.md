# One server, one page: Remvanta made simple

Date: 2026-12-26. Status: approved by the owner in the conversation of 2026-12-26 ("approve the plan and start building"). Points marked "Claude's call" were settled while writing this down; he can change any of them.

## What it is for

One person, one server, their own Windows, Mac and Linux computers. Install the app on a computer once and add it to the server. From then
on, open the server's web page in any browser, choose the computer and use it, also after a restart and at the lock screen. Nobody at the
computer is ever needed again.

Today there are too many ways to do the same thing: from the app or the page, through the server or by address, with the app or with RDP and
VNC. This plan keeps one.

## What was decided

| Question | Decision of the owner |
|---|---|
| Where do you control from? | Only from the web page |
| What is the desktop app? | Only the part that connects a computer to the server |
| Adding a computer | The app asks with only the server's address, the owner accepts on the web page. Both show the same code |
| Background service | Yes: sign-in screen after an update, and the lock screen, must work |
| Direct connections, finding computers on the network | Removed completely |
| RDP and VNC | Removed completely |
| The server is down | No computer can be reached until it is back. Accepted |
| Who uses it | Only the owner |
| Ports | Only 443 open, at the owner's own reverse proxy. The server itself speaks plain HTTP on 8080 behind it, and everything goes that way |
| Old releases | Stay. The new idea ships as normal updates |
| Files | The page can reach the whole disk of a computer, not one folder |

## What a person sees

**Adding a computer** (the owner's idea)

1. On the computer: install the app, say yes once to the administrator question, type the server's address (`https://remote.example.com`) and press Connect.
   On a Mac: allow Screen Recording and Accessibility.
2. The app shows "Waiting for you to accept this computer" and a code.
3. The web page, also on a phone, shows the request. Accept, and the computer is online.

```
 New computer wants to join
 Office PC · Windows 11 · app 0.11.0
 From 203.0.113.20 · 1 minute ago
 Code: 4827 - 1935
                              [Reject]  [Accept]
```

This is the only way to add a computer. The line that is pasted today goes (the owner's decision). Setting up by command works the same way: it gets the server's address, prints
the code and waits for Accept.

**The web page**

```
 Remvanta                                        Settings   Account
 ------------------------------------------------------------------
 Office PC       Windows   Online                         [Connect]
 MacBook         Mac       Online                         [Connect]
 Workshop        Linux     Offline, last seen 2 h ago
                                              [+ Add a computer]
```

**The app**

```
 Remvanta
 Office PC is connected to remote.example.com
 Works after a restart and when locked:   Yes
 Allow access to this computer:           [on]
 Settings   About
```

If something is missing, it says what, with one button that repairs it (service not set up, Mac permission missing, Wayland screen).

## Rules

1. The page always asks for a connection with nobody there. If a computer does not allow that, the page says why (its own switch, or the
   server's rule) and how to change it. It never quietly falls back to asking a person who is not there. Today it does.
2. The switch on the computer stays, and the banner with Stop stays. The server cannot turn that switch on by itself (ADR 0013).
3. A second sign-in step stays required. It is the one lock in front of every computer.
4. Nothing on a computer listens for calls from the internet. The app only calls out.
5. The server never sees the screen, on the new 443 path either. The honest limit stays written down: the server also delivers the page, so
   somebody who takes over the server can get around this.

## Old releases: an update, not a fresh start

**Claude's recommendation: keep the repository, the history and the releases, and ship this as normal updates.** The owner agreed
on 2026-12-26.

| Way | For | Against |
|---|---|---|
| **Same project, next versions (recommended)** | Installed computers find the update: services, and apps used with nobody there, install it by themselves, other apps wait for a click. The tested parts stay: capture, input, sign-in, service, updater, signing | The first new version must satisfy the check that old versions make (part 2) |
| Delete old releases and history, start again | A clean page to look at | Rewrites or loses 192 commits that explain why things are as they are. Gains nothing technical: old code is already gone from the current files once it is removed |
| A new repository | A clean start with a new name | Installed apps look for updates here and trust this project's key. So it needs a visit to every computer, or one last bridging release here signed with the same key |

Most of the product stays. What goes is about ways in, not the engine. So:

- The changelog names clearly what was removed and what to do **Before you update**.
- README, website, guides and pictures are rewritten for the new idea in the same release, so a visitor sees only the new Remvanta.
- Old releases stay. Installed apps read only the newest one, so old ones do no harm.
- **Going back** must be written down and tested. App: turn off automatic updates first, else it updates again. Server: it makes a backup before its database
  changes and stops if that fails; going back means the old image and that backup.
- ADR 0011, 0018 and 0020 are marked as replaced, not deleted. A new ADR 0021 records this decision.
- **Option for the server's data:** updating keeps it. An empty new server is possible too, but then every computer has to be added again.
  Claude's call: update.

## The work, in order

Each part is one release and leaves a working product. No version removes something before its replacement works.

### Part 1: prove the base (no release)

The whole idea stands on the service, and its most important use on Windows is not proven. Done in tests so far: on a virtual Linux PC with
LightDM, a restart, the sign-in screen and typing the password from far, with the test agent and not from a browser. On Windows: the Ctrl+Alt+Del screen, but **not** a real sign-in
screen, lock screen, a restart with nobody signed in, or an administrator question answered from far.

The owner tries 0.10.0 on a real Windows PC and a real Linux PC, standing next to it:

- [ ] Restart, do not sign in, connect from the browser, type the password, reach the desktop.
- [ ] Lock, connect, unlock.
- [ ] Windows: answer an administrator question from far, and send Ctrl+Alt+Del.
- [ ] From outside the home (phone network): the page and a session both work.

What fails here is repaired first. The black window once seen on a Windows PC belongs here too: its log file is needed.

### Part 2: the new Remvanta (0.11.0)

**Before anything else: nobody may be locked out by the update.** Apps update by themselves, the server when the owner does it, so for a while old and new meet.

- New apps must work with a 0.10 server, and a new server with apps from 0.7 to 0.10. New things are used only when both sides say they can. Both directions are tested.
  The changelog says: server first.
- **A readiness list on the page** shows, for each computer, what would stop it: the switch is off, no service, an old version. The owner puts this right while still able to go there.
  This list must exist, and be green, before the parts below take anything away. The owner wants one update at the end, so it ships inside 0.11.0. Then it is seen only after
  the server was updated: the changelog must say to update the server first and look at the list before the apps are updated.

**a. The page can do what the app can.** Only files and sound are missing; the host already serves both, and the server keeps them from
browsers on purpose (`browserMay` in `sessions.go`).

- Files to the computer: choose or drop a file on the page.
- Files from the computer: new. Today a file leaves only when a person at that computer picks it. **The page can browse the whole disk** (the owner's decision), fetch files
  and choose where a sent file goes. This needs new messages in `contracts/control.md` and a security review. Whoever gets into the account then gets every file, so (Claude's calls):
  - The computer opens files **with the rights of the person signed in there**, not with those of the service. That is everything this person can open, and nothing a
    link could trick the service into. With nobody signed in, files are off.
  - Opening the files needs a fresh second step. Every file fetched or sent is written to the audit log, by size and computer, not by name: names are never logged today.
  - Each computer has its own switch for files. No deleting or renaming in the first version.
  - A Mac shows some folders only after "Full Disk Access" was allowed there once.
- Sound: a button, off at first. The Linux service has none, and sound from Windows and Mac hosts was never tried; both stay in the list of limits until tested.
- When the server or proxy restarts, the page connects again by itself. Today the session ends at once.
- Full screen keeps a small toolbar, and takes keys such as Alt+Tab where the browser allows it.
- Tested in Chrome or Edge, Safari and Firefox. Only Chromium was tested so far. A phone may watch and click; typing on a phone is a later step.

**b. The app becomes a host only.** The Computers page, the session window and the sign-in of a person go.
The window works with or without the service and reads its state from it.

- The installer sets up the service unless the person says no. It must notice when the administrator question was refused; today it does not. Only an installation by a
  person does this: a silent update never asks, and leaves a working app as it is.
- An app that is already installed offers the service once. That needs one yes at each computer: a program cannot take administrator rights by itself.
- After the service took over, the server keeps a second entry, "(app)", so that the app could control others. It has no use any more, but **it is hidden, not refused**: a
  refused app keeps knocking every 30 seconds, and after 10 refusals the server blocks the address, which all computers at home may share. The updated app removes its own
  entry once the service is proven (next point), and from now on slows down after a refusal.
- **The way back stays.** Today, removing the service gives the computer back to the app. That stays until the service was reached from the page and came back after a restart.
- App and service should update together. Today the app on such a PC waits for a click, unless "Install updates without asking" is on.

**Ask and accept: rules.** This is a new door that is open to the internet, so it gets a security review.

- Before Accept, a waiting computer can do and see nothing but its own request. It gets no device entry and no token.
- The details (name, system, version) are what the computer says about itself and can be made up. The page says so and shows the address the request came from. Behind a proxy
  that address is only right when the proxy is trusted for it.
- **The code** is worked out on both sides from the computer's key, the server's key and a fresh random value of each. It is never chosen by the computer, so a stranger cannot
  copy the code of a real request. The owner compares it; nothing is typed.
- Accept needs a fresh second step, holds for exactly the key that was shown, and works once. Accept, Reject and running out are written to the audit log.
- A request ends after 15 minutes. Limits: a few per address, a small number waiting in all, short cleaned texts. A flood must not push out a request that is already
  waiting.
- Settings has "Allow new computers to ask", on by default. With it off, the server answers the same to everyone and keeps nothing, and a new computer
  can be added only after turning it on again. "Add a computer" on the page says so and has the switch.
- "Connect when nobody is here" is chosen on the computer, ticked from the start. Accept cannot turn it on.
- With the service, the service asks and gets the entry, not the app. Then there is no second "(app)" entry for new computers.
- The app accepts only an `https://` address, or plain `http://` on the own network with a warning, as today's rules for the line are to be checked and kept.
- With an older server that does not know this, the app says that the server has to be updated first.
- **The line goes from the page, the app, the installer and the setup commands, but not yet from inside.** Handing a computer over from the app to the service uses the same
  server code, also in the installed versions. That part stays for as long as those versions may still hand over. Test scripts that add computers by the line move to the new way.

**c. The page for one person.** Groups, Users and Policies are hidden, not removed.

- They are hidden only while there is one user, one group and one rule that allows watching, control, clipboard and unattended use. Otherwise they are shown, because a hidden
  strict rule would make a computer unreachable with no visible reason. A link "Show groups and users" in Settings brings them back.
- **Servers made with the first versions have a strict rule (watch only, always ask), and all others lack files and sound.** The page offers "Allow full control of your computers" as
  one button. It names what it allows, needs a fresh second step, changes only that rule and is written to the audit log. It cannot turn on a computer's own switch, and says so.
  New servers start with files and sound allowed.
- **Confirm with a passkey.** Connecting asks for a fresh proof after 10 minutes, and takes only a code from the authenticator app or a recovery code. A passkey must do as well, so
  that it is one touch: a challenge for this person, this sign-in and this purpose, used once, with the device's own check of the person. The 10 minutes can be changed in Settings
  today. Claude's call: the authenticator app stays required as the second way in.
- **A way back in.** There is no command for an owner who lost the password. Add `remvanta reset-owner`, only from inside the container. It prints a link that works once and for a
  short time, never a password. It ends all sign-ins, removes old passkeys and codes, asks for a new second step, and is written to the audit log.

**d. Remove direct connections and network finding.** The engine's `direct` parts, their commands and events, the app's pages, contract, tests, guide, and the
libraries that nothing else uses. Traps found in the code:

1. **Installed versions 0.8 to 0.10 test a new version before installing it, and they look for signs that come from direct connections.** A version that simply drops
   them fails that test on every computer and is never installed. The new version must set `running` in `works.json` (app) and the version in the status (service) from the
   ordinary state event. It must also say `online: true` when the old one was online, and `listening: true` when the old one had its port open, but only while it is **really connected** to
   the server, not merely added to one. On a PC with the service, the old app is online through its "(app)" entry, so the new app must still connect with it during the test. Keep this as long as 0.8 to 0.10 may still update.
2. A computer that is on **no** server and is only reached directly would lose its only way in. There the new version says `listening: false`, so the old one stays,
   if its port was open at that moment. 0.7.x does not test, and an installation by hand skips the test: both go under "Before you update".
3. The words `trial`, `service-trial`, `service-direct` and `direct-firewall` stay known, since older programs and the uninstaller call them.
4. The talk between app and service for the take-over lives in `service/direct.rs`. Move it out before deleting that file.
5. **The Windows firewall rule is for the whole program.** It probably also lets browser sessions on the home network through. Test before removing it; Claude's call: keep it under a
   new name until part 3 is done.
6. `route: "direct"` in sessions means "without the relay". It stays.
7. Clean up on each computer: the `direct` folders of app and service with the stored password records, and the Windows TPM key **before** its file. Never during a trial.

**e. Remove RDP and VNC.** `guacd`, `internal/guac`, `gateway.go`, `tunnel.go`, the console's gateway pages and `guacamole-common-js`. The image gets smaller.

- A migration retires these computers and erases their stored sign-ins; history stays readable, so the columns and the word `gateway` stay. Open sessions of that kind are ended.
- A backup from 0.10.0 with such computers must still restore. Test it with a real one. Old backup files still contain the stored sign-ins: say so in the changelog.
- `reach.tsx` and `sendtext.tsx` also serve ordinary computers. They are simplified, not deleted.
- The way `tunnel.go` cuts a connection when its session ends is the model for part 3. Lift it out first.

**What this takes away for good:** a Mac at its login window and a Linux PC with Wayland had RDP or VNC as the way around. After this they have none until part 4.

**Tests.** The test agent keeps the engine's controlling side, because eight test suites use it (six once the two for direct connections are gone). Only the app loses it.
The service, lock screen and restart tests get a browser as the controlling side, since that is now the only way.

### Part 3: port 443 only (0.12.0)

Today the page opens the picture with WebRTC, helped by port 3478 and, on some networks, 49160 to 49179. The new second path is a WebSocket through the server.

```
 Browser  --- HTTPS, 443 --->  reverse proxy  --- HTTP, 8080 --->  Remvanta server
 Computer --- HTTPS, 443 --->  reverse proxy  --- HTTP, 8080 --->  Remvanta server
```

The server needs no certificate and no other port. The proxy only has to pass WebSockets on, which it must already do today. Port 8080 is not open to the internet.

**How a session chooses:** it starts on the WebSocket at once, so there is always a picture, and moves to WebRTC when that connects, as on the home network. (The
other order would lose up to 20 seconds.) The page shows which way is used.

**What has to be built**

- **A video encoder of our own.** As far as was found, the WebRTC library gives no encoded pictures out. This is the largest and least certain piece, on three systems. H.264 first, VP8 where a browser lacks it. (VP8 was not built: [ADR 0024](../../adr/0024-sessions-through-the-server.md).)
- Decoding in the page with WebCodecs. Published support: Chrome and Edge, Firefox on desktop, Safari fully from 26. A browser without it needs the WebRTC path.
- A second WebSocket for the session, apart from the signaling one, which is limited to small text messages and drops slow devices.
- When the line is slow, old pictures are dropped before sending, and mouse and keys go first. Sound and files travel on it too.
- **Encryption between browser and computer.** The signed exchange of ADR 0005 is reused, but it is tied to WebRTC's certificate. The new path needs fresh keys for each
  connection, signed under a new label, separate keys for each direction, and new test vectors. A security review before release.

**Measured on 2026-12-26:** on one home network and without port 3478, about 1 of 18 connections found no path, because a browser hides its address there. With 3478 all of 50 did. So 3478
cannot be closed before this path is there, not even for use at home only.

**Spike first (a throwaway, a yes or no):** a Windows, a Mac and a Linux host each send their screen through a WebSocket to a browser, and it feels good at
1920 wide. If one system cannot, port 3478 stays needed for that system. (Putting the existing relay behind 443 is no way out here: an ordinary web proxy cannot carry it.)

**After it:** 443 is the only port to open. The relay (3478) stays in the image, off in the compose example, for whoever wants the smoother path from outside. Without 3478, sessions
from outside normally all go through the server.

### Part 4: the rest (0.13.0 and later)

- **Mac at its login window.** Needs a system part, a second Mac to test, and a security review. A Mac with FileVault that restarted cannot be reached by any app before
  the disk is unlocked.
- **Wake.** A sleeping computer cannot be reached. Another computer that is awake on the same network can wake it. Until then the app offers "Do not sleep while
  plugged in".
- GNOME and KDE sign-in screens, and Wayland.
- Typing on a phone.

## Not part of it

Phone apps, several people sharing a server (it stays possible, but is not worked on), recording, a second server for when the first is down.

## It has failed if

- A computer that worked with 0.10.0 cannot be reached after updating, and somebody has to walk to it.
- A connection fails and the page does not say why.
- The owner has to understand groups, policies, routes or ports to use their own computers.
- Something is removed that the page cannot do yet.

## Other ways considered

1. **Keep everything and only hide it.** Least work, but every hidden way in still has to be tested, updated and kept safe.
2. **An app with no service.** The owner's first idea. Simpler, but a restarted or locked computer is out of reach, so he dropped it.
3. **One way in, through the server (chosen).** The price is that the server must be up. A daily backup and a tested restore matter more than before.

## Answers of the owner (2026-12-26)

- No computer really depends on RDP, VNC or direct connections, so removing them is fine.
- The owner can be at each Windows and Linux PC once, to say yes to the service.
- Adding a computer by asking and accepting, with the visible code and the rules above: agreed.

## Open for the owner

1. Is the "connect when nobody is here" switch off on any computer? The readiness list will show it, so this blocks nothing.
2. Were the lock screen and a restart without signing in seen working on a real PC? Part 1 depends on it.
