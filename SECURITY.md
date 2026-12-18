# Security

Remvanta gives one computer control of another. A flaw in it can expose a screen, a keyboard or files, so
security reports are treated as the most important kind of report.

## Supported versions

| Version | Supported |
|---|---|
| None released yet | Not applicable |

Once releases exist, only the latest one is supported.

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

- Bypassing host consent, the session indicator, or the local Stop.
- Sign-in, MFA, enrollment, device identity and peer verification.
- Access to devices, sessions or audit data outside a user's role or group.
- The relay being used to reach addresses it should not reach.
- File transfer writing outside the chosen folder.
- Update and installer signature checks.

Out of scope:

- Attacks that need an already compromised computer or a malicious administrator of the same server, except
  where the design claims to protect against them (see `docs/security/peer-binding.md`).
- Problems in a deployment's own reverse proxy, firewall or operating system.
- The test program in `core/proof`, which has no authentication by design and listens on loopback only.

## Running Remvanta safely

Remvanta is not released. No independent security audit has been done. Do not expose a development build to the
internet.
