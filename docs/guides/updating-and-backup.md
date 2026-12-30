# Updating, backup and restore

How the server and the apps get a new version, how to keep your data safe, and how to go back.

## Updating

After 0.16.0 the server and the app of each system have versions of their own: a new server needs no new app, and the other way round, unless the changelog says so. Your computers can show different numbers, and each is the newest for its system.

When both are new, update the server first, then the apps. A computer that installs updates by itself may be earlier than you: that is no harm, it stays connected to
the older server. Only adding a computer anew needs a server of at least 0.11.0, and a session through port 443 alone needs 0.14.0 on both.

**Server:**

```bash
docker compose pull
```

```bash
docker compose up -d
```

Read [the changelog](../../CHANGELOG.md) first: an entry says "Before you update" when you have to do something. Before the server changes its
database it makes a [backup](#backup) by itself. When that fails, it does not start and has changed nothing; `docker logs remvanta` says why.

**Desktop app:** it looks for a new version once a day, downloads it in the background and checks its
signature. Then:

- At a computer someone sits at, it offers "Restart to update" and waits. It does not restart by itself.
- A computer that may be used when nobody is here installs the version by itself, when nobody is connected
  or asking, and starts again. A window that was not open stays closed. Otherwise such a computer would never update. Settings has
  the switch "Install updates without asking"; it follows "Allow access to this computer" until you change it.
- On a PC with the service, the service updates itself: it looks when it starts and every ten minutes (every six hours before 0.13.0), and installs a new version when nobody is
  connected. The app follows once the service runs the new version.
  ([ADR 0015](../adr/0015-updates-installed-with-nobody-asked.md)).

**Every new version is tried first.** Before anything is replaced, the app starts the new version next to the one you
have, on a copy of what it saved. It is installed only when it runs and reaches what worked before: your server. Nobody can connect to the computer meanwhile, normally for less than a minute. The
Windows and Linux service does the same.

A version that does not work is not installed, and the computer stays reachable with the version it has. It is tried
again by itself twice, on other days, and then waits for a newer version. For the app, Settings says so and has the button
"Try it again", and "Show log file" says why it did not work. For the service, its log says why ([ADR 0019](../adr/0019-try-before-install.md)).

Settings also has the switch **Update automatically**, and "Check for updates" always works. The switch is for the app only: **the service on a
Windows or Linux PC goes on updating itself when it is off.** A copy that cannot
replace itself (not an AppImage, not installed with the installer, a Mac app that only an administrator may replace)
only links to the release page. A fault that shows only later is not seen by the trial: see [Going back](#going-back).

## Backup

A backup is one `.tar` file with the database and the server's keys. Without the keys a backup cannot read the
stored two-step secrets, so they travel together. **Keep the file as safe as a password.**

The server makes one every day and keeps the newest seven, in the `backups` folder of the data volume. Both
numbers are in Settings, where an owner can also make one at any time. Before an update of the database it makes one more, `remvanta-update-DATE-TIME.tar`, and keeps the newest three of
that kind. Owners and admins can delete backups in the same place, one or several at once, for good. The files sit on the same disk as the
data, so they do not protect against losing the disk. Copy one out regularly:

```bash
docker exec remvanta remvanta backup - > remvanta-backup.tar
```

To restore, on the same server or on a new one that is already running:

```bash
docker exec -i remvanta remvanta restore - < remvanta-backup.tar
```

```bash
docker restart remvanta
```

The first command only checks the file and sets it aside. The restart applies it: **everything on that server
is replaced by the backup**, including users, devices and settings. If the backup cannot be loaded, the server
starts with the data it had and the log says why. A backup from a newer Remvanta is refused; update the server
first.

The database and the keys are replaced together. If the container stops in the middle of that, the next start
finishes it, and the server does not start in between. The old database is kept until the server has started
on the restored data; if it does not start, the next start puts the old data back. The keys that were replaced
stay in the data volume in a `secrets.before-restore-…` folder. Remove it when you no longer need it.

People who signed in after the backup was made have to sign in again. Computers added after the backup have to be
added again.

**Backups made before 0.11.0** still hold the stored sign-ins of computers that were reached by RDP or VNC, if you had any. So does the one the server
makes right before it updates to 0.11.0. Delete those you no longer need, and change the passwords if a file left your server.

## Going back

**First open port 3478 again, if you closed it or never opened it.** Before 0.14.0 no session can go through the server, so the older server or app needs 3478 (UDP and TCP), also at home. This counts
when you go back with the server, and when you go back with the app on one computer only. [How to open it](install.md#when-port-3478-helps), in `docker-compose.yaml` and, for use from outside, in your router.

**A computer without the service:** turn off **Update automatically** in Settings first, or it updates again. Then install the older release from the
[release page](https://github.com/Fahed-Alhammadi/Remvanta/releases) by hand. The computer stays added. What 0.11.0 removed, such as the password for direct
connections, does not come back.

**A PC with the service:** there is no tested way back. An older installer replaces only the app, not the service that shares the PC, and the service
updates itself whatever the switch in Settings says. When a new version makes trouble there, please
[report it](https://github.com/Fahed-Alhammadi/Remvanta/issues) and wait for the next one, which the service installs by itself.

**The server:** you need the older image and the backup from before the update. In `docker-compose.yaml` write the older version in place of `latest`, for
example `ghcr.io/fahed-alhammadi/remvanta:0.10.0`, and run `docker compose up -d`. Find the backup:

```bash
docker exec --user YOUR_PUID remvanta ls /data/backups
```

`YOUR_PUID` is the number of `PUID` in your `.env`. Restore the newest file whose name starts with `remvanta-update-`:

```bash
docker exec remvanta remvanta restore /data/backups/NAME_OF_THE_FILE
```

```bash
docker restart remvanta
```

What happened after that backup is lost: computers added since have to be added again. Choose **Remove this computer** in Settings on each of
them, or close Remvanta there, before you go on: the older server counts their refused tries, and several of them can keep the other
computers at the same address from signing in.

## If you lost the password

Changing the password in `.env` does nothing once the owner exists. On the server's machine, run:

```bash
docker exec remvanta remvanta reset-owner
```

It prints a link that works once, within 15 minutes. With several owners, write the username behind the command. Nothing changes until you use the link.
Then you choose a new password. That signs you out everywhere, ends your sessions, and removes your passkeys, authenticator and recovery codes. You
set up a new second step next. Your computers stay added.

Somebody else lost the password? An owner or admin makes a [new password link](email-and-account.md#other-people) for them.
