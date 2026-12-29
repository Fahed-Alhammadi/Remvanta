# 0012: A browser controls a computer that runs the app

Date: 2026-12-20. Status: accepted (part 3 of the browser-first design the owner approved on 2026-12-20,
`docs/superpowers/specs/2026-12-20-browser-first-design.md`). Replaces [0009](0009-browser-viewer.md).
Changed by [0021](0021-one-server-one-page.md): since 0.11.0 a browser may have files and sound too, and it is the only way to control a computer.

## Why

The owner's goal is to use his own computers from anywhere without installing anything on the computer he
sits at, and without walking to the other one. A browser that can only watch does not do that. ADR 0009 kept
the browser to watching because the page's key lives in browser storage and not in secure hardware. That
caution cost the main use of the product.

## Decision

1. **A browser may hold view, control and clipboard.** The page sends the mouse, the keyboard and the wheel on
   the same `control` channel an app uses, with the same messages and the same limits at the host
   (`contracts/control.md`). Files and sound stay with the apps for now.
2. **The host must run 0.3.0 or newer.** The server grants a browser more than `view` only when the host's
   app reports version 0.3.0 or later. With an older app the browser still watches, and the page says to
   update that computer.
3. **A browser may connect with nobody there,** under the rules of [0013](0013-unattended-trusts-the-server.md).
   The policy field `browser_unattended_allowed` stays in the API for old clients and decides nothing.
4. **The browser stays a device with its own key.** It still makes a key that cannot be read out, proves it
   to get a token, checks the server's grant, pins the host's key on first use and shows nothing before the
   host's signed offer checks out (ADR 0005). Its three labels are unchanged.
5. **Registering a browser no longer asks for a second check.** The person already signed in with their
   second step. A person keeps at most five browsers; they are listed on the Account page and removing one
   ends its session at once.
6. **Keys are always let go.** When the page loses the keyboard (another window, another field, Ctrl+Alt+Shift)
   it sends `release` and the host lets go of every key and button it holds. When the tab is closed or the
   session ends, the page closes the connection and the host lets go by itself. A browser does not always send what
   a page says while it is closed. The browser's own word that the page goes away (WebSocket code 1001) does come, but a
   reverse proxy says the same when it reads its configuration again. So after that word alone the server waits ten
   seconds for the page to go on with its session, and then ends it as an interruption: a page that is there after
   all connects again by itself where nobody has to be asked.
7. **The clipboard moves only when asked.** "Send text" puts text on that computer's clipboard. "Get its
   clipboard" fetches it and shows a Copy button. Nothing is synchronised by itself.
8. **The keyboard can always be taken back.** Control, Alt and Shift together return the keyboard to the
   page. Keys the browser keeps for itself (Ctrl+Alt+Del, Alt+Tab, the Windows key) are sent from a menu.

## Cost

- The page's key is in the browser's storage. Someone who can run code in that browser profile can use the
  session of whoever is signed in there. The strict content rules of the console (no inline script, no
  outside sources) are what stands in the way.
- A person's browser is now as strong as their desktop app. Two-step sign-in matters more than before.
- Ctrl+Alt+Del is not offered for a Windows host, which cannot inject it without a system service. That
  comes with the service in 0.4.0.
- The browser's key needs WebCrypto, so the console must be opened over HTTPS or on localhost. Over plain
  http on a home network the page says so and offers no Connect.

## Tested

`scripts/e2e-browser-control.sh`: a real Chromium against three test agents. Mouse position, keys in order,
the wheel, keys from the menu, both clipboard directions, giving the keyboard back, closing the tab, an old
app (watch only, nothing typed arrives), a technician inside and outside the group, the policy switch, and a
browser that registers again after being removed. Not tested: Safari, Firefox, a phone, a real screen with a
person's keyboard layout other than US.
