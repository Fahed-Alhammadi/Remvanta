# 0022: Email through the owner's mail server, and a browser that controls several computers

Date: 2026-12-27. Status: accepted by the owner on 2026-12-27.

## Email

The server can send invitations and links for a new password, through a mail server (SMTP) the owner sets in Settings. It is off until then.

- **Only an owner sets it.** Links that make somebody an owner go through that mail server. An admin who could choose it could read them.
- **The second step stays.** A link in an email replaces the password and ends every sign-in. It never removes an authenticator or passkey, so an email account
  alone does not open an account that has a second step. An owner who lost both still needs the command on the server.
- **Links begin with an address the owner typed**, never with what a request says about itself.
- **The answer is the same for everybody**, and is given before anything is looked up. Three links can be open for one person; another request ends none of them.
- **The password of the mail server** is sealed with the server's key, never given back, and typed again when the server, port, encryption or username changes. It is sent
  only over TLS with a valid certificate.
- Emails say nothing about computers or sessions.

People choose their own name now, so the question at a computer shows the username beside it.

## Several computers at once

Each computer opens in a window of its own. The server knew a browser once, so a second window took the connection from the first. Now a browser has one connection to
the server for each computer it controls (`/ws/v1?window=<the computer>`), at most 16. What the server says about a session goes to the window of that computer, and
waits only for it. A computer still has one session at a time: opening it in a second window ends the first.

## A computer that leaves

A computer that is removed on itself tells the server (`POST /agent/leave`), with a sign-in of its own, so its entry goes there as well. Uninstalling does not: the identity
stays on purpose, so that a new installation is the same computer.
