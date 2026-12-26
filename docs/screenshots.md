# Screenshots

All pictures show version 0.10.0. First the real console, running in the built image. The devices are simulated by a test tool.

| | |
|---|---|
| ![The Devices page with five computers and their status](../screenshots/web/03-devices.png) | ![One device: its identity, permissions and recent sessions](../screenshots/web/05-device.png) |
| ![The Sessions page with one connected session](../screenshots/web/06-sessions.png) | ![The audit log](../screenshots/web/08-audit.png) |
| ![Creating a policy](../screenshots/web/07-policy.png) | ![The Devices page in dark appearance](../screenshots/web/09-devices-dark.png) |
| ![Settings: daily backups and the list of backup files](../screenshots/web/11-settings.png) | ![The page that asks before a desktop app is signed in](../screenshots/web/12-app-sign-in.png) |
| ![Controlling a computer from the browser. The picture is a drawn test pattern sent by a test agent, not a real screen](../screenshots/web/14-control.png) | ![The Account page with passkeys, browsers, and signed-in apps](../screenshots/web/13-account.png) |

A computer reached by RDP, from the browser. It is a test computer in a container that shows one terminal.

| | |
|---|---|
| ![Adding a computer that is reached by RDP: name, group, address and sign-in](../screenshots/web/15-add-rdp-computer.png) | ![The page of a computer reached by RDP, with its address and who can connect](../screenshots/web/16-rdp-computer.png) |
| ![The screen of a computer reached by RDP, shown in the console](../screenshots/web/17-rdp-connected.png) | ![The screen of a computer reached by VNC, shown in the console](../screenshots/web/18-vnc-connected.png) |

The desktop app, a development build on a virtual screen in a Linux container. The other computer is a
test program that sends a drawn picture, not a real screen. The app looks the same on a Mac and on Windows.

| | |
|---|---|
| ![The first page of the app, where the line from the console is pasted](../screenshots/desktop/linux/01-first-page.png) | ![The list of computers with Connect and View only](../screenshots/desktop/linux/02-computers.png) |
| ![A session window showing the other computer's screen](../screenshots/desktop/linux/03-session.png) | ![This computer: its name, the switch for connecting when nobody is here, and its key](../screenshots/desktop/linux/04-this-computer.png) |
| ![The question a computer shows when someone asks to connect and its switch is off](../screenshots/desktop/linux/05-request.png) | ![Settings with the update switches](../screenshots/desktop/linux/06-settings.png) |

On a Mac:

![The first page of the app on a Mac](../screenshots/desktop/macos/01-first-page.png)

On a Windows test PC, the page of a computer that the service shares:

![The PC's name, its server, its verification code, the service's version, and the switch for connecting when nobody is here](../screenshots/desktop/windows/01-service-this-pc.png)

Direct connections, without a server:

| | |
|---|---|
| ![This computer with direct connections on: the address, the password that is set, and the port](../screenshots/desktop/linux/09-direct-this-computer.png) | ![Computers, with a field for an address and one saved computer](../screenshots/desktop/linux/10-direct-computers.png) |
| ![Computers, with a computer that was found on the network and its Connect button](../screenshots/desktop/linux/11-direct-found.png) | |
