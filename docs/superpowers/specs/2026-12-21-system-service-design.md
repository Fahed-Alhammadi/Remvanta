# The system service: reaching a computer at its sign-in screen

Date: 2026-12-21. Status: DRAFT, written by Claude for the owner to read. Building started the same day with the suggested answers; what is built and tested is in `docs/adr/0016-system-service-on-windows.md`.

## What it is for

Today the app runs inside a signed-in desktop. Three things follow, and they all need a person at the
computer, which is what this project wants to avoid:

1. After a restart the computer waits at its sign-in screen and cannot be reached.
2. A locked computer shows a black or frozen picture, and its password cannot be typed from far away.
3. On Windows, questions from the system ("Do you want to allow this app to make changes?") and
   Ctrl+Alt+Del cannot be seen or sent.

The way around it today is automatic sign-in in the system's settings, with the app starting at sign-in.
That works for a computer in a safe room. The service is the proper answer.

## Why this was not built in one night

- It runs as the system itself, the highest rights a program can have, and lets someone far away type at
  the sign-in screen. A mistake here is a way into the whole computer. It must not ship untested.
- It can only be tested by putting a real Windows computer at its sign-in screen and connecting to it. The
  test machine signs in by itself, and locking it would shut every other project's tests out until someone
  types its password. Restarting or signing it out needs the owner.
- It changes how the app is installed, and that needs decisions only the owner can make (below).

## How it would work on Windows

1. **A Windows service, "Remvanta Service", running as the system.** It starts with Windows, before anyone
   signs in. It is the same program as the app, started with another word, so there is one thing to build,
   sign and update.
2. **The service does not touch the screen itself.** Windows keeps services away from every desktop. The
   service starts a helper, as the system, inside the session that owns the screen and keyboard. It starts
   a new one when that session changes (sign-in, sign-out, switching user).
3. **The helper is the host.** It runs the core, follows the desktop that is on screen (the normal one, the
   sign-in screen, the lock screen, the system's question), captures it and types into it. Ctrl+Alt+Del is
   sent the way Windows allows a service to send it.
4. **The computer has one identity, kept by the service.** Its device key is a machine key in the TPM and
   its state is in `C:\ProgramData\Remvanta`, not in one person's folder. So the computer is the same
   computer whoever is signed in, or nobody.
5. **The app in a person's session becomes the face of the service.** It shows the question, the banner
   with Stop, This computer and Settings, and it is still the controller for other computers. It talks to
   the service through a local pipe that only that computer's users can open.
6. **The banner at the sign-in screen.** Nobody is signed in to see it, but it is still drawn, by the
   helper, so a person who walks up sees that someone is connected.

## Decisions the owner has to make

1. **Installing needs an administrator, once.** A service cannot be installed without one. Suggested: the
   installer asks "Also reach this PC when nobody is signed in?" and only then asks for the administrator.
   Without it the app works as today.
2. **Who may connect at the sign-in screen.** Suggested: exactly the rule of today (the group, the policy's
   unattended switch, the computer's own switch, two-step sign-in), and nothing more. The person still has
   to type the Windows password of an account there; Remvanta never stores it.
3. **A PC that was added by the app before.** Its identity belongs to one Windows user. Suggested: when the
   service is installed, that identity is moved to the machine once, so the PC stays the same computer on
   the server. If the user's TPM key cannot be moved (it cannot leave the TPM), the PC is added again
   by itself with a new key, using the signed-in person's rights. The owner should say whether that is
   acceptable.
4. **Updates.** The service must be updated with the app. Suggested: the service itself installs the
   update, so no administrator question appears.
5. **Mac and Linux.** A Mac at its login window can be captured only by a program Apple lets do that, with
   its own permissions; FileVault stops everything before the disk is unlocked. Linux differs by display
   manager. Suggested: Windows first, since Windows Home has no Remote Desktop to fall back on; a Mac or
   Linux computer that must be reached at sign-in uses RDP or VNC through the server, which already works.
6. **Release.** Suggested: release 0.4.0 with the one app now, and the service as 0.5.0 after it was tested
   at a real sign-in screen. The owner earlier chose one release for both; this is a change for him to
   accept or refuse.

## What to test before it ships

- A restart, nobody signs in, connect, type the password, land on the desktop, the session stays up.
- A locked PC. Switching users. Signing out while connected.
- The system's question (UAC) seen and answered, with the policy deciding whether that is allowed.
- Ctrl+Alt+Del.
- A person without rights for the PC is refused at the sign-in screen exactly as on the desktop.
- Stopping and removing the service leaves no way in.
- The helper cannot be made to run something else by a normal user of that PC (the pipe, the folders and
  the program file are writable only by administrators).
- An outside security review of this part before 1.0.
