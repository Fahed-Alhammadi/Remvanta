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
- Direct connections without a server: getting in without the password or a known key, learning anything about the
  password from either side, getting around the limits on wrong ones, access that goes on after it was taken back, or
  a computer that takes connections from the internet.
- Sign-in, MFA, enrollment, device identity and peer verification.
- Access to devices, sessions or audit data outside a user's role or group.
- The relay being used to reach addresses it should not reach.
- RDP and VNC through the server: reaching a computer without the rights for it, reading a stored sign-in,
  a browser sending guacd something its session does not allow, or making the server connect to itself.
- File transfer writing outside the chosen folder.
- Update and installer signature checks.

Out of scope:

- Attacks that need an already compromised computer or a malicious administrator of the same server, except
  where the design claims to protect against them (see `docs/security/peer-binding.md`).
- Problems in a deployment's own reverse proxy, firewall or operating system.
- The test program in `core/proof`, which has no authentication by design and listens on loopback only.

## Running Remvanta safely

Remvanta is a first preview. No independent security audit has been done.

- Put the server behind a reverse proxy with HTTPS before using it over the internet.
- Keep the server and the apps on the latest release.
- Use a long owner password, and keep the recovery codes somewhere safe.
- Give each person the lowest role that does the job, and two-step sign-in. Since 0.3.0 everyone in a
  computer's group can use it with nobody there, when the group's policy allows unattended access and the
  computer's own switch is on. Put a computer in a group with only the people who should reach it.
- Direct connections are off until you turn them on. Use the password the app suggests, never forward port 47820 from
  the internet, and turn them off on a laptop that you take to other people's networks when you do not need them.
  While they are on, everyone on the same network can see the computer's name and address, unless you turn off **Let others on this network find it**.
- With nobody there, a computer trusts your server about who is asking. Someone who takes over the server
  can use every computer whose switch is on. Protect the server as you would the computers themselves.
- On a computer that other people use, keep its switch off, so that someone there is asked each time.
- Computers reached by RDP or VNC: nobody there is asked, and your server sees those sessions. Put them in a
  group of their own, with only the people who need them. Use "Ask each time" when the sign-in should not be
  stored. Keep RDP and VNC ports closed to the internet; only your server needs to reach them.
- Treat a backup file like a password: it holds the server's keys.
- Use Remvanta only on computers you own or are authorized to manage.
