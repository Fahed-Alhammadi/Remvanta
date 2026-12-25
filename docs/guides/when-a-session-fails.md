# When a session fails

The session window and the console (Sessions, then the session's details) say why a session ended, for
example "The other computer could not capture its screen." A [direct connection](without-a-server.md) does not go through
a server, so the console does not show it. Look at the session window and at the logs.

**"Negotiation timeout", or "route none" in the log:** the two computers found no way to each other. At home or over a VPN they
connect directly. From outside they need the relay, so check that [port 3478](install.md#ports) reaches your server from the
internet.

Each app also keeps a log. Open Settings and choose "Show log file".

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
key, and it is never sent anywhere. Attach it when you
[report a problem](https://github.com/Fahed-Alhammadi/Remvanta/issues). The log of the computer that was
being controlled is usually the useful one.
