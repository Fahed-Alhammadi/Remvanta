# Computers without the app (RDP and VNC)

Your server can connect to a computer that already has a remote desktop service, and show it in your browser.
Nothing is installed on that computer.

| The computer | Turn on | Type | Port |
|---|---|---|---|
| Windows (Pro, Enterprise, Server) | Settings, System, Remote Desktop | RDP | 3389 |
| Linux | `xrdp`, or a VNC server | RDP or VNC | 3389 or 5900 |
| Mac | System Settings, General, Sharing, Screen Sharing, with "VNC viewers may control screen with password" | VNC | 5900 |

1. In the console, under Policies, allow **unattended access** in the policy of the computer's group. Nobody
   at that computer is asked before someone connects, so this must be allowed on purpose.
2. Under Devices choose Add device, then **By RDP or VNC**. Give a name, the address as your server reaches
   it, and the sign-in. The sign-in is either stored sealed on your server, or asked at each connection.
3. Open the computer and choose **Connect**.

What to know:

- Your server must reach the computer over the network. Your browser only talks to your server.
- Each person needs two-step sign-in, and a fresh check that it is them. One person at a time per computer.
- Click the picture to type on that computer. Ctrl+Alt+Shift gives the keyboard back to the page.
- Clipboard text goes through "Send text" and a Copy button, when the policy allows clipboard.
- Every connection is a session: it is in the session list and the audit log, and an owner or admin can end it.
- Your server sees the screen and the keys of these sessions. Sessions between two Remvanta apps stay
  encrypted between the two computers.
- The RDP certificate is not checked unless you switch that on under "More options". VNC is often not
  encrypted. Use both on a network you trust.
- No files, sound or printing over RDP.
