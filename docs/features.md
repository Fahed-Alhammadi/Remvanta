# Features and limits

Everything Remvanta does today, and what it does not do or has not proved yet.

## Features

- **Everything on one web page.** Your computers, what each one lacks, sessions, the audit log with CSV export, settings, light and dark
  appearance, a phone-sized layout. The server makes it; there is nothing to install where you sit.
- **Control from the browser.** Choose Connect beside a computer: its screen, your mouse and keyboard, and clipboard text. Each opens in a
  window of its own, up to 16 at once.
- **One small app for macOS, Windows and Linux.** It only connects the computer it runs on to your server. Its window says whether the
  computer is connected and what is missing, with one button that repairs it.
- **No open port on your computers.** They connect outward only, and there is no reusable remote-access password.
- **Files and sound in the browser.** Look through the disk of a computer, fetch files, and drop files or whole
  folders on its screen to send them. Turn its sound on. You see what the person signed in there may open, and nothing at the lock or sign-in screen. Each computer has a switch for files.
- **It connects again by itself** when the server or the network was away for a moment, for sessions that nobody had to answer.
- **Full screen** with a small bar: keys to send, the screens, Disconnect. Where the browser has it, keys such as Alt+Tab go to that computer too.
- **A computer asks, you accept.** Type the server's address in the app on that computer. It shows up on the web page; accept it when
  both screens show the same code, and it is ready to be used with nobody there.
- **With nobody there.** The computer's own switch must be on, and you need two-step sign-in. The server cannot turn that switch on.
- **People:** owners and admins invite them with a private link or by email, change their name, address and role, make a new link when one is lost or a password is
  forgotten, and disable or delete them.
- **For one person first.** Groups, users and policies stay hidden while you are the only user and nothing is held back. Settings shows them. Then
  being in a computer's group is the permission, and the group's policy says what a session may do.
- **Ready to be reached.** A page for owners and admins that says for each computer whether it can be used with nobody there, and what is missing. It
  knows only what the computer reports: not whether a Linux sign-in screen uses Wayland, or whether a Mac starts Remvanta at sign-in.
- **Or with someone asked.** Turn off the switch on the computer, or unattended access in the policy, and the person at the computer sees who is asking and
  approves view, control, clipboard, files and sound one by one. A banner with Stop stays on screen either way.
- **The apps start with the computer** when its user signs in, and connect again by themselves after the
  network or the server was away.
- **Port 443 is enough.** Every session begins through your server, on its web address. When the browser and the computer can reach each other, it moves to a direct
  connection by itself, and comes back when that breaks. The page always says which way is used, and has a switch "Always through the server" for each computer.
- **A relay for the other way,** inside the same container and off in the example. It serves apps older than 0.14.0, and can spare a slow line of your server.
- **Encrypted from end to end on every way.** WebRTC with DTLS-SRTP, and AES-256-GCM with fresh keys through the server, which cannot read it. Device keys come on top, so the browser and the computer can check each
  other and not only trust the server. See [how two devices verify each other](security/peer-binding.md).
- **Sign-in:** password with an authenticator app, recovery codes, and passkeys. A passkey also confirms that it is you before a
  connection or a risky change. An owner who lost the password gets a link from a command on the server.
- **Device keys in secure hardware** on a Mac (Secure Enclave) and on Windows (TPM).
- **Backups:** daily, on demand and before each change of the database, from the web page or the command line. Restore is a command.
- **Signed updates, tried first:** each desktop app updates itself from GitHub Releases. It checks the signature and tries
  the new version on the computer; one that does not work there is not installed.

Later: a Mac at its login window, single sign-on, session recording with consent, Wake-on-LAN, Arabic.

Not planned: remote shell or scripts, hidden monitoring, keystroke logging, credential capture.

## When a session goes through the server

This is the way for every session that finds no direct connection. It is made so that text stays sharp and the mouse and keys come first. A film on a slow line is what it does worst. The numbers are
from test programs with a drawn picture, in Chrome and Firefox, on a line that a script made slow. Where it says "simulated", they come from a calculation and not from a real line.

| | On a fast line | On 4 Mbit/s | On 1 Mbit/s |
|---|---|---|---|
| The whole screen moves, like a film: pictures a second | 15 to 20 | about 5 | about 2 |
| How late the sound of that film is | 0.1 to 0.15 s | about 0.3 s | 0.35 to 0.5 s, for moments up to 0.75 s |
| A typed letter is seen after, in an editor without a film | 0.04 s | 0.14 s, on a line with a way of 0.1 s there and back | not measured |

- **When the way is long, there are fewer pictures, also on a fast line.** At 0.4 s there and back 6 to 7 a second came, at 0.6 s about 5. A line over a satellite can be that long.
- **When the way becomes that long during a film with sound,** or a thin line with such a way becomes a fast one, only 1 to 2 pictures a second may be left for a minute or more. In the calculation
  that came in most cases from 0.4 s on, but seldom at 0.4 s on a line that was fast all the time. At 0.3 s it came in up to half of the cases, and at 0.2 s hardly ever. It mostly ends when the
  screen is calm for a moment. A session that begins on the long way seldom has it (all simulated).
- **Under 1 Mbit/s the sound of a film comes later** (simulated): on a steady 0.5 Mbit/s mostly less than 1 s late, and at worst about 1.5 s. When a line suddenly becomes that thin, up to 5 s for a moment,
  and more when a file goes too.
- **Beside a film over the whole screen a typed letter comes later** (simulated): after about 0.5 s on 2 Mbit/s and 0.8 s on 1 Mbit/s. When a file goes too, it is more than 1 s on 1 Mbit/s.
- **On a Linux computer add half a second to the sound.** It is the time in which the system hands the sound over.
- **Everything uses your server's line twice,** in and out. The picture is held to about 12 Mbit/s.
- **In heavy motion on a slow line the picture is 1,280 wide** instead of up to 1,920. It is sharp again about 2 seconds after the motion ends, later on a very slow line.
- **After a line has changed** it takes up to 20 seconds until the sound is as early as it can be.
- **When your browser's sound output stands still for a moment,** what was missed is left out, and the sound is as early as before after about a second.
- **On a restless line** a film with sound is less smooth or later than the same film without sound. Simulated, this was so in about 1 to 5 of 100 cases, and in 14 of 100 when the way suddenly became much longer.
- **Files wait for the mouse and the picture.** Beside a film over the whole screen, on a line of up to about 6 Mbit/s, a download gets only about 0.5 to 1 Mbit/s (simulated) and takes much
  longer than alone. Beside a file on 4 Mbit/s a typed letter is seen after about 0.3 s.
- **When the way suddenly becomes much longer,** files are very slow for up to a minute (simulated). The mouse and the picture are not.
- **When a line suddenly becomes much slower during a file,** the next key waits for what is already in the line: 6 to 8 seconds, once, when 20 Mbit/s fell to 1.
- **When a direct connection dies without a word,** the picture stands still for some seconds until the page goes on through the server: at most 3.3 s in 80 tries. Files on their way have to be sent again.
- **When the line to the server is cut,** the computer lets go of a key that was held down after 4 to 5 seconds. The same session goes on when the line is back in time.
- **The browser must decode H.264 and Opus itself (WebCodecs).** Current Chrome, Edge and Firefox on a computer do, and Safari from version 26, as their makers say. Without it for pictures, the session needs a direct
  connection or the relay, and so port 3478. Without it for sound, you see the screen and hear nothing, and the page says so. Without port 3478 and without a direct way such a browser cannot connect.
- **"Always through the server" needs 0.14.0 on the computer.** With an older app the session goes the usual way, and the page says that.
- **The server sees when something moves and how much,** though not what. See [what it can and cannot do](security/peer-binding.md#what-the-server-can-and-cannot-do-here).

## Known limitations

- This is a preview. One person used earlier versions between a few real computers, at home and briefly over the internet.
- **While your server is down, no computer can be reached.** There is no other way in.
- A Mac at its login window cannot be reached, and a Linux PC with Wayland cannot be controlled. Until 0.10.0 VNC or RDP was a way around.
- Port 443 alone is enough only when the computer has 0.14.0 or newer and the browser can show such a picture. Else [port 3478](guides/install.md#when-port-3478-helps) is needed, also at home.
- On Windows the app was tried on one test machine, and by one person on their own PC. On Linux it has run in containers and on
  one small virtual PC.
- On Windows, the first time someone connects, Windows' firewall asks whether Remvanta may be reached from
  the network. On the test network the session worked with that question unanswered and after Cancel, but
  nobody is there to answer it on a far PC, and other networks may differ.
- A session to a Windows PC can end at once with a black window. The cause is not known yet; see
  [When a session fails](guides/when-a-session-fails.md) for the log file that will tell.
- There is no Mac build for Intel, and no Linux or server build for Arm.
- Updates were tested against a test feed on all three systems. From the real release feed, the app updated itself from
  0.7.4 to 0.8.0 on one computer of each system; the service has not done that yet. The trial of a new version
  does not see a fault that comes later, a black picture or a window that does not open. The AppImage needs glibc 2.41 or newer (Debian 13, Ubuntu 25.04, Fedora 42).
- On Linux, a host in a Wayland session is watch only, and Wayland is untested.
- The web page shows one of the computer's screens at a time and passes clipboard text only (no pictures), and the remote picture is at most 1920 wide.
- Sound was tested by measuring what arrives: a Linux host played a tone and the test agent on a Mac received
  the same pitch. In a browser a test tone was heard, from a test program. A Mac host (needs macOS 14.6) and a
  Windows host record their sound through the same library, and neither was tried. On Linux the host needs
  PulseAudio, or PipeWire with its PulseAudio layer, and its sound is heard about half a second late, whichever way the session goes.
- Choosing which screen to show was tested with a Linux host that has two screens (X11), from the test
  agent on a Mac. A Mac host always shares its main screen: the capture library
  gives no list of screens there, and the one Mac this was built on has a single display. A Windows host
  with two screens is written and has never been run. The picker in the browser has not
  been seen with a host that has two screens.
- Files: up to 1 GB each and 5 GB a session, 10,000 files and folders a session, and nothing is deleted or renamed. Folders are sent whole, but fetched file by
  file, and names that start with a dot are refused. You cannot drag a file out of the remote screen: it is a picture. None while nobody is signed in at the computer or its
  screen is locked. A fetched file is kept in the browser until it is whole. When a connection breaks, files on their way have to be sent again.
- Tested in Chromium, Chrome and Firefox by scripts, mostly against test agents. The browser keeps its
  key in its storage; clearing the site data registers that browser again. With an app older than 0.3.0 on
  the computer, a browser can only watch.
- **The page notices when it shows the computer it runs on.** A browser does not know which computer that is. So for the first seconds of a session a few black and white stripes stand at the bottom left, and
  the page looks for them in the picture. It does not notice when the computer shows another of its screens. Which computer it was is kept in the browser, for a warning before the next connection.
- Connecting to a computer needs the web page on HTTPS or localhost.
  Remvanta makes no certificate itself: see [HTTPS with a reverse proxy](guides/https.md).
- "Keys" has Ctrl+Alt+Del for a Windows computer only when the Remvanta service runs there. Windows
  takes that key only from a system service.
- Windows+L from the page locks a Windows computer only when the Remvanta service runs there. With only the app it does nothing, on purpose: that app cannot type on the lock
  screen, so nobody far away could unlock the computer again. In a browser on a Windows PC these keys lock the PC you sit at.
  With "Allow access to this computer" off, a locked PC takes no new connection, as nobody can be asked there: when your session ends, somebody has to unlock the PC at its desk.
- In full screen the browser gives keys such as Alt+Tab to the page only in Chromium browsers, such as Chrome and Edge. No browser gives Ctrl+Alt+Del. "Keys"
  has both.
- A computer stays "Not yet verified" on the page until you have compared its code once. The code is in Settings in the app on that computer. If you never
  compare it, you trust your server to connect you to the right one.
- A Mac that restarted and waits at its login window cannot be reached until someone signs in there.
  Automatic login is the way around it. A Windows or Linux PC can run the service.
- The Linux service shares X11 screens only, not Wayland, and sends no sound.
- The Windows service was tried on one test machine. A lock screen was seen and typed into from far. A real sign-in screen and unlocking with
  the password were not tested. A new version is tried before it is installed, but there is no way back by itself when a fault shows only later.
- Started at sign-in, the app shows no window and sits in the tray or menu bar. A Linux desktop without a
  tray shows nothing then; start the app again to get its window.
- The panel beside the icon is on Windows, macOS and KDE. GNOME and other Linux desktops show a short menu.
- When the system service shares a computer, the panel names who is connected but cannot end it. Click the bar at the top of the screen.
- With nobody there, a computer trusts your server about who is asking
  ([ADR 0013](adr/0013-unattended-trusts-the-server.md)). Someone who takes over the server, or your
  sign-in and second step, can use your computers whose switch is on, and their files.
- The device key is kept in secure hardware on a Mac (Secure Enclave) and on Windows (TPM), both tested on
  one machine each. On Linux, and on a PC without a TPM, it is a file that only your user account can read.
  The computer's page on the server shows which.
- Passkeys work only over HTTPS, and have been tested only with a browser's built-in test authenticator.
- A passkey is an extra way to sign in. Owners and admins still set up an authenticator app first.
- Backups are not encrypted. Protect the file yourself.
- Restore replaces everything. There is no way to restore a single user or device.
- Email needs a mail server of your own. Without one an invitation is a link that you pass on yourself, and so is one for a lost password, which an owner or admin makes. A username cannot be changed later. Only the
  sign-in, STARTTLS and TLS of a test mail server were tried, no real mail service.
- The relay in the image is coturn 4.6.1 from Debian, with Debian's security fixes, not the newest upstream.
- Sign-in attempts are limited in memory, so a restart clears the counters.
- Signaling connections are held in memory by one server process. Running two servers on one database is not
  supported.
- With the app alone, unattended access works only while somebody is signed in and the app is running. A Windows
  or Linux (X11) PC with [the service](guides/sign-in-screen.md) does not need that. The app's own switch was not
  pressed by a test on Windows.
- A policy can keep the clipboard out of unattended sessions ("Let those sessions use the clipboard", on by
  default). Nobody is at the computer in such a session to see its clipboard being read.
- Before a file is received, the app checks that it leaves 256 MB free on the disk. Where the system cannot
  say how much is free, the file is taken anyway.
- The Windows installer is not code signed, so Windows shows a warning when it is installed.
- Hardware video encoding, Retina-resolution capture and Safari are untested. Safari's engine was tried, not Safari itself. Over the
  internet only one pair of computers was used, by hand and briefly, through the relay and through a VPN.
- The peer verification design has not had an outside review.
