# 0026: Each system is released alone

Date: 2026-12-30. Accepted by the owner. Goes further than [0025](0025-server-and-apps-apart.md).

## Why

One release for Windows, Linux and the Mac made each wait for the others: for a free Mac at GitHub, or for the repair of a fault that only one of them had.

## Decision

- Windows, Linux and the Mac have a workflow, a full test, a tag and a release of their own: `v0.17.1-windows`. None waits for another.
- They share one row of numbers, because they share the code. A number goes up with every release of any of them, so one system can skip numbers.
- **Each installed app reads the feed of its own system:** `windows.json`, `linux.json` or `mac.json` in the release with the fixed tag `updates`. One file for all three was not possible any more: it has one version, and a
  system that is behind would be offered its own old file for ever. `updates` also holds the newest download of each system under a name without a number, for the web page and the website.
- **The way over.** Apps up to 0.16.0 know only `latest.json` in the release marked "latest". v0.17.0 comes out for all three systems, and a release of that name holds a `latest.json` made from their three feeds. It stays "latest" for good. Those apps become 0.17.0 and
  then find their own feed, also after years switched off.
- The key that signs updates stays the same one for all.
- The server knows the newest app of each system from its build (`apps` in `/server/info`) and measures "It runs an older version" with it.

## Consequences

- A fix in shared code is one number and up to three releases.
- `updates` and the "latest" release must never be deleted or replaced. `scripts/release.sh` checks after each publishing that both still answer.
- For some seconds while a feed is replaced it is not there. An app that looks then tries again later, as with any other failure.
