# HTTPS with a reverse proxy

A browser keeps its key only on an `https://` page. So the web page must be opened by an https address before
you can connect to a computer. Adding a computer also works over plain `http://` on your own network, but then it keeps that address.
Set up https first, and you add each computer only once.

Remvanta does not make certificates itself. Put a reverse proxy in front of it:

1. In `docker-compose.yaml`, publish the web page to the proxy only, when the proxy runs on the same machine:
   `"127.0.0.1:8080:8080"`. The proxy carries the page and the start of every session. When the browser and the computer can reach each other, the session goes
   on without it. Else all of it stays with the proxy: picture, sound, keys, clipboard and files, in a form that only the browser and the computer can read. So port 443 of the proxy is the
   only one that must be reachable from outside. [Ports](install.md#ports) says when others help.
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

What the proxy must do, when yours is another one or has settings of its own:

- **Pass WebSockets on** for the whole address. There are two paths: `/ws/v1` for messages, and `/ws/v1/tunnel` for a session
  that goes through the server. The second one carries the picture, so it can move a lot of data for hours.
- **Not close a connection that is quiet for 15 seconds.** Remvanta sends something on both at least every 15 seconds, so
  any clearly longer timeout will do. nginx closes after 60 seconds without data unless `proxy_read_timeout` says otherwise. Caddy has no limit
  unless you set `stream_timeout`, which ends a session's connection also while it is in use.
- **Pass each message on at once.** A proxy that collects data first makes the picture late.
- **Not limit the size or the speed** of what goes through a WebSocket. One message is at most 40 KB. Limits for uploads, such as
  nginx's `client_max_body_size`, are about the body of a request and not about WebSockets.

When Caddy loads a changed configuration, it closes all WebSockets, which
interrupts sessions that go through the server. Its option `stream_close_delay` puts that off.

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
- **The relay,** if you opened port 3478. Every computer is told to find the relay at the name in `REMVANTA_PUBLIC_URL`, also one
  that reaches the server directly. When the proxy runs on another machine than Remvanta, that name leads to
  the proxy, where no relay is: set the relay address in Settings to the machine Remvanta runs on.
- **Passkeys** are tied to the address. See [Configuration](install.md#configuration).

## Keep the browser's token out of the proxy's log

A web page cannot set headers for a WebSocket. So the browser puts its short-lived token into the header `Sec-WebSocket-Protocol`, for `/ws/v1` and for `/ws/v1/tunnel`. Whoever
reads it there can act as that browser towards your server for up to ten minutes, until the token runs out. It opens no session's content: that needs the browser's own key. An old log is harmless, but a proxy should not write the token down. The apps
send theirs in `Authorization`.

**nginx** does not write this header with its usual log. It does so only when a `log_format` of your own names `$http_sec_websocket_protocol`. Take that out.

**Caddy** writes all headers of a request into its access log, and leaves out only a few that it knows, such as `Authorization`. The access log is off unless you turned it on with `log`. But when Remvanta
does not answer, for example while it restarts, Caddy writes the request into its error log, also without an access log. So put this at the top of the Caddyfile, before your site:

```
{
    log {
        format filter {
            wrap json
            fields {
                request>headers>Sec-Websocket-Protocol delete
            }
        }
    }
}
```

If the file already begins with such a block, put only the `log` part into it. It counts for the error log, and for your site's access log when that is the single word `log`.

**A `log` of your site with settings of its own, such as `output`, `format` or `level`, does not use the filter above.** Put the filter there too:

```
remote.example.com {
    log {
        output file /var/log/caddy/remvanta.log
        format filter {
            wrap json
            fields {
                request>headers>Sec-Websocket-Protocol delete
            }
        }
    }
    reverse_proxy 127.0.0.1:8080
}
```

Check the file before you load it: `caddy validate --config /etc/caddy/Caddyfile`, with the path of yours. With a mistake in it Caddy does not start again, and then no computer can be reached.

This was tried with Caddy 2.6.2 and 2.11.9, and with nginx 1.30.9. For another proxy, look at what it logs: the header should not be there.
