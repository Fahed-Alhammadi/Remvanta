# 0008: Unattended access needs three separate yeses

Date: 2026-12-19. Status: accepted (made while building Phase 4; the owner reviewed and accepted it on 2026-12-19).
**Changed on 2026-12-20 by [0013](0013-unattended-trusts-the-server.md):** rule 4 below (a controller the host
has met before) is gone since 0.3.0, and a browser may connect unattended. The rest stands.

## Decision

A session that nobody at the host answers starts only when all of these hold:

1. **The policy allows it.** An owner or admin turns on "unattended" for the policy of the host's group.
2. **The host allows it.** Someone at that computer turns on its own switch, in the app, after a confirmation.
   The switch is stored on that computer. The server only hears about it. Nobody can turn it on from the
   console.
3. **The person proved who they are.** They use two-step sign-in, and the desktop app they ask from was signed
   in within the last 7 days. (Signing an app in needs a fresh two-step proof in the browser.)
4. **The host has seen that controller before.** The host accepts an unattended session only from a device
   that proved its key in an earlier session, to this computer as the host, that a person here approved. A
   key that was only seen, or a device this computer once connected out to, does not count.

The host also holds every attended session to what its person approved: the grant must name the controller
device they were shown and no capability they did not tick. A grant that says more is refused.

Rules 2 and 4 are checked by the host itself, again, whatever the server says. The host decides whether a
session is attended from its own memory ("did the person here press Allow for this session?"), not from a
field in a server message.

The banner with Stop is shown on the host as in any session, and says that nobody was asked. Turning the
host's switch off ends unattended sessions at once and is reported to the server within a second.

The audit log has its own event, `session.unattended`. A refused request is logged as a denied
`session.requested` with the reason.

## Why

- A remote desktop tool that a server admin can silently point at any computer is spyware waiting to happen.
  The person at the computer must be the one who opens that door.
- If the server were tricked or taken over, it could claim "the host allowed it". So the host does not take
  the server's word: it checks its own switch and its own list of known devices.
- Rule 4 means a stolen account alone is not enough. The attacker also needs a computer that was already let
  in once, with someone watching.
- Seven days for an app sign-in is a balance: a desktop app cannot show a two-step prompt itself, and asking
  for a browser round trip on every connection would make the feature useless for its purpose.

## Cost

- The first connection to a computer can never be unattended. Someone has to be there once.
- After 7 days the person signs the app in again.
- A host that forgets its pinned keys (removed and added again) starts over.

## Not decided here

- Unattended access from a browser viewer. The policy field exists (`browser_unattended_allowed`), nothing
  uses it, and the console does not show it.
- Starting at system boot, before anyone logs in. Today the app must be running in a logged-in session.
