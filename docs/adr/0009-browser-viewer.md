# 0009: The browser viewer is a view-only device with its own key

Date: 2026-12-19. Status: replaced on 2026-12-20 by [0012](0012-browser-controls.md). Since 0.3.0 a browser
may control, use the clipboard and connect with nobody there. Points 1, 2 and 5 below still describe how the
browser's key works; points 3, 4 and 6 no longer hold.

## Decision

A person can watch a device from the web console, without installing the app. The page that does it is
treated as a device of a fourth kind, `browser`:

1. **It has its own key.** The browser makes an ECDSA P-256 key with WebCrypto, marked as not extractable, and
   keeps it in IndexedDB. Page code can use the key but cannot read it out. Registering the public half needs
   a fresh two-step proof (`POST /viewer/devices`).
2. **It goes through the same signed exchange as an app.** It proves its key to get a device token, checks the
   server's grant, pins the host's key on first use, and accepts the host's offer only when it is signed by
   that key over this session, both nonces and the host's own certificate (ADR 0005). Nothing is shown before
   that. The label is the same three states, starting at "Encrypted · Not yet verified".
3. **It only watches.** A browser may ask for `view` and nothing else. The server refuses anything more
   (`BROWSER_VIEW_ONLY`), and the host refuses a grant for a browser that holds more than `view`.
4. **Somebody at the host is always asked.** A browser never connects unattended. The server refuses it and
   so does the host. The policy field `browser_unattended_allowed` stays unused.
5. **It belongs to one person.** A browser's registration works only with the cookie of the person who made
   it. A person keeps at most five; a sixth retires the oldest. They are listed on the Account page and can be
   removed there, which ends an open session at once.
6. **The person at the host is told.** The question says the request comes from a web browser, with the
   browser's name, and that a browser can only watch.

A browser device has no group, never appears in device lists, cannot be a host and sends no heartbeat.

Because a page cannot set a header on a WebSocket, the browser sends its device token as a subprotocol
(`remvanta.v1` and `bearer.<token>`). The server accepts that form on `/ws/v1` only.

## Why

- A viewer without a key would have to trust the server for the host's identity. Then a broken or dishonest
  server could put itself in the middle. With a key and the signed exchange, the browser has the same
  protection as an app.
- A browser is the weakest place a key can live in this system. Anything that can run script on the console's
  origin could use the key while the page is open (it still could not copy it). So what a browser may do is
  kept small: watching, with a person at the host saying yes each time. Control, clipboard and files stay in
  the apps, where the key can sit in secure hardware.
- Keeping the rules in two places (server and host) means one mistake does not open the door.

## What this does not cover

- Clearing the browser's site data removes the key and the pins. The next visit registers again and starts
  at "not yet verified".
- The key is software only. Device pages say so (`key_protection: software`).
- The host learns that its peer is a browser from the server. A dishonest server could hide that, but it
  still could not grant a browser's key more than the host's person approved.
- The console's content policy (`default-src 'self'`) has to let the page open the WebSocket and play the
  stream. Chromium does. Safari and Firefox were not tested.

## Tested

Server tests for every rule above. The signed messages in TypeScript are checked against the same vectors as
Go and Rust (`contracts/vectors/signed-messages.json`). The console end-to-end test watches a real Remvanta
agent from headless Chromium on the same Mac (VP8, direct route, a drawn test picture), compares the code,
asks again, and removes the browser while it is connected. Not tested: Safari, Firefox, a phone, a relay, a
second machine, H.264 in the browser, long sessions, a real screen.
