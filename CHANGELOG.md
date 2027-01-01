# Changelog

Newest first. After 0.16.0 the server and the app have versions of their own.

## Unreleased server

Changed:

- **The server and the app have versions of their own from now on.** A new server no longer means a new app on every computer. The web page offers the newest app that was out when the server was built.

## App 0.17.1 (2027-01-01)

**Two libraries of the Linux app are updated.**

**Before you update:** nothing to do. The server stays on 0.16.0, and the apps work with it.

Fixed:

- **The library with which the Linux app talks to the desktop could stand still for ever in some programs** (RUSTSEC-2026-0752 in zbus). The library is updated. We read how the app uses it and found no place where this could happen, so this is a precaution.
  Nothing changes for Windows, the Mac and the Linux system service.
- A small library behind the Linux window (`field-offset`) is updated too: its makers had withdrawn the version in 0.17.0.

## App 0.17.0 (2026-12-30)

**Two repairs in libraries: a rare crash at the end of a session, and a fault of the tray on Linux.**

**Before you update:** nothing to do. The server stays on 0.16.0, and the apps work with it.

Fixed:

- **The app or the service could end by itself, very rarely, when a session changed its way or ended,** mostly on Linux and Windows. The video library freed memory that one of its threads still used. Its makers have repaired that, but no version of theirs has the repair yet, so it is taken over
  here ([cisco/openh264#4046](https://github.com/cisco/openh264/pull/4046)). A full test of ours found it.
- **On Linux another program on the same computer could make the app use up memory, or cut it off from the tray** (RUSTSEC-2026-0740 and 0741 in the zbus library). The library is updated. That also repairs the older fault
  RUSTSEC-2026-0724, known since 0.12.0. The server, Windows, the Mac and the Linux system service were not affected.

## 0.16.0 (2026-12-30)

**Managing the people on your server, and deleting several backups at once.**

New:

- **Every person on the Users page has Edit and a menu.** Owners and admins change the name, email address and role, and can **delete** somebody. Past sessions and the audit log keep the username, which is free again.
- **A new invitation link** for somebody whose link got lost or ran out, and **a new password link** for somebody who forgot the password, also without a mail server. The page says when somebody needs a new link. A new address or role, or disabling the account, ends the open links.
- **Several backups can be selected and deleted at once** under Settings, Backups.

Fixed:

- **The app and the service can no longer end by themselves while they start** because the encryption library was not content with the random numbers it took from the processor's timing. They come from the operating system now. The library's makers
  know of this fault, above all on Windows in virtual machines and in services while Windows starts. We saw it in another program with the same library, not in Remvanta.
- The menu of a row stood 10 pixels too far to the left where a scroll bar takes room, and left the page on a phone.

Changed:

- **Inviting says how the person gets in:** you send the private link yourself, or the server sends it by email. With a mail server you choose. The person sees their username when they choose a password.
- **Making somebody an owner starts their account fresh:** password, passkeys and second step are removed, and the page gives you a new invitation link for them. An admin may have had a hand in the account before.
- Only an owner can change the name of another owner. Before, an admin could.
- An invitation goes out by email as before. A program that does not want that says `send_email: false`.

## 0.15.0 (2026-12-29)

**A new look in light and dark, and three things that did not work: the picture of yourself behind a firewall, the email settings, and deleting backups.**

New:

- **A new look** for the web page and the app: glass panels in Daylight and Midnight, with a switch at the bottom left. "System" is still there, on the Account page.
- The overview says in one line how things stand, and the bar at the top says when your server does not answer.
- The folders above the open one can be clicked in the files of a computer.
- **Owners and admins can delete backups** under Settings, Backups.
- **The page notices when you connect to the computer you sit at,** where you would see your own screen in itself without end. It says so, and the next time already before it connects.

Fixed:

- Adding a picture of yourself failed when a reverse proxy with a firewall (OWASP's rules) stood in front of the server. When something in front of the server refuses a request, the page now says so.
- Settings, Email showed only the mail server until something was typed there. All fields are there now, and the sender has one for the name and one for the address. What is typed without a mail server is no longer thrown away without a word.

Changed:

- Quitting the app on a computer with the Remvanta service now says plainly that people can still connect, and how to stop that.
- The Linux package is made with fixed tools whose sums are checked. The first part of the AppImage was fetched anew for each build from an address whose file can change.

## 0.14.0 (2026-12-29)

**Port 443 is enough. When the browser and the computer cannot reach each other, the session goes through your server, which cannot read it.**

**Before you update:**

- **Update the server first, then the apps.** An older app stays connected and goes on as before.
- **Leave your `docker-compose.yaml` as it is.** It goes on working unchanged. The example for new servers leaves out port 3478 and the ports 49160 to 49179 from soon after this version on. Do not take that over yet.
- **You may close port 3478 (and 49160 to 49179), but only when two things are true:** every computer has the new version, and in every browser you use you saw a session say **Through the server (443)**. To see it, open **Details** of a
  computer, turn on **Always through the server**, and connect. The switch counts only in that browser. Before that, a computer with an older app, or a browser that cannot do it, may find no way any more.
  [Closing port 3478](docs/guides/install.md#closing-port-3478) has the steps. Open the port again before you ever go back to an older version.
- **A reverse proxy must pass WebSockets on for the whole address,** without a limit on their size or speed. The examples for nginx and Caddy in the guide need no change.
  For Caddy, [keep the browser's token out of its log](docs/guides/https.md#keep-the-browsers-token-out-of-the-proxys-log).

New:

- **Sessions through the server.** Picture, sound, mouse, keys, clipboard and files, on the same address as the web page. Every session begins there, moves to a direct connection when there is one, and comes back when that breaks.
  It is sealed between the browser and the computer. On a slow line text stays sharp, the mouse and keys come first, and films suffer: [what to expect](docs/features.md#when-a-session-goes-through-the-server).
- **Always through the server,** a switch for each computer, under Details. It counts for the browser you set it in.
- The page, the list of sessions and the overview say which way a session goes: "Direct", "Through the relay" or "Through the server (443)".

Changed:

- In the history, sessions from before 0.11.0 that went by RDP or VNC say "RDP or VNC".
- When many files come at once, one line of the audit log can stand for several, and says how many.

Fixed:

- The sound of a Linux computer came about two seconds late. Now it is about half a second.
- When a computer changes its sound output, for example to headphones, its sound goes on after a moment. This was tried on Linux only.
- A quick click could arrive before the last movement of the mouse.
- Windows+L from the page did nothing. It now locks a Windows PC that runs the service, and the session goes on at the lock screen. With only the app it still does nothing, on purpose:
  nobody far away could unlock that PC again.
- On a touch screen a button could stay pressed on the computer when the browser's system took the touch over.
- On a Windows PC with the service the banner did not come back after somebody had clicked it once, until the service started again.
- On such a PC the banner was hidden behind Windows' own pages over the whole screen, for example an offer after a restart.
- On such a PC a program could keep the banner away by showing a desktop of its own. The banner now stands there too, and where Windows lets none stand, the session ends after about three seconds, and a new one at once.
- The banner begins with the words that matter, "Connected with Remvanta, click here to end it", on Linux too. The name of the far computer comes last and cannot push them away. The banner also comes back above
  Windows' on-screen keyboard.
- A browser is registered only with a name of at most 64 letters, without characters that cannot be seen.
- After loading the page again in Firefox it could say that someone is already connected, when that was you.
- Closing the tab in Firefox did not always end the session at once, and the computer stayed busy for half a minute. It now ends within about ten seconds also when Firefox does not send
  what the page says.

## 0.13.1 (2026-12-27)

The programs are the same as in 0.13.0. This version was published to check on real computers that the service of 0.13.0 finds and installs a new version by itself.

**Before you update:** nothing to do. Read the notes of 0.13.0 when you come from an older version.

## 0.13.0 (2026-12-27)

**A panel beside the icon in the menu bar or the tray. PCs with the service update themselves sooner.**

**Before you update:** update the server first, then the apps. PCs with the service follow by themselves. The service of 0.12.0 and earlier
looks only every six hours, so that can take a while.

**A Linux PC with the service on a line slower than about 30 Mbit/s does not get this version by itself:** the old service gives up a download after 30 seconds. Do it once by
hand there: download the AppImage, then `chmod +x Remvanta-0.13.0-x86_64.AppImage` and `sudo ./Remvanta-0.13.0-x86_64.AppImage service-setup`. The PC stays added. Windows needs only
about 4 Mbit/s.

On a Mac the second icon in the Dock can appear one more time with this update, because the old version does the restart. Quit Remvanta and open it again.

New on the computers:

- **A click on the icon opens a small panel** instead of a plain menu, with the left and the right button. It says whether the computer can be reached and who is
  connected, and has Stop, the web page, the switches for access and files, and the code to compare. A double click opens the window.
- A new version that waits for a restart is offered there too.
- On GNOME, which draws such menus itself, the icon has a short menu: open the window, the web page, Settings, Quit.

Changed:

- **The service on a Windows or Linux PC normally updates itself within about ten minutes** of a new version, no longer within six hours. It still waits while somebody is connected.
- The web page says when it is the service of a computer that runs an older version, and how long it takes to update itself. Before, it told you to update the app, also
  when you just had.

Fixed:

- On a Mac the app showed a second icon in the Dock after an update, until it was closed and opened again. Now it starts again only once the old one has ended.
- The service could not download a new version over a slow line: after 30 seconds it gave up. The Linux package is over 100 MB.

Known:

- On Linux two parts of Tauri still use a version of the zbus library with a known fault (RUSTSEC-2026-0724), as in 0.12.0. A program that already runs as the same person could keep the app
  from showing its window when it is started a second time. It gives nobody access. There is no repaired version of these parts yet.

## 0.12.0 (2026-12-27)

**Each computer in a window of its own. Drop files and folders on its screen.**

**Before you update:** update the server first, then the apps. Sending whole folders needs this version on the computer as well.

New on the web page:

- **A window for each computer.** Connect opens it, and the list stays where it is. Several computers can be open side by side. Choosing Connect again brings the window
  back to the front. Hold Ctrl (Command on a Mac) for a tab instead.
- **Drop files and folders on the screen** to send them. They go to that computer's Desktop, or into the folder that is open under Get files.
- **Get files** takes the place of Files, and opens beside the screen instead of below it.
- **Your name and picture.** Account has a first and last name, an email address and a picture.
- **Email.** Settings takes a mail server (SMTP). Then the server sends invitations, and the sign-in page has "Forgot your password?". The second step stays as it is.

New on the computers:

- **Remove this computer** takes the computer off the server's list as well. When the server cannot be reached, the app says so.
- The Windows installer offers a desktop icon.

Changed:

- The sound button is called Sound and is lit while it is on. Clipboard and Keys are small menus.
- A session with files may send 10,000 files and folders, no longer 500.

Fixed:

- With sound on, a session page that was reloaded, or opened from a bookmark, stayed black. The picture now comes at once, and the sound with the first click.
- A file dropped beside the files list was opened by the browser, which ended the session.

## 0.11.0 (2026-12-27)

**One server, one web page. The app only connects a computer to it.**

**Before you update:**

- **Update the server first,** and do it soon: computers that install updates without asking may be earlier than you. They stay connected to the older
  server, but a new computer can only be added once the server is updated.
- Then sign in on the server's web page, open **Ready to be reached** from the line above the list of devices, and put right what it names while you can still go
  to the computers. Choose **Allow full control of your computers** there once: servers from before this version do not allow files and sound yet.
- **Direct connections are gone.** A computer that is on no server and was reached only by its address needs a server now: install this version there and
  add it. Versions 0.8 to 0.10 notice this and keep the version they have. 0.7 does not, and neither does an installation by hand.
- **A computer on your server that you reached by its address with nobody there** needs "Allow connections when nobody is here" turned on, on that
  computer. Until then versions 0.8 to 0.10 keep the version they have, because your server would ask somebody there.
- **RDP and VNC are gone.** Computers you reached that way leave the list and their stored sign-ins are erased; the history stays. To go on using such a
  computer, install the app on it. Backups made before this update, also the one the server makes right before it, still contain those sign-ins: delete
  the ones you no longer need, and change those passwords if a file left your server.
- **Port 3478** (UDP and TCP) must be open on the server, also at home.
- On a PC with the Remvanta service the window of the old app stays until you choose **Restart to update** in its Settings. The PC is reached all the same.
- To go back, see the guide "Updating, backup and restore". For a PC with the Remvanta service there is no tested way back.

New on the web page:

- **Files.** While you are connected, choose Files: look through the computer's disk, download files, and send files into the folder you see. You can
  open what the person signed in there can open. While its screen is locked or nobody is signed in there are no files. Each computer can turn it off
  with "Whoever connects can use my files".
- **Sound.** It is off until you turn it on, and the computer records what it plays only then. This browser remembers the choice for all your
  computers until you choose Sound off. Turning it on can connect again, and that stops files on their way.
- **A computer asks, and you accept it.** Type only your server's address in the app. The web page shows the computer, and both show the same code. This replaces
  the line that was pasted before. Settings can turn asking off.
- **Ready to be reached** says for each computer whether you can use it with nobody there, and what is missing.
- **Made for one person.** Groups, users and policies are hidden while you are the only user and nothing is held back. Settings has "Show groups and users".
- **Allow full control of your computers,** one button that changes the policy which holds something back. It says what it allows.
- **A passkey confirms that it is you,** with one touch. The code from your authenticator app still works.
- **It connects again by itself** after the server or the network was away for a moment.
- **Full screen keeps a small bar** with Send keys, the screens and Disconnect. Keys such as Alt+Tab go to the computer where the browser allows it.

New on the server and the computers:

- **A lost password:** `docker exec remvanta remvanta reset-owner` prints a link that works once, for 15 minutes.
- The server makes a backup before it changes its database, and does not start when that fails.
- A computer that was removed on the web page says so, and can be added again from its window.
- The app of a PC with the service updates itself once the service runs the new version.

Changed:

- **The app is one small window.** It says whether this computer is connected, whether that also works after a restart and when locked, and it has the switches for
  access and for files. If something is missing it says what, with one button that repairs it.
- **The service is set up when you add a PC.** Leave "Also after a restart and when locked" ticked; an administrator is asked once. The page in the Windows
  installer that asked for it is gone. The options `/SERVICE` and `/SERVER=` do it without the window; `/SERVER=` takes the address and replaces `/LINE=`.
- Every change of a policy, a group or its members asks you to confirm that it is you.
- The server image no longer contains the programs for RDP and VNC.

Removed:

- In the app: the page Computers, the window of a session, and signing in. Open your server's address in a browser instead. A sign-in the app still has
  is ended by itself.
- Direct connections by address and password, and finding computers on the network. Add the computers to a server instead. Their stored passwords and lists are
  deleted from the computers. If you forwarded port 47820, close it.
- RDP and VNC from the browser. Install the app on those computers instead. A Mac at its login window and a Linux PC with Wayland had no other way in, and
  have none now.

Fixed:

- A PC on which the service was installed but never added went off the air when the app started again.
- Computers that were removed, or whose server was restored from an older backup, could shut the others at the same address out for minutes.
- Setting the service up again could put an older version in its place, and a setup that failed could leave the service stopped.
- A computer whose "Allow requests to connect" was off still told the server that it takes connections with nobody there. Nobody could get in, but the
  server did not know why.

## 0.10.0 (2026-12-26)

**Computers on your network find each other.**

**Before you update:** a computer with direct connections on now shows its name to its network, so that others can find it. They still need its
password. To turn that off: **This computer**, **Let others on this network find it**.

- New: **Found on your network**, on the page Computers. Computers on the same network that have direct connections on show up
  there. Choose Connect and type the password; no address is needed. Both computers need this version. Over a VPN you still type
  the address.
- A computer you connected to before is found again when your router gave it a new address.

## 0.9.0 (2026-12-25)

**Each computer is on the list once.**

**Before you update:** a computer that is listed twice stays so until both computers have this version and you have connected
to it by its address once.

- A computer that is on your server and that you also reach by its address is one entry now, with one Connect button. It
  goes through the server, and uses the address when the server is away or does not see the computer. When the server
  refuses, the address is not tried.
- Fixed: on a Mac, macOS went on capturing the screen for Remvanta after a session ended, until the app was quit. The
  pictures were thrown away and never sent. Capture now stops with the session.

## 0.8.0 (2026-12-24)

**A new version is tried on your computer before it is installed.**

**Before you update:** the update to 0.8.0 itself is still made by the version you have, without the trial. Update a
computer near you first. All later updates are tried.

- The app and the service first start a new version next to the one that is installed. It is installed only when it runs
  and reaches what worked before: your server, and direct connections if you use them. A version that does not work
  there is not installed, and the computer stays reachable with the version it has. Settings then says so and lets you
  try again. The computer cannot be reached during the trial, normally for less than a minute.
- On Windows an update that cannot be finished no longer leaves the PC without the app. On a Mac where the app cannot be
  replaced without an administrator, Settings offers the download page and no longer waits for a password.

## 0.7.4 (2026-12-24)

**Sending files no longer gets stuck, and the Linux app brings what small systems lack.**

- Fixed: a file that the other computer refused, or that was cancelled, right after all of it was sent stayed on the list
  for the rest of the session. After two of those every new file was refused as "busy". The same happened when the other
  computer's answer arrived during a short break of the network.
- Fixed: the Linux app did not start on a system without the usual desktop libraries, such as a small Debian. It now
  brings its own copies and uses them only where the system has none, so nothing changes on an ordinary desktop. To start
  the downloaded file, such a system also needs the package `fuse3`.
- `service-setup` on Linux first checks whether the service can run on the PC. If not, it says what is missing and
  changes nothing. It also says so when the PC has no X11 screen to share.
- The server image is called "latest" only after the apps of the same version can be downloaded, so the download links
  in the console work from the first minute. The image is labelled with its version.

## 0.7.3 (2026-12-23)

**The whole screen of the other computer fits in the window.**

- Fixed: in the app, a wide or maximized window cut off the bottom of the other computer's screen, so its
  taskbar or Dock could not be seen. The whole screen always fits in the window now. Update the app on the
  computer you control from.
- Fixed: sending a small file could stay at "Sending, 0%" for the rest of the session although the file had
  arrived.
- Fixed: the published server image said its version was "dev", in the console too. It says its real version now.

## 0.7.2 (2026-12-23)

**One request to connect is one question.**

- Fixed: when the Windows or Linux service lost the server for a moment while its question about a request to
  connect was open, the question showed a second time, and an answer to the second one did nothing. One
  request is one question now.
- Fixed: a No now also withdraws an earlier Yes to the same request that was lost on its way to the server.

## 0.7.1 (2026-12-22)

**Connections no longer fail while an app signs in to the server again.**

- Fixed: messages between an app and the server could get lost while the app signed in to the server again,
  which it does every eight minutes, or after a short interruption. A connection then did not start, ended
  after half a minute although it worked, or left the computer "busy" for up to half a minute. The app now
  keeps such messages and sends them when it is back, it is back at once, and the server keeps what the
  other computer said meanwhile. A person who answered a request meanwhile is not asked again. Update the
  server and the apps for the whole fix; the order does not matter.

## 0.7.0 (2026-12-22)

**Reach another computer by its address and a password, without a server.**

**Before you update:** a Mac that still runs the app before 0.4.0 no longer updates itself. Download the new
app once by hand from the release page and put it in place of the old one. The Mac stays added. From 0.4.0
on the app updates itself as before.

- **Without a server:** two computers with the app reach each other by address and password, on your own
  network or a VPN. Turn on "Direct connections" under This computer, set a password, and type the address
  on the other computer. The next time one click is enough. Off until you turn it on. See the README part
  "Without a server".
- The first page has a new choice, "Use without a server". The page Computers has the new part "By address".
- The Windows and Linux service can be reached this way too, also at the sign-in screen and without a
  server. It takes the password and the known computers over from the app.
- Windows: turning it on asks an administrator once, for a firewall rule that lets in your own network only.
- Releases no longer publish `appcast.xml`, the update feed that only the Mac app before 0.4.0 read. The
  app has used `latest.json` on all three systems since 0.4.0. The Mac download (the zip) stays.

## 0.6.0 (2026-12-21)

**A Linux PC can be reached at its sign-in screen. Use a browser at home: a guide and fixes for HTTPS behind a reverse proxy. The app stays added when a PC moves to the service.**

**Before you update:** update the server before the apps. The new app on a Windows PC expects the new server
when a PC is moved to the service.

- Linux: an optional system service, as on Windows. It starts with the PC, shows the sign-in screen, lets
  you type the password from far, and is back after a restart with nobody signed in. Set it up once as an
  administrator: `sudo ./Remvanta-<version>-x86_64.AppImage service-setup '<line>'`, or "Set up the
  service" on the app's "This computer" page. It shares X11 screens only, not Wayland, and sends no sound.
  See `docs/guides/sign-in-screen.md`.
- Linux: the service keeps itself up to date, shows a banner while someone is connected, asks the person
  signed in when nobody-is-here is off, and keeps the clipboard shut at the sign-in screen.
- The server lets a Linux PC hand over to its service, as it did for Windows.
- New guide for HTTPS with a reverse proxy (`docs/guides/https.md`), with the lines for Caddy and nginx. A browser can connect to
  a computer that runs the app only when the console is opened by an https address.
- Fixed: a computer that reaches the server through a proxy whose certificate comes from your own authority
  was added but never came online. The app now trusts the certificates its system trusts for every
  connection, not only for the first one.
- Fixed: behind a proxy that puts its own name in the Host header (nginx without `proxy_set_header Host`), a
  browser could not open a session, and computers were told to find the relay at the proxy's inner address.
  Both now follow `REMVANTA_PUBLIC_URL`.
- Windows: after a PC is moved to the service, the app on it stays added as a device of its own, named like
  the PC with "(app)" after it. You can connect to other computers from that PC without adding the app again.
  Nobody can connect to that entry.
- The console marks such an entry "App only" and offers no Connect for it. The PC's own page says that the
  service took the app's place and links to the app's entry. The app's list of computers leaves both out
  where they are the PC it runs on.
- API: `app_only` and `handover_from` on a device, and the refusal `DEVICE_APP_ONLY`.

## 0.5.0 (2026-12-21)

**Windows: reach a PC before anyone has signed in, while it is locked, and after a restart.**

**Before you update:**

- Update the server first. Moving a PC to the service and Ctrl+Alt+Del in "Send keys" need the new server.
- The service is optional and nothing changes for a PC without it. It needs an administrator of the PC once.

- New, optional: the Remvanta service for Windows. The installer can set it up ("Also reach this PC at its
  sign-in screen and while it is locked"); it needs an administrator once and the line from the console.
  The PC is then reachable after a restart with nobody signed in, and while it is locked.
- A PC the app has already added moves to the service with one button on the app's "This computer" page.
  Windows asks for an administrator once. The PC keeps its name and its group; nothing is added a second
  time. After that the app on that PC no longer shares it. To connect to other computers from that PC,
  add the app again.
- Ctrl+Alt+Del typed in a session reaches a Windows PC that runs the service, and "Send keys" offers it
  for such a PC, in the browser and in the app.
- Clipboard text and files work through the service, when the group's rules grant them. Received files go
  to the Downloads folder all users of the PC share (`C:\Users\Public\Downloads`).
- The app's "This computer" page shows what the service does: the PC's name, the server, who is connected,
  and the switch "people in this PC's group connect when nobody is here". Changing the switch needs an
  administrator.
- At the lock screen and the sign-in screen the clipboard is shut: it belongs to the person who is signed in.
- With that switch off, the person signed in at the PC is asked for each connection, in a Windows message
  with Yes and No. At the lock screen and the sign-in screen nobody can answer, so the request is refused.
- A banner is on the PC's screen while someone is connected through the service. A click on it ends the session.
- The service updates itself from the same signed feed, never while someone is connected.
- Where the service is set up, the app on that PC only connects to other computers.
- Mac: the Dock icon goes when the window is closed. Remvanta stays in the menu bar, and the Dock icon
  comes back with the window.
- Server: a device can hand its place to a new key (`POST /agent/handover`). The audit log records
  `device.handover` and `device.replaced`.
- What was tested and what was not is in `docs/adr/0016-system-service-on-windows.md`. Not tested: a real
  lock screen and sign-in screen, typing a password, Windows' administrator question, a release build
  installed by a person.

## 0.4.0 (2026-12-21)

**One desktop app for Mac, Windows and Linux.**

**Before you update:**

- The three separate apps are replaced by one new app. A computer with the 0.3.0 app moves to it by
  updating and stays added, with the same device key. On Windows and Linux the old app installs it as an
  ordinary update. On a Mac the old app updates through its own updater; this path could not be tested
  before the release. If a Mac stays on 0.3.0, download the new app and replace the old one by hand. The
  Mac stays added.
- A computer that may be used when nobody is here now installs new versions of the app by itself, when
  nobody is connected. To keep the old behaviour, turn off "Install updates without asking" in the app's
  Settings on that computer. See [ADR 0015](docs/adr/0015-updates-installed-with-nobody-asked.md).
- On Windows the new app needs Microsoft's WebView2. Windows 11 has it. The installer downloads it on a
  PC that does not.
- The server has no changes that need a step from you.

- One app, the same on all three systems, built with Tauri around the Rust core
  ([ADR 0014](docs/adr/0014-one-desktop-app.md)). The Mac app (SwiftUI), the Windows app (WinUI 3) and the
  Linux app (Qt) are gone.
- The app stays in the tray or menu bar. Started at sign-in it shows no window. Closing its window does
  not stop it; Quit does.
- A second switch under automatic updates: "Install updates without asking". It follows "connect when
  nobody is here" until you change it. A version is installed this way once; if it does not take, the app
  waits for a person.
- The "This computer" page shows the two macOS permissions with an Allow button each.
- Windows: the device key is kept in the TPM by the new app too, under the same name as before.
- Settings can be opened before a computer is added.
- Development: the core's tests now also run on Windows in CI. The C library `core/crates/ffi` is removed.

Not tested: a session with an installed release copy on Windows (a development copy was used), the app on a
real Linux desktop, the system service for a PC at its sign-in screen (not built yet), and updating from the
real release feed. See `docs/tested.md`.

## 0.3.0 (2026-12-20)

**Use your own computers from the browser, with nobody sitting at them.**

**Before you update:**

- Update the server first, then the apps. A 0.3.0 app with an older server refuses sessions with nobody there.
- A computer needs the 0.3.0 app to be controlled from a browser. With an older app it can only be watched.
- Who can connect with nobody there has changed. Before, a computer let in only a device it had met once
  with a person watching. Now everyone in the computer's group can connect, from a browser or an app, when
  the group's policy allows unattended access and the computer's own switch is on. The computer trusts your
  server about who is asking. Check your groups and policies before you update. See
  [ADR 0013](docs/adr/0013-unattended-trusts-the-server.md).
- A computer that was added before 0.3.0 keeps its switch as it was. To use it with nobody there, turn on
  "connect when nobody is here" in the app on that computer once.
- Connecting from the browser to a computer that runs the app needs the console on HTTPS (or localhost).
  Over plain http the console says so. The apps, and RDP and VNC, work as before.

- Connect from the console to a computer that runs the app: its screen, your mouse and keyboard, clipboard
  text ("Send text", "Get its clipboard"), and a menu for keys the browser keeps (Alt+Tab, the Windows key).
  Ctrl+Alt+Shift gives your keyboard back to the page.
- Add a computer with one line: Devices, Add device, download the app, "Show the line", paste it into the
  app. The line holds your server's address and a code that works once. It also turns on that computer's
  switch for connecting when nobody is there; on a Mac a ticked box says so and can be cleared.
- A request no longer says whether it is unattended. The server decides: nobody is asked when the policy,
  the computer's switch and the person's two-step sign-in allow it; otherwise someone there is asked.
- The apps start when you sign in to the computer, once it is added to a server (Settings has the switch),
  and connect again by themselves after the server was away. On Windows and Linux they start minimized.
- The devices list says for each computer whether someone there is asked.
- Registering a browser no longer asks for a second check. The Account page lists your browsers.
- Not in this release: a computer waiting at its sign-in screen after a restart cannot be reached until
  someone signs in (planned as a system service in 0.4.0; use automatic sign-in for now). Ctrl+Alt+Del is
  not offered for a Windows computer for the same reason. No files or sound in the browser.
- New in the API: `join_line` from `POST /enrollments`; `unattended` in `POST /sessions` is optional;
  `unattended_allowed` and `control_from_browser` on a device; a signed user statement with each grant
  (label `remvanta/user/v1`, vectors in `contracts/vectors/signed-messages.json`). The error
  `BROWSER_VIEW_ONLY` is gone: with an older app on the computer, a browser's session is cut down to `view`.

## 0.2.0 (2026-12-20)

**Use a computer from the browser by RDP or VNC, with nothing installed on it.**

**Before you update:** nothing changes for existing devices. To use the new feature, allow "unattended
access" in the policy of the computer's group (Policies in the console). Nobody at such a computer is asked
before someone connects, so the server only connects when the policy allows it. A new server now starts with
a policy called "Standard" (view, control, clipboard, unattended allowed); an existing server keeps its own.

- Devices, Add device, "By RDP or VNC": add a Windows PC with Remote Desktop, a Linux computer with xrdp or
  VNC, or a Mac with Screen Sharing, by its address. Then Connect shows its screen in the console, with
  keyboard, mouse and clipboard text.
- The sign-in for that computer is stored sealed on your server, or asked at each connection. It is never
  sent to a browser and never written to the audit log.
- Each connection is a session: listed, in the audit log, with the time limit, ended when rights change.
  One person at a time per computer. Each person needs two-step sign-in and a fresh check that it is them.
- A failed connection says why: the computer did not answer, the sign-in was refused, or someone else signed
  in there.
- The image now contains guacd 1.6.0 from Apache Guacamole. It runs as the `PUID` user and listens inside the
  container only. No new port is published. The image is about 210 MB larger.
- New in the API: `POST /devices`, `connection` and `gateway` on a device, device status `GATEWAY`, session
  route `gateway`, `credentials` when asking for a session, `GET /ws/v1/gateway/{id}`.

To know: your server sees the screen and the keys of these sessions. Sessions between two Remvanta apps are
still encrypted between the two computers. Tested against xrdp and TigerVNC in containers, not against a
real Windows PC or a Mac.

## 0.1.2 (2026-12-20)

**A session that ends now says why, and every app writes a log file.**

- When one side stops a session it tells the server why, in one of a fixed list of words. The server keeps
  that with the session and passes it to the other side. The apps and the console show it, for example "The
  other computer could not capture its screen." Before, both sides showed only "The session ended."
- An app no longer replaces a reason it knows with a plainer one, and an ended session is reported once.
- Errors that belong to a session are shown in that session's window on the Mac.
- Each app writes a log in its data folder (`logs/remvanta.log`, at most three files of about 1 MiB). Settings
  has "Show log file". The log says what happened and why. It holds no password, key, token, clipboard text,
  file name or typed key, and it stays on the computer.
- On Windows and Linux a failed screen capture is no longer reported as a missing permission.
- Console: the session details show why a session was stopped, when the app said.
- New in the API: `end_detail` on a session, `detail` in `session.ended`, and an optional `{"detail"}` in
  `session.end`. Older apps and servers work together with newer ones; they show the plain text as before.

Not fixed yet: a session to a Windows PC can end at once with a black window. The cause is not known. With
this version the Windows PC's log file says which part of screen capture failed; please attach it to a
[report](https://github.com/Fahed-Alhammadi/Remvanta/issues). The Windows changes in this version were
compiled but not run on a Windows PC.

## 0.1.1 (2026-12-20)

**Fixes from the two reviews of 0.1.0. The Windows app now opens.**

- Windows: the app stopped as soon as it started. The installer of 0.1.0 was built without the app's resource
  index (`Remvanta.pri`), which Windows' own controls need, and without the window's icon file. Both are
  included now. The first page also no longer depends on the navigation bar, and a colour of the system's look
  that cannot be found gives grey instead of an error.
- Windows: when the app stops unexpectedly it writes the reason to `crash.log` in its data folder
  (`%LOCALAPPDATA%\Remvanta`). The file stays on the PC.
- CI and the release workflow now install the Windows app, check that those files are there, and check that
  its first page appears. A release cannot be made without that. With `REMVANTA_START_LOG=1` the app writes
  its start steps to `start.log` next to `crash.log`.
- Console: a slow "Load more" could add rows from the filter you had before to the list you see now, in
  Devices, Sessions and the audit log. A late answer for an old filter is now dropped.
- Server: a restore that is interrupted while it replaces the data can no longer leave a new database with old
  keys, or the other way round. Both are made ready first, the switch is written down step by step, and the next
  start finishes it. The old database and keys are kept until the server has started on the restored ones. If it
  never does, the next start puts the old ones back. The server refuses to start in between.
- Server: two backups made in the same second no longer end up as one file. The second gets `-2` in its name.
- Server: an audit export that leaves out older events now says so, in its last line and in the header
  `X-Remvanta-Truncated`. The console says that an export holds the 10,000 newest events.
- Console: Sign out no longer shows the sign-in page when the server did not answer. It says that sign-out
  could not be confirmed and offers to try again.
- Apps: an address that starts with `http://` is accepted only for a server on your own network (this computer,
  a private address, a name without a dot, or a name ending in `.local`, `.lan` and the like). A server reached
  across the internet needs `https://`.
- Apps: Sign out now says when the server could not be told, or when the sign-in could not be removed from the
  computer, instead of saying nothing.
- Apps: removing a computer from the server turns its unattended access off. Adding it again starts with it
  off, until someone at that computer turns it on.
- Apps: the device list is no longer cut off at 100 devices.
- Linux: the other computer's last picture is no longer kept in memory after a session ends.
- Security, found by our own review before this release:
  - A host's "yes" to a request now lasts two minutes and is dropped when the request ends. Before, a server
    could use an old yes much later, when nobody was at the computer.
  - The verification code of the other computer is worked out by the app from that computer's key. Before,
    the app showed the text the server sent, so a dishonest server could show a matching code for a swapped key.
  - Wrong sign-in codes (second step) are now counted per account across sign-ins. Before, someone who had the
    password could try five new codes with every sign-in, without limit.
  - Linux: the ticks for clipboard, files and sound in the question window no longer carry over to the next
    request, and names chosen by other people are shown as plain text.
- Restore: three more interruptions are handled. A server stopped while it confirmed a restore keeps the
  restored keys. A restore stopped between its two database steps finishes at the next start. A database
  that cannot be reached keeps the staged backup for the next start.
- Windows: answering "Cancel" to "end the session?" no longer stops the app's core, and asking twice no longer
  ends the app. Linux and Windows: not tried by hand.
- Linux: the other computer's last picture is removed from the window when the session ends.
- Leaving a server reports it when its data could not be removed from the computer.
- Mac: a build made by hand now gets a build number that grows with the version. Releases already had a
  growing number (0.1.0 is build 2, 0.1.1 is build 3).
- Mac: when the updater cannot start, "Check for updates" says why and tries again, instead of doing nothing.
- Building the server from source now needs Go 1.27.5 or newer, which has the fixes for four advisories in Go's
  own library. The published image was already built with it.

**Before you update:** if you typed your server's address into an app as `http://` with a public name or a
public address, the app will ask for it again. Put the server behind HTTPS and enter the `https://` address.

## 0.1.0 (2026-12-19)

**The first public release: the server image and the desktop apps for macOS, Windows and Linux. A preview for testing.**

- **Read this first:** everything here was built and tested on one Mac and one Linux test machine. It has not
  been used between two real computers over the internet. The Windows app is built by CI and has never been
  started. No independent security review has been done. The README says what was tested and what was not.
- The server is one container: `ghcr.io/fahed-alhammadi/remvanta`. The apps are on the release page: a signed
  and notarized Mac app (Apple silicon), a Windows installer (not code signed), and a Linux AppImage (x86-64).
- The About screen of each app now links to help, feedback, the website, the source code and the privacy
  policy.
- CI builds the Windows app and its installer on Windows on every push.

Built on the way to this release:

**The device key lives in secure hardware on a Mac, and on Windows where there is a TPM.**

- **Mac:** a new enrollment makes the device key in the Secure Enclave. It cannot be read out or copied to
  another Mac; the app keeps only a sealed handle. Tested on one Apple silicon Mac: the app enrolled, signed
  in to a test server and connected to another device with that key.
- **Windows:** the same with the TPM. Written, compile-checked, never run.
- **Linux:** unchanged, the key is a file only your user account can read.
- Each app shows where its key is kept ("Device key" under This Mac / This PC / This computer). If the
  hardware gives no usable key the app falls back to a file and says so.
- **Before you update:** nothing to do. A computer that is already enrolled keeps its file key. To move it into
  secure hardware, remove the computer from the server in the app and enroll it again.
- The console is built with pnpm 12 (was 10). Every other dependency was checked on 2026-12-19 and is on its
  newest stable version; the three audits (Go, Rust, npm) found nothing.
- Two scripts test the Rust core and the console in containers (`scripts/test-core-in-docker.sh`,
  `scripts/test-console-in-docker.sh`), for a computer with Docker and without Rust or Node.
- CI also runs the updater test (`scripts/e2e-update.sh`) on every push.
- **Fixed:** a clipboard or file transfer made in the first moment of a session could be missing from the
  audit log, because the host's report reached the server before the server had heard "connected" from both
  devices. Found by the core test.

**Relay over TLS, a switch for the clipboard in unattended sessions, and a free-space check for files.**

- **Relay over TLS (port 5349).** With a certificate in `/certs` the relay also listens with TLS, and apps are
  given a `turns:` address. A renewed certificate is read without a restart. Tested in the container with
  coturn's test client; not yet from an app on a network that blocks everything else. Without a certificate
  nothing changes.
- **Policy: "Let those sessions use the clipboard".** A policy can keep the clipboard out of unattended
  sessions. On by default, so existing policies behave as before. API field `unattended_clipboard_allowed`
  (optional when saving a policy).
- **Files:** a file that would leave less than 256 MB free on the receiving disk is refused before it starts
  (`no_space`).
- **Tests against a server that lies.** The checks a device makes on every grant are now in one place
  (`core/crates/engine/src/grant.rs`) with tests that play a server holding the real signing key: it cannot
  widen what a person approved, name another computer, start an unattended session by itself, swap a known
  computer's key, or give a browser more than viewing.
- **A session lives through signing in again.** Devices sign in to the server again every 8 minutes. A test
  now runs a session across four of those (shortened to 4 seconds) on both sides.
- **Before you update:** nothing to do. The database gets one new column by itself.

**The Windows and Linux apps can update themselves. Linux is tested end to end; Windows has never run.**

- The core looks for a newer version in a fixed file of the latest release, downloads it in the background,
  checks its signature against this project's update key and only then offers it. It never restarts the app
  by itself. Decision and reasons: `docs/adr/0010-updates-on-windows-and-linux.md`.
- New release tool `remvanta-updatesign`: signs the builds and writes `latest.json`. It refuses a private key
  that does not fit the public key in the apps.
- Tested on Linux against a local feed with a throwaway key (`scripts/e2e-update.sh`): a newer version is
  installed, a changed download and a release signed with another key are refused.
- Settings in the Windows and Linux apps has "Update automatically" (on by default), "Check for updates" and,
  when a new version is downloaded, "Restart to update". A bar in the main window offers the restart too. A
  copy that cannot replace itself links to the download page. In the Linux app the "up to date" and "a newer
  version is available" states were seen in a test run. The Windows code only compiles.
- **Linux AppImage** (`apps/linux/package.sh`). Tested on a machine without Qt: it starts, finds a newer
  version, downloads and checks it, does not restart by itself, and after "Restart to update" the new version
  is the one running. It needs glibc 2.41 or newer.
- **Windows installer** (`apps/windows/installer/remvanta.nsi`, NSIS): installs for one person without an
  administrator, and is what the app updates itself with. Checked for syntax only; it has never run.
- **Release workflow** (`.github/workflows/release.yml`): from a tag it builds the image and the three apps,
  signs the Windows and Linux builds with `remvanta-updatesign`, writes `latest.json` and Sparkle's
  `appcast.xml`, and publishes the release. It has never run, because there is no repository yet. Checked by
  hand with a test key: the appcast step, and that Sparkle's tools accept this project's key
  (`remvanta-updatesign sparkle-key`).
- Never tested: the real feed (there is no release), anything on Windows, signing and notarizing the Mac app.
- The test scripts build their Go helper programs through `scripts/lib/go.sh`. On a computer without Go they
  are built on another one, named in `REMVANTA_GO_HOST`, and copied back.

**Hear the sound the other computer plays.**

- A controller can ask to hear the other computer's sound, and the person at that computer allows it or not
  with its own box, like control, clipboard and files. The policy must allow `audio` too. The sound comes out
  of the controller's speakers and a "Sound on / Sound off" button stops it there. The microphone is never
  used. The browser viewer has no sound.
- A host sends sound only in a session that was granted it, and only after the same checks as the picture.
  If it cannot record its sound, the session goes on without it.
- Tested: a Linux host playing a tone through PulseAudio, heard as the same pitch by the test agent on a Mac,
  and a drawn test tone through the relay. Not tested: sound actually coming out of speakers in any app,
  a Mac host, a Windows host, PipeWire without its PulseAudio layer.
- **Before you update:** the macOS app now needs macOS 14.6 or later (was 14.0). A Mac host asks once for
  permission to record system audio.

**Choose which screen of the other computer to show.**

- A computer with more than one screen shares one at a time. A session starts on the first screen. The
  controller sees a "Screen" list when there are two or more, in the macOS, Windows and Linux apps and in the
  browser, and can change at any time. Watching is enough to do this; no extra permission is asked.
- The pointer lands inside the screen that is shown. Keys and buttons that were held are let go when the
  screen changes.
- Tested with a Linux host that has two screens of different sizes: from a Mac on another machine (picture
  size, pointer position, a session that only watches, the next session starting on the first screen again,
  a screen that does not exist) and from the Linux app (picture and pointer; the app changed screen through a
  development option, the list itself was not clicked).
- Not tested: a Mac host always shares its main screen, because the capture library lists no screens there. A
  Windows host with two screens is written and has never been run. The list in the macOS app, the Windows app
  and the browser has not been seen with a host that has two screens.
- The Linux tests now use an X server with two screens (`scripts/lib/two-screens.sh`).

**Checked on a second machine (Ubuntu 26.04, Intel/AMD, Docker).**

- The server image builds there and passes the smoke test. Until now it had only been built on Apple Silicon.
- The server tests pass with the race detector.
- The Linux app builds with all the Phase 4 code, and its test on a virtual screen passes as controller and as
  host, including the unattended case that had never been run.
- The Windows app's C# compiles with the Phase 4 code. It has still never been built whole or run.
- First sessions between two machines: a Mac controlled a Linux host on the other machine (pictures,
  pointer, click and key), and the whole core test ran through the relay on the other machine, with clipboard
  text and files going over the relay.
- The console test in a browser passes against the image there, including watching a device from the browser.
- Fixed a bug this found: when the controller ended a session right after a file or clipboard transfer, the
  host's report could arrive a moment late and the transfer was missing from the audit log. The server now
  takes such a report for 30 seconds after a connected session ends.
- New script `scripts/test-server-in-docker.sh` runs the server tests on a machine with only Docker.
- Still not done: the clipboard and file buttons in the Linux and Windows apps were compiled but not clicked.
  Both machines are on the same home network; nothing was tested across the internet.

**Fixes from a security review of the Phase 4 code.**

- The host now holds the server's grant to what the person approved: the same controller device and no
  capability they did not tick. Before, a dishonest server could have turned a "view" approval into more.
- A repeated authorization for a running session is ignored. Before, a host that reconnected to the server
  during a session could have ended it or relabelled it as unattended.
- Unattended access now needs a controller that proved its key in an approved session to this computer as
  the host. A key that was only seen no longer counts.
- File transfer: at most 500 files a session, no names that start with a dot or hold hidden characters, and
  received files are marked as downloads on macOS.
- Clipboard: a host answers at most 200 requests a session.
- The browser viewer follows only the session it asked for, and handles messages strictly in order.
- Not tested: these fixes against a deliberately dishonest server, and a session longer than the eight
  minutes after which a host reconnects. The normal paths pass the end-to-end tests.

**Phase 4, fourth part: watching from a browser.**

- The console has a Watch button on a device. It shows the device's screen in the browser, view only, after
  somebody at the device says yes. No keyboard, mouse, clipboard or files, and never unattended
  (`docs/adr/0009-browser-viewer.md`).
- The browser gets its own key that it cannot export, and does the same signed checks as the apps before it
  shows anything. The page has the same label ("Encrypted · Not yet verified", then "Verified device" after
  the codes are compared).
- Registering a browser asks for a fresh two-step check. Your browsers are listed under Account, at most five,
  and removing one ends its session at once.
- The question on the host says when the request comes from a web browser.
- New API: `GET`, `POST /viewer/devices`, `DELETE /viewer/devices/{id}`; `controller_platform` on sessions;
  `platform` in the signaling messages. Database migration `0005`.
- Tested with server tests, the shared signing vectors, and a real browser (headless Chromium) watching a real
  agent on the same Mac with a drawn test picture. Not tested: Safari, Firefox, phones, the relay, a second
  machine. The Mac app builds with the new wording; the Linux and Windows wording was compiled later (see the top entry).

**Phase 4, third part: file transfer.**

- A session can pass files when the policy offers `files`, the controller asks for it and the person at the
  host ticks it. The controller sends files to the host; the person at the host can send a file from the
  banner, and the controller chooses whether to save it. Nobody can pull a file from the other computer
  (`contracts/control.md`).
- Received files go to a "Remvanta" folder in Downloads. A file is written under a temporary name, checked
  against its size and SHA-256, and only then named. It never replaces a file. Limits: 1 GB a file, 5 GB a
  session, two at once. A session that ends removes unfinished files.
- New audit event `session.file` with the direction and the size, never the name or the contents.
- The Mac app asks for the Downloads folder the first time a file arrives (macOS shows that prompt itself).
- Tested with unit tests of the transfer rules (bad names, wrong sizes, wrong order, wrong checksum, cancel,
  the two-at-once limit) and the core end-to-end test: a 3 MB file to the host twice, a file from the host
  that the controller accepts, the audit log, and a host that takes no files. Not tested: a file near 1 GB,
  a slow or relayed connection, a transfer that breaks half way on a real network. The Mac app builds with
  its buttons but was not driven. The Linux and Windows app code was written while Docker was unavailable
  and was compiled only later (see the top entry).

**Phase 4, second part: clipboard text.**

- A session can pass clipboard text between the two computers when the policy offers `clipboard`, the
  controller asks for it and the person at the host ticks it. Text only, at most 64 KB, and only when the
  person at the controller chooses "send" or "get". Nothing is copied by itself and nothing is kept
  (`contracts/control.md`).
- The host tells the server about each transfer: direction and size, never the text. New audit event
  `session.clipboard`, new signaling message `session.activity`.
- The core uses the `arboard` crate (MIT or Apache-2.0) for the system clipboard.
- Tested with the server tests and the core end-to-end test, where a file stands in for each clipboard: text
  goes both ways, 70,000 bytes are refused, an empty clipboard gives nothing, a session without the capability
  cannot pass anything, and the audit log has both transfers. The real system clipboard was not tested on
  any system. The Mac app builds with its new menu but was not driven. The Linux and Windows app code for it
  was written while Docker was unavailable and was compiled only later (see the top entry).

**Phase 4, first part: unattended access.**

- A session can now start with nobody at the other computer answering, when four things all hold: the policy
  allows it, someone at that computer turned on its own switch, the person uses two-step sign-in and signed
  the app in within 7 days, and that computer has seen the asking computer before
  (`docs/adr/0008-unattended-access.md`).
- The switch is on "This Mac" / "This computer" / "This PC", off by default, and asks once more before it
  turns on. The banner says when nobody was asked. Turning the switch off ends such sessions at once.
- The console's policy editor has the "unattended" option, and the session list marks unattended sessions.
- New audit event `session.unattended`.
- Tested with the server tests and the core end-to-end test (two command-line devices through a real server
  image). In the three apps it only compiles: no app was driven through it. A case for it was added to the
  Linux app test (`scripts/e2e-linux-app.sh`) but that case has never been run.

**Phase 3: the Linux app, and a first Windows app that is not built yet.**

- The core now builds on Linux: X11 screen capture, and mouse and keyboard through XTEST. A host in a Wayland
  session is watch only for now.
- Added the Linux app (Qt 6 and QML) with the same screens as the Mac app. It is built in a container
  (`apps/linux/build.sh`).
- Added two tests: a session between macOS and Linux (`scripts/e2e-linux.sh`), and the Linux app itself on a
  virtual screen, as controller and as host (`scripts/e2e-linux-app.sh`).
- Added the Windows app (WinUI 3) and the core's Windows input code. They were written on a Mac and have never
  been built or run on Windows. Only the C# code was compiled, in a container
  (`apps/windows/scripts/check-on-linux.sh`).
- The core's C interface can now name a physical key from a Linux or Windows key number, so all apps send the
  same key names.
- Fixed while testing: the Linux app now ends its session when it is told to quit (logout, shutdown, `kill`),
  instead of waiting at its "end the session?" question.

**Phase 2: the shared core and the macOS app.**

- Added the Rust core that every desktop app will share: device key, enrollment, sign-in through the browser,
  the connection to the server, session rules, peer verification, WebRTC, screen capture and input.
- Added the macOS app (SwiftUI): add this Mac, sign in, see your devices, connect, see and control the remote
  screen, compare verification codes, answer a request with "watch only" or with control, a banner with Stop
  while someone is connected, a menu bar item, Settings and About.
- Added the control channel description (`contracts/control.md`) and the core's interface
  (`docs/core-interface.md`).
- Added an end-to-end test with two real cores and the server image, direct and through the relay
  (`scripts/e2e-core.sh`).
- Fixed while testing: a screen that does not change no longer ends the session as "permission missing"; the
  host no longer leaves screen capture unusable for other programs after a session; a connection that drops is
  reported as lost, not as "could not establish".
- Not yet: a downloadable build, updates, Windows and Linux apps, more than one display, clipboard, files,
  sound, unattended access.

**Phase 1, part D: settings, passkeys, app sign-in, backup and restore.**

- Settings can now be changed in the console and apply without a restart: organization name, session
  lengths, sign-in limits, the relay address, how long history is kept, and backups.
- Old audit entries and ended sessions are removed after the time set in Settings (one year by default).
- Risky changes (revoking a device, changing a role, changing settings, adding a passkey, allowing an app)
  ask for your code again when the last proof is older than ten minutes.
- Added passkeys: add them under Account, then sign in with no password and no code. HTTPS only.
- Added sign-in for desktop apps through the browser (authorization code with PKCE). Apps get short-lived
  access tokens and refresh tokens that work once; a reused refresh token ends that sign-in. Account lists the
  apps signed in as you.
- Added `Idempotency-Key` on calls that create something, so a repeated call does not create it twice.
- Added backups: one every day (the newest seven are kept), on demand from Settings, or with
  `docker exec remvanta remvanta backup - > file.tar`.
- Added restore: `docker exec -i remvanta remvanta restore - < file.tar`, then restart the container.
  It replaces everything on the server. A backup that cannot be loaded leaves the data as it was.
- A shorter session time in Settings now also ends sessions that were already open.
- `REMVANTA_ORGANIZATION` and `REMVANTA_RELAY_HOST` still work. They are the starting values until you save
  something else in Settings.

**Phase 1, part C: the web console.**

- Added the web console. It is built into the server and opens on port 8080: sign-in, two-step setup,
  Overview, Devices, device details, Groups and members, Sessions, Users and invitations, Policies, the audit
  log with CSV export, Settings (read only for now) and Account. Light and dark, and it works on a phone.
- Added `GET /overview` (counts and server health) and a `status` filter on `GET /devices`.
- Sessions now carry the user's display name.
- Added an end-to-end test that drives the console in a real browser against the server or the built image
  (`scripts/e2e-console.sh`), with simulated devices (`server/cmd/remvanta-sim`, a development tool that is not
  in the image).
- The console cannot start a session. That needs the desktop apps.

**Phase 1, part B: sessions, signaling and relay credentials.**

- Added sessions: a request from an enrolled app, approval by the person at the host (who can approve less
  than was asked), a signed grant for both ends, and the full state machine with its timeouts.
- Added signaling over a WebSocket at `/ws/v1`, with leases: an end that cannot renew its lease must stop.
- Added short-lived relay credentials. The smoke test sends traffic through coturn with them.
- Live sessions end at once when a device is revoked, a user is disabled or changes role, a policy changes, a
  group's members change, or an admin ends them.
- A device that is hosting a session shows as busy.
- Added test vectors for every signed message (`contracts/vectors/signed-messages.json`).
- Not yet: unattended sessions, the browser viewer, relay over TLS.

**Phase 1, part A: the server's foundation and the single container.**

- Added the API contract (`contracts/openapi.yaml`). The server's tests check every response against it.
- Added the Go server: sign-in with a password, TOTP and recovery codes, forced two-step setup for owners and
  admins, users and invitations, roles, groups, policies, device enrollment with proof of the device key,
  device sign-in and heartbeat, and the audit log with CSV export.
- Added the single image: the server, PostgreSQL 17 and coturn in one container that runs as `PUID:PGID` with
  no capabilities after startup. `docker-compose.yaml` and `.env.example` are the two files a user edits.
- The container creates its own keys. The owner's credentials can come from files
  (`REMVANTA_ADMIN_USERNAME_FILE`, `REMVANTA_ADMIN_PASSWORD_FILE`) for Docker secrets.
- Added `scripts/smoke.sh` and CI jobs for the server, the image and `govulncheck`.
- Not yet: sessions and signaling, the web console, passkeys, backup and restore.

**Phase 0: project foundations and the WebRTC proof.**

- Added decision records for scope, deployment, licensing, the WebRTC library and peer verification
  (`docs/adr/`).
- Added the peer verification design (`docs/security/peer-binding.md`).
- Added `core/proof`, a test program that captures a Mac screen with libwebrtc and shows it in a browser.
  Seen working on one Mac: H.264 and VP8, direct, and relayed through coturn over UDP and TCP.
