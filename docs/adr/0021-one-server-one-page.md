# 0021: One server, one web page, and an app that only shares its computer

Date: 2026-12-26. Status: accepted by the owner on 2026-12-26. The design is in
[`docs/superpowers/specs/2026-12-26-one-server-one-page-design.md`](../superpowers/specs/2026-12-26-one-server-one-page-design.md).
It replaces [0011](0011-rdp-vnc-through-the-server.md), [0018](0018-direct-connection.md) and [0020](0020-found-on-the-network.md).
It changes [0012](0012-browser-controls.md) (files and sound), [0013](0013-unattended-trusts-the-server.md) (how a computer is
added) and [0014](0014-one-desktop-app.md) (the app shares, and controls nothing).

## Why

There were too many ways to do the same thing: from the app or the page, through the server or by address, with the app or with RDP
and VNC. Each had to be explained, tested and kept safe. The product is for one person with one server and their own computers. One
way in, that always works the same, serves that person better than four.

## Decision

1. **Computers are controlled only from the server's web page.** The page got what only the app had: files and sound.
2. **The app only shares the computer it runs on.** It is one small window. Where the system allows it, the system service shares the
   computer, also after a restart and while it is locked, and the app is the service's window.
3. **A computer asks, and the owner accepts.** The app needs only the server's address. Both sides show a code that is worked out from
   both keys and a fresh random value of each, so a stranger cannot copy the code of a real request. Accept needs a fresh second
   step, holds for exactly the key that was shown, and works once. A request ends after 15 minutes. There are limits for each address
   and in all, and a flood does not push out a request that waits. Settings can turn asking off. Without https the person at the
   computer confirms the code too.
4. **Direct connections, finding computers on the network, RDP and VNC are removed.**
5. **The page reaches the whole disk,** with the rights of the person signed in at the computer and never with those of the service. While
   nobody is signed in or the screen is locked there are no files. Each computer has its own switch. The audit log
   notes size and computer, never a name. Nothing is deleted or renamed there.
6. **The page is made for one person.** Groups, users and policies are hidden while there is one of each that lacks nothing. They are
   hidden, not removed, and shown whenever one of them could be the reason for a refusal. One button allows full control; it changes
   the policy and cannot turn on a computer's own switch.
7. **Every change of a policy, a group or its members needs a fresh proof of who it is.** Else a stolen sign-in could give itself
   more. A passkey is enough for the proof. The authenticator app stays required as the second way in.
8. **An owner who lost the password gets a link from inside the container** (`remvanta reset-owner`). The command changes nothing. What
   it ends, it ends when the link is used, so that running it by mistake locks nobody out.
9. **It ships as an ordinary update,** with the same project, key and feed. Old releases stay.
10. **The server makes a backup before it changes its database,** and does not start when that fails.
11. **Port 3478 stays.** On one home network without it about 1 of 18 connections found no path, because a browser hides its address there.
    With it all of 50 did. It can go only when sessions have a path over 443.

## What the new version still says to old ones

Versions 0.8 to 0.10 try a new version before they install it ([0019](0019-try-before-install.md)), and they look for signs that come from direct
connections. So `works.json` goes on holding `running`, `online` and `listening`, and `listening` is now the same as `online`: true only
while the computer is really connected to its server. A computer that is on no server, and was reached only by its address,
therefore keeps its old version instead of losing its only way in. The words that older programs and the uninstaller call
(`trial`, `service-trial`, `service-direct`, `direct-firewall`) stay known. All this is kept for as long as 0.8 to 0.10 may still update.

## Ways turned down

- **Keep everything and only hide it.** Least work, but each hidden way in still has to be tested, updated and kept safe.
- **An app without a service.** Simpler, but a computer that restarted or is locked would be out of reach.
- **A new repository.** Installed apps look for updates here and trust this project's key. It would need a visit to every computer.
- **The installer asks for the server's address.** It cannot show the code, see a setup that failed, or hand over a computer the app
  has already added. The window does all three with the same one question for an administrator.

## What is given up

- **While the server is down, no computer can be reached.** The daily backup and a tested restore matter more than before.
- **A Mac at its login window and a Linux PC with Wayland have no way around any more.** RDP or VNC was one.
- A computer cannot be used from the app, only from a browser, and that needs https.
- Whoever takes over the owner's account, with the second step, gets the files of every computer whose switch is on.

## Open

- `/agent/handover`, with which the app gives its computer to the service, needs only the device's token and not a proof with its key. Apps 0.8 to
  0.10 cannot give one. It is to be required when they are no longer supported.
- The app's window no longer shows the computer's verification code, so a person at the page has nothing at the computer to compare it with.
- No outside security review has been done. Fresh reviewers read asking and accepting, files, and the service, and what they
  found was fixed.

What was tried and what was not is in [What has been tested](../tested.md).
