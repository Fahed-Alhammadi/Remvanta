# Security

Remvanta gives one computer control of another. A flaw in it can expose a screen, a keyboard or files, so
security reports are treated as the most important kind of report.

## Supported versions

| Version | Supported |
|---|---|
| The latest release | Yes |
| Anything older | No |

Only the latest release gets fixes.

## Reporting a vulnerability

Report it privately through GitHub:
[open a private security advisory](https://github.com/Fahed-Alhammadi/Remvanta/security/advisories/new).

Please include:

- What you found and which part it affects (server, desktop app, relay, protocol).
- The version or commit.
- Steps to reproduce it, or a proof of concept.
- What an attacker could gain.

Please do not include real credentials, real session content, or data from computers you do not own. Do not open
a public issue for a vulnerability.

## What happens next

- You get a reply as soon as the report has been read. This is a one-person project, so there is no guaranteed
  response time.
- The problem is confirmed, fixed in a new release, and described in the changelog.
- You are credited in the advisory unless you ask not to be.

## Scope

In scope:

- Bypassing host consent where a person is to be asked, the session indicator, or the local Stop.
- Connecting with nobody there without being in the computer's group, without two-step sign-in, against a
  policy or a computer's switch that is off, or with a forged or replayed statement of who the user is.
- A browser session doing more than its grant: input in a view-only session, the clipboard without the right.
- Asking and accepting: a computer that is added without Accept, a code that is copied from another request, a flood that pushes out a request
  that waits, or a request that learns anything about the server before it is accepted.
- Sign-in, MFA, enrollment, device identity and peer verification.
- Access to devices, sessions or audit data outside a user's role or group.
- The relay being used to reach addresses it should not reach.
- The tunnel, which carries a session through the server when the two ends do not reach each other: the server or anyone else reading or changing what is in it,
  old or repeated frames that count, or a session doing more there than over WebRTC (see `docs/security/peer-binding.md`).
- Files: reaching more than the person signed in at the computer may open, a path or link that leads the service there, files while the
  screen is locked, or a file's name in a log.
- The link of `remvanta reset-owner`: used twice, too late, or guessed.
- Update and installer signature checks.

Out of scope:

- Attacks that need an already compromised computer or a malicious administrator of the same server, except
  where the design claims to protect against them (see `docs/security/peer-binding.md`).
- Problems in a deployment's own reverse proxy, firewall or operating system.
- The test program in `core/proof`, which has no authentication by design and listens on loopback only.

## Running Remvanta safely

Remvanta is a preview. No independent security audit has been done.

- Put the server behind a reverse proxy with HTTPS before using it over the internet.
- Keep the server and the apps on the latest release.
- Use a long owner password, and keep the recovery codes somewhere safe.
- Whoever gets into your account, with the second step, can use every computer whose switch is on, and its files. Use a passkey or the
  authenticator app on a device that you lock.
- Turn off **Allow new computers to ask** in Settings when all your computers are added. Accept a computer only when it shows the same code.
- Turn off "Whoever connects can use my files" on a computer whose files should stay there.
- If several people use the server, give each the lowest role that does the job, and two-step sign-in. Everyone in a computer's group can use it with
  nobody there, when the group's policy allows it and the computer's own switch is on.
- With nobody there, a computer trusts your server about who is asking. Someone who takes over the server
  can use every computer whose switch is on. Protect the server as you would the computers themselves.
- On a computer that other people use, keep its switch off, so that someone there is asked each time.
- Anyone who may run commands in the server's container can make a link that takes over the owner's account. That is meant for a lost password: keep
  the server's machine to yourself.
- Treat a backup file like a password: it holds the server's keys. One made before 0.11.0 can also hold stored RDP and VNC sign-ins.
- Use Remvanta only on computers you own or are authorized to manage.
