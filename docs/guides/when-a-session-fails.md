# When a session fails

The web page says why a session ended, for example "That computer could not capture its screen." Later you find it under Sessions, in the
session's details.

**The connection breaks and comes back:** when the server restarts or the network is away for a moment, the page connects again by itself, for about two
minutes. The picture may stop meanwhile. A session that a person at the computer allowed goes on only when the server is back within about 30 seconds: after
that, connect again. A session that somebody ended is not started again.

**No computer can be reached:** look at the server first. While it is down there is no other way in.

**"The connection could not be made", "Negotiation timeout" under Sessions, or "route none" in the log:** the browser and the computer found no way to each other, not through the server either. Look at these, in this order:

1. **Is the app on that computer 0.14.0 or newer?** An older one cannot go through the server. Update it, or open [port 3478](install.md#ports) (UDP and TCP) on your server and, for use from outside, in your router.
2. **Does your reverse proxy pass WebSockets on,** also for `/ws/v1/tunnel`? [What the proxy must do](https.md) has the list.
3. **Try another browser,** such as a current Chrome, Edge or Firefox on a computer. One that cannot decode the picture (H.264 with WebCodecs) needs port 3478 too.

**The page says that the session goes the usual way although you chose "Always through the server":** the line says whether the computer or the browser is the reason. The session works all the same.

**The picture is slow, or the sound is late, and the bar says "Through the server (443)":** that is what a slow line does there. [The limits](../features.md#when-a-session-goes-through-the-server) say what to expect. Opening
[port 3478](install.md#when-port-3478-helps) can give you a direct connection.

Each computer also keeps a log. Open Remvanta on it, then Settings, and choose "Show log file".

| System | Log file |
|---|---|
| macOS | `~/Library/Application Support/Remvanta/logs/remvanta.log` |
| Windows | `%LOCALAPPDATA%\Remvanta\logs\remvanta.log` |
| Linux | `~/.local/share/Remvanta/Remvanta/logs/remvanta.log` |
| Windows PC with the service | `C:\ProgramData\Remvanta\logs\remvanta.log` |
| Linux PC with the service | `/var/lib/remvanta/logs/remvanta.log` |

On a PC with [the service](sign-in-screen.md), the service shares the screen, not the app. Its log is the one that
helps there, and only an administrator can open it. "Show log file" in the app opens the app's own log.

The log says what happened and why. It holds no password, key, token, clipboard text, file name or typed
key, and it is never sent anywhere. Look through it for names you do not want to show, then attach it when you
[report a problem](https://github.com/Fahed-Alhammadi/Remvanta/issues).
