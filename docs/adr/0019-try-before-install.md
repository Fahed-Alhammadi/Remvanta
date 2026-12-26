# 0019: A new version is tried on the computer before it is installed

Date: 2026-12-24. Status: accepted by the owner on 2026-12-24. It completes [0015](0015-updates-installed-with-nobody-asked.md),
[0016](0016-system-service-on-windows.md) and [0017](0017-system-service-on-linux.md), which left open what
happens when a new version does not work.

Changed by [0021](0021-one-server-one-page.md): since 0.11.0 there are no direct connections, so only the server counts in points 2 and 4. For the trial
of versions 0.8 to 0.10 the new version goes on writing `listening`, equal to `online`.

## Why

A computer nobody sits at installs updates by itself. A version that cannot start there, or cannot reach its
server, would put the computer out of reach until a person walks to it. A version that does not start cannot
repair itself, so something of the old one has to decide.

## Decision

The installed version starts the new one **next to itself**, as its child, on a copy of what the computer saved,
and installs it only when it has shown that it works there. Nothing is put back, because nothing was replaced.

1. Nobody may be connected. The download's signature was checked before.
2. What works now is asked of the new version, and no more: connected to the server, the port for direct
   connections open. A computer that just started gets two minutes to connect first. A computer that is offline
   asks only that the new version runs, so a release that repairs a connection gets in.
3. The app is started with `trial <folder>`, the service with `service-trial`, which takes no argument: a program
   root or the system runs is told nothing by a caller. Everything starts as always, but the app has no window,
   no tray and no start-up entry, and the service is not known to the system.
4. The trial works on copies of the computer's identity and its direct connections. The person's sign-in is not
   copied. It takes no sessions, its port is open to this computer only, and it can sign with a key in secure
   hardware but not make or remove one.
5. It has three minutes to run and then 90 seconds until everything of rule 2 works, and that must hold for 20
   seconds. The computer cannot be reached meanwhile, normally for less than a minute.
6. A version that failed is tried again by itself twice, at least 20 hours apart. Then it waits for a newer one. The
   try is written down before it begins, so one that a power cut ended counts. "Try it again" in Settings always
   works for the app; the service has no such button.
7. On Linux the service needs an X11 screen for its helper. A PC that had one in the last two weeks waits for it, so that
   no version goes in whose helper has never run. A port that another program holds is not the new version's fault.
8. The trial ends when the version that started it ends, and after five minutes in any case.

The install step itself got safer with it. On Windows the new program replaces the old file in one step, and an
installer that cannot go on starts the app that is there. The Linux service exchanges two folders in one step. A
Mac whose app cannot be replaced without an administrator is told to download, and never waits for a password.

## Other ways

- **Install, watch and go back.** It would see faults for as long as it watches. It needs a second program that
  outlives the app, a second registration at sign-in on three systems, a second system service, and a way to put
  saved data back. Each of these can fail on its own.
- **Systemd's and Windows' own restarts.** They see a program end. They cannot see that a computer is out of reach.

## What later versions must keep

The words `trial` and `service-trial`, the folder, and the fields of `works.json`: an older version starts them and
reads them. A version that no longer knew them would never get in.

## What it does not catch

A fault that comes later, or only from the final place. Black pictures. A window that does not open. A power cut in
the instant of the replacement. An update made from a version before this one.
