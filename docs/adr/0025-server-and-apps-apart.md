# 0025: The server and the apps are released apart

Date: 2026-12-30. Accepted by the owner.

## Why

Until 0.16.0 one version was for everything. A change of the server alone built, checked and published three apps as well,
and every computer updated itself for nothing. A change of one app waited for the server, and both for a free Mac at GitHub.

## Decision

- The server and the apps have versions of their own from now on. Both begin after 0.16.0. The tag says which one it is: `server-v0.17.0` or `v0.17.0`.
- The apps keep the plain tags and the place "latest" on GitHub. Every installed app looks for `latest.json` there, so a release of the server never takes that place
  (`scripts/release.sh` publishes it with `--latest=false` and looks afterwards whether the apps still find their file).
- The server says which app it offers for download: `app_version` in `/server/info`, the newest app that was out when the image was built. The app then updates itself.
  "It runs an older version" is measured with that number, not with the server's.
- What fits together is not decided by comparing the two numbers. The protocol has a number of its own, and single abilities are asked for by the app's version, as before. An app
  takes any server from 0.11.0 on.
- One changelog with "Server" and "App" in the headings. "What's new" in the app leaves out the server's.

## Consequences

- People see two numbers. The web page shows the server's, the app its own.
- A server from before this decision offers the app with its own number. That stays right: those apps are still there and update themselves.
- Linux, Windows and the Mac stay together in one release. Apart was built and tried on the same day, and the owner decided against it: they share most of their code, so a repair would mean three releases in place of one.
  It would also need a feed for each system, because `latest.json` has one version for all three, and a way over for every installed app.
