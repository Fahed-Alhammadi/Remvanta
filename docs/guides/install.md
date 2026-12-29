# Installing the server

The server is one Docker container. This guide covers the two files, every setting, Docker secrets, and the ports.

## Install

You need a server with Docker. Make a folder with two files in it.

`docker-compose.yaml`: copy [this file](../../docker-compose.yaml).

`.env`: copy [`.env.example`](../../.env.example) to `.env` and edit it. Set `PUID` and `PGID` to the user that
should own the data, and choose the owner's username and a password of at least 12
characters. The server does not start with the example password.

```bash
docker compose up -d
```

Open `http://YOUR_SERVER:8080` and sign in. Use the server's address on your network, not `localhost`: the page
shows the address you opened as the one to type on another computer. The owner must set up two-step sign-in at first sign-in, so have an
authenticator app ready.

The owner's username and password are read once, when the first account is created. Changing them in `.env`
later does nothing. If you lost the password, see [If you lost the password](updating-and-backup.md#if-you-lost-the-password).

To connect to a computer from a browser, and for any use over the internet, put the server
behind a reverse proxy with HTTPS: see [HTTPS with a reverse proxy](https.md).

**Port 8080** is open on your network from the start, so that you can try Remvanta without a proxy. Plain `http://`
is not encrypted, so do not forward this port from the internet. When HTTPS works and the proxy runs on the same
machine, close the port: in `docker-compose.yaml`, change `"8080:8080"` to `"127.0.0.1:8080:8080"` and run
`docker compose up -d`. Computers you added by the `http://` address can no longer reach the server after that. So first add
them again with the https address: in the app's Settings choose **Remove this computer**, then type the new address and accept the computer once more.
The setting `"127.0.0.1:8080:8080"` does not work for a proxy
in its own container or on another machine, because `127.0.0.1` is only the machine Remvanta runs on.

The image is `ghcr.io/fahed-alhammadi/remvanta`, built for x86-64. The API behind the web page is described in
[`contracts/openapi.yaml`](../../contracts/openapi.yaml).

## Configuration

Two files: [`docker-compose.yaml`](../../docker-compose.yaml) for ports and the data volume, and `.env` for the
rest. Everything else has a default.

| Variable | Meaning |
|---|---|
| `PUID`, `PGID` | The user and group the server runs as and that own its data. Not 0. |
| `REMVANTA_ADMIN_USERNAME`, `REMVANTA_ADMIN_PASSWORD` | The first owner account. The password needs at least 12 characters. |
| `REMVANTA_ORGANIZATION` | Optional. The name people see. Read on first start only; change it later in Settings. |
| `REMVANTA_PUBLIC_URL` | Optional. The https address people use, when behind a reverse proxy. |
| `REMVANTA_TRUSTED_PROXIES` | Optional. Your proxy's address ranges, so the real client address is used. |
| `REMVANTA_EXTERNAL_IP` | Optional, only with port 3478 open. The server's public address for the relay, when it is behind NAT. |
| `REMVANTA_RELAY_HOST` | Optional, only with port 3478 open. The name computers and browsers use for the relay, when it differs from the server's. Used until a relay address is saved in Settings. |
| `REMVANTA_RELAY_TLS_CERT`, `REMVANTA_RELAY_TLS_KEY` | Optional, only for the relay over TLS. Where the relay's certificate and key are, when not at `/certs/fullchain.pem` and `/certs/privkey.pem`. |

The container creates its own keys on first start, in the data volume. You never supply them.

How the server behaves is set on the web page, under Settings, and applies without a restart: the organization
name, how long a browser stays signed in, how many wrong sign-in tries are allowed, how soon a risky change asks
for your code or passkey again, whether new computers may ask to be added, the relay address, how long the audit log and ended sessions are kept, and backups.

Passkeys need HTTPS. Browsers offer them only on an `https://` address (or on `localhost`), so put Remvanta
behind a reverse proxy with a certificate and set `REMVANTA_PUBLIC_URL`. A passkey signs you in, and it also confirms that it is you
before a connection or a risky change. The authenticator app stays as the second way. A passkey is tied to that address:
if the address changes, passkeys made for the old one stop working and people sign in with their password and
code instead.

## Docker secrets

Each credential can come from a file instead: `REMVANTA_ADMIN_USERNAME_FILE` and
`REMVANTA_ADMIN_PASSWORD_FILE`. Set a variable or its `_FILE` form, never both: with both, the container stops
with an error.

To keep the password in a file, delete the line `REMVANTA_ADMIN_PASSWORD` from `.env` and write the password in
`admin-password.txt`. Then add these parts to your `docker-compose.yaml`, and keep everything else that is in it:

```yaml
services:
  remvanta:
    environment:
      REMVANTA_ADMIN_USERNAME: admin
      REMVANTA_ADMIN_PASSWORD_FILE: /run/secrets/remvanta_admin_password
    secrets: [remvanta_admin_password]

secrets:
  remvanta_admin_password:
    file: ./admin-password.txt
```

## Ports

**From outside you need one port: 443, at your [reverse proxy](https.md).** It passes everything on to port 8080 of the container. A server at home, used from outside, needs only port 443
forwarded in the router. Your computers need no open port. They only call out to the server.

| Port | Protocol | Purpose | Needed |
|---|---|---|---|
| 8080 | TCP | Web page, API, and sessions that go through the server. Plain http: put your HTTPS reverse proxy in front | Always |
| 3478 | UDP and TCP | Helps the browser and the computer to find each other, and is the relay | Only for the cases below |
| 49160 to 49179 | UDP | Traffic of the relay | Only when some sessions still find no way with 3478 |
| 5349 | TCP | Relay over TLS | Rarely, see [below](#relay-over-tls) |

Every session begins through the server. When the browser and the computer can reach each other, it moves to a direct connection by itself. When they cannot, it stays with
the server, which passes on what it cannot read. The bar above the screen says which way is used: **Direct**, **Through the relay** or **Through the server (443)**.

### When port 3478 helps

- **A computer whose app is older than 0.14.0.** It cannot go through the server, so it needs 3478, at home too. On one home network about 1 of 18 connections found no way without it. With
  it all of 50 did.
- **A browser that cannot show a picture that comes through the server.** See [the limits](../features.md#when-a-session-goes-through-the-server).
- **A slow line, or much movement on the screen.** More sessions connect directly with it. That is faster, and the picture does not use your server's line.

To open it, the two lines for 3478 in `docker-compose.yaml` must have no `#` in front. Then run `docker compose up -d`. To use it from outside, forward 3478 (UDP and TCP) in your router too. The name in
`REMVANTA_PUBLIC_URL` (or the relay address in Settings) must then lead to your home itself: a service in front of it that passes on only web pages, such as a CDN, does not carry the
relay. In the one home where this was tried, 3478 alone was enough to reach a computer in that home. When a session still finds no way, open and forward 49160 to 49179 (UDP) as well, and set
`REMVANTA_EXTERNAL_IP`.

### Closing port 3478

Your `docker-compose.yaml` from an earlier version goes on working as it is, with these ports open. You do not have to change it. If you want to close them, do it only when both of these are true:

1. **Every computer has 0.14.0 or newer.** **Details** shows the app version of each one. An older one may not be reached any more.
2. **In every browser you use, you saw a session go through the server,** also on the tablet or phone you take with you. On the web page open **Details** of a computer and turn on **Always through the server**
   under Connection. The switch counts only in the browser you set it in, so turn it on in each one. Then connect. The bar must say **Through the server (443)**, and picture, mouse, keys and sound must work.
   If it says something else, read the line below the bar, and look at [what the proxy must do](https.md). A browser that cannot do it
   [still needs port 3478](../features.md#when-a-session-goes-through-the-server) when it finds no direct way.

Then put a `#` in front of the lines for 3478 and for 49160 to 49179, run `docker compose up -d`, and take the forwarding out of your router. Turn the switch off again if you want: then the
browser and the computer connect directly where they can.

If you ever go back to a version before 0.14.0, [open the port again first](updating-and-backup.md#going-back).

### Relay over TLS

Some networks (offices, hotels) block everything except TLS. Since 0.14.0 a session from there goes through the server on port 443, so you do not need this. It is only for computers and browsers
that cannot do that. The relay also needs port 3478 open. To turn it on:

1. Get a certificate for the name computers and browsers use to reach the relay (the same name as the server, or
   `REMVANTA_RELAY_HOST`). It must be a name, not an address, and a certificate they trust, such as one from
   Let's Encrypt.
2. In `docker-compose.yaml`, remove the `#` from the two lines for port 5349 and for `/certs`, and point the
   second at the folder with `fullchain.pem` and `privkey.pem`. Both files must be readable by `PUID`.
3. Start the container again. Its log says "the relay also listens with TLS on port 5349".

When the certificate is renewed, the relay reads the new files by itself within a few seconds. Without a
certificate nothing listens on 5349 and everything else works as before.
