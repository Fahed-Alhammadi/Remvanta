# HTTPS with a reverse proxy

A browser keeps its key only on an `https://` page. So the web page must be opened by an https address before
you can connect to a computer. Adding a computer also works over plain `http://` on your own network, but then it keeps that address.
Set up https first, and you add each computer only once.

Remvanta does not make certificates itself. Put a reverse proxy in front of it:

1. In `docker-compose.yaml`, publish the web page to the proxy only, when the proxy runs on the same machine:
   `"127.0.0.1:8080:8080"`. The relay ports stay as they are: the proxy carries the page and the messages that start a session, not the session itself.
   If you already added computers by the `http://` address, keep `"8080:8080"` until you have added them again with
   the https address. With `127.0.0.1` in front they can no longer reach the server.
2. In `.env`, say the address people will use, and where the proxy is:

   ```env
   REMVANTA_PUBLIC_URL=https://remote.example.com
   REMVANTA_TRUSTED_PROXIES=172.16.0.0/12
   ```

   `REMVANTA_TRUSTED_PROXIES` is the address the proxy's requests come from, as the container sees it. For a
   proxy on the same machine that is Docker's own network, as above. For a proxy on another machine it is that
   machine's address, for example `192.168.1.5/32`.
3. Point the proxy at port 8080. With [Caddy](https://caddyserver.com) that is the whole file:

   ```
   remote.example.com {
       reverse_proxy 127.0.0.1:8080
   }
   ```

   With nginx, inside the `server` block that has your certificate:

   ```nginx
   location / {
       proxy_pass http://127.0.0.1:8080;
       proxy_http_version 1.1;
       proxy_set_header Host $host;
       proxy_set_header X-Forwarded-Proto $scheme;
       proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
       proxy_set_header Upgrade $http_upgrade;
       proxy_set_header Connection "upgrade";
       proxy_read_timeout 1h;
   }
   ```

   In Nginx Proxy Manager, turn on "Websockets Support" for the host. The computers and the page's live
   updates need WebSockets, and a connection stays open for as long as a computer is on.
4. Restart Remvanta (`docker compose up -d`) and open the https address.

Things to know:

- **Computers are added with the https address from then on.** The page shows it under **Add device**. Computers
  added before keep the address they were added with. That works only while port 8080 is still reachable for
  them, so not after `127.0.0.1:8080:8080` in step 1. To move one, open Remvanta on it, choose **Remove this computer** in Settings,
  type the https address and accept it once more. Its old entry on the web page can then be removed.
- **The address a request comes from.** The page shows it when a computer asks to be added. Behind a proxy it is only right with
  `REMVANTA_TRUSTED_PROXIES`.
- **A certificate of your own.** At home without a public name, the certificate often comes from an authority
  you made yourself (Caddy's `tls internal`, mkcert, your router). Then every computer that runs the app, and
  every browser, must trust that authority: add it to the system's certificates on each one. The app trusts
  what its system trusts. A certificate from a public authority such as Let's Encrypt needs nothing.
- **The relay.** Every computer is told to find the relay at the name in `REMVANTA_PUBLIC_URL`, also one
  that reaches the server directly. When the proxy runs on another machine than Remvanta, that name leads to
  the proxy, where no relay is: set the relay address in Settings to the machine Remvanta runs on.
- **Passkeys** are tied to the address. See [Configuration](install.md#configuration).
