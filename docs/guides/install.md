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

Open `http://YOUR_SERVER:8080` and sign in. Use the server's address on your network, not `localhost`: the line
that adds another computer contains the address you opened. The owner must set up two-step sign-in at first sign-in, so have an
authenticator app ready.

The owner's username and password are read once, when the first account is created. Changing them in `.env`
later does nothing.

To connect from a browser to a computer that runs the app, and for any use over the internet, put the server
behind a reverse proxy with HTTPS: see [HTTPS with a reverse proxy](https.md).

**Port 8080** is open on your network from the start, so that you can try Remvanta without a proxy. Plain `http://`
is not encrypted, so do not forward this port from the internet. When HTTPS works and the proxy runs on the same
machine, close the port: in `docker-compose.yaml`, change `"8080:8080"` to `"127.0.0.1:8080:8080"` and run
`docker compose up -d`. Computers you added by the `http://` address must be added again with the https line first,
because they can no longer reach the server after that. This line does not work for a proxy
in its own container or on another machine, because `127.0.0.1` is only the machine Remvanta runs on.

The image is `ghcr.io/fahed-alhammadi/remvanta`, built for x86-64. The API behind the console is described in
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
| `REMVANTA_EXTERNAL_IP` | Optional. The server's public address for the relay, when it is behind NAT. |
| `REMVANTA_RELAY_HOST` | Optional. The name apps use for the relay, when it differs from the server's. Used until a relay address is saved in Settings. |
| `REMVANTA_RELAY_TLS_CERT`, `REMVANTA_RELAY_TLS_KEY` | Optional. Where the relay's certificate and key are, when not at `/certs/fullchain.pem` and `/certs/privkey.pem`. |

The container creates its own keys on first start, in the data volume. You never supply them.

How the server behaves is set in the console, under Settings, and applies without a restart: the organization
name, how long a browser stays signed in, how many wrong sign-in tries are allowed, how soon a risky change asks
for your code again, the relay address, how long the audit log and ended sessions are kept, and backups.

Passkeys need HTTPS. Browsers offer them only on an `https://` address (or on `localhost`), so put Remvanta
behind a reverse proxy with a certificate and set `REMVANTA_PUBLIC_URL`. A passkey is tied to that address:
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

For the single container:

| Port | Protocol | Purpose | Needed |
|---|---|---|---|
| 8080 | TCP | Console, API and signaling. Plain http: put your HTTPS reverse proxy in front | Always |
| 3478 | UDP and TCP | Helps two computers find each other, and relay | Sessions over the internet |
| 5349 | TCP | Relay over TLS, for networks that let nothing out but TLS | Optional |
| 49160 to 49179 | UDP | Relayed sessions | Sessions over the internet |

On a LAN or over a VPN only the first one is needed.

**A server at home, used from outside:** in your router, forward port 3478 (UDP and TCP) to the server. Without it, two computers
that cannot reach each other directly find no way, and the session ends with "Negotiation timeout". The name in
`REMVANTA_PUBLIC_URL` (or the relay address in Settings) must lead to your home itself: a service in front of it that passes on
only web pages, such as a CDN, does not carry the relay. In the one home where this was tried, 3478 alone was enough to reach a computer
in that home. When a session still finds no way, publish and forward 49160 to 49179 (UDP) as well, and set `REMVANTA_EXTERNAL_IP`.

A computer that takes [direct connections](without-a-server.md) listens on port 47820 (TCP) itself. That is on the
computer, not on the server, and it is not to be forwarded from the internet.

### Relay over TLS

Some networks (offices, hotels) block everything except TLS. A session from such a place can only be relayed
over TLS. To turn it on:

1. Get a certificate for the name apps use to reach the relay (the same name as the server, or
   `REMVANTA_RELAY_HOST`). It must be a name, not an address, and a certificate apps trust, such as one from
   Let's Encrypt.
2. In `docker-compose.yaml`, remove the `#` from the two lines for port 5349 and for `/certs`, and point the
   second at the folder with `fullchain.pem` and `privkey.pem`. Both files must be readable by `PUID`.
3. Start the container again. Its log says "the relay also listens with TLS on port 5349".

When the certificate is renewed, the relay reads the new files by itself within a few seconds. Without a
certificate nothing listens on 5349 and everything else works as before.
