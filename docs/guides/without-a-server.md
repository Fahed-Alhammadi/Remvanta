# Without a server

Two computers that have the Remvanta app can reach each other with no server, no account and no internet, on
your own network or over a VPN such as WireGuard or Tailscale.

1. Install the app on both. On the first page choose **Use without a server**.
2. On the computer you want to reach, open **This computer** and turn on **Direct connections**. Set its password:
   the app suggests one. It is shown only now, so write it down. On Windows an administrator is asked
   once, to let other computers through the firewall.
3. On the other computer, open **Computers**, type the address that the first one shows (for example
   `192.168.1.20`), and then its password.

From then on the two know each other and **Connect** is enough. The session is the same as with a server: view and
control, clipboard text, files, sound, choosing a screen.

<p align="center">
  <img src="../../screenshots/desktop/linux/09-direct-this-computer.png" width="430" alt="The page This computer with direct connections on: the address, the password that is set, and the port">
  <img src="../../screenshots/desktop/linux/10-direct-computers.png" width="430" alt="The page Computers with a field for an address and one saved computer with its Connect button">
</p>

What to know:

- **Nobody is asked** at the computer you reach. The banner with Stop shows while you are connected. Who has the
  password controls the computer, so use a strong one. There is no second sign-in step.
- **It listens on every network the computer joins**, also a hotel's or a cafe's. Addresses on the internet are refused.
  After 5 wrong passwords an address waits 15 minutes. Turn the switch off on a laptop you travel with, if you do not
  need it. Never forward the port (47820, TCP) from your router; use a VPN.
- **Take access back** on the computer itself: remove one computer from its list, or change the password, which also
  removes all of them. A lost laptop has to be removed on each computer it connected to.
- **A server does not see these connections.** A computer can be on a server and take direct connections as
  well. The console then may show it as free while someone uses it directly.
- **A computer that is also on your server is listed once.** Connect to it by its address one time, and the app knows that both
  are the same computer. Its Connect goes through the server, and uses the address when the server is away. When the server
  refuses, the address is not tried.
- **At the sign-in screen**, on Windows and on Linux with X11: choose **Set up the service** on the same page. The
  service takes over the password and the list. If it was set up in another way, the page offers to move them. After that each change needs an administrator. If you remove the service
  later, turn direct connections on again in the app.
- **Linux** can be reached only with an X11 desktop. With Wayland the switch is not offered. Any Linux desktop can
  connect to others.
- How it works and what was turned down: [`docs/adr/0018-direct-connection.md`](../adr/0018-direct-connection.md).
