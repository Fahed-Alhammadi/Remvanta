# Updating, backup and restore

How the server and the apps get a new version, and how to keep your data safe.

## Updating

**Server:**

```bash
docker compose pull
```

```bash
docker compose up -d
```

Read [the changelog](../../CHANGELOG.md) first: an entry says "Before you update" when you have to do something.

**Desktop app:** it looks for a new version once a day, downloads it in the background and checks its
signature. Then:

- At a computer someone sits at, it offers "Restart to update" and waits. It does not restart by itself.
- A computer that may be used when nobody is here installs the version by itself, when nobody is connected
  or asking, and starts again. A window that was not open stays closed. Otherwise such a computer would never update. Settings has
  the switch "Install updates without asking"; it follows "connect when nobody is here" until you change it.
  ([ADR 0015](../adr/0015-updates-installed-with-nobody-asked.md)).

**Every new version is tried first.** Before anything is replaced, the app starts the new version next to the one you
have, on a copy of what it saved. It is installed only when it runs and reaches what worked before: your server, and
direct connections if you use them. Nobody can connect to the computer meanwhile, normally for less than a minute. The
Windows and Linux service does the same.

A version that does not work is not installed, and the computer stays reachable with the version it has. It is tried
again by itself twice, on other days, and then waits for a newer version. For the app, Settings says so and has the button
"Try it again", and "Show log file" says why it did not work. For the service, the page "This computer" says so ([ADR 0019](../adr/0019-try-before-install.md)).

Settings also has a switch for automatic updates, and "Check for updates" always works. A copy that cannot
replace itself (not an AppImage, not installed with the installer, a Mac app that only an administrator may replace)
only links to the release page. A fault that shows only later is not seen by the trial: then install the older release by
hand.

## Backup

A backup is one `.tar` file with the database and the server's keys. Without the keys a backup cannot read the
stored two-step secrets, so they travel together. **Keep the file as safe as a password.**

The server makes one every day and keeps the newest seven, in the `backups` folder of the data volume. Both
numbers are in Settings, where an owner can also make one at any time. Those files sit on the same disk as the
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
