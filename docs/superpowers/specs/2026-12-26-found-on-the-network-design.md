# Found on your network: computers that find each other by themselves

Date: 2026-12-26. Status: approach and design approved by the owner in the conversation of 2026-12-26 ("Yes, go ahead").
The points marked "Claude's call" were settled while writing this down; he can change any of them.

## What it is for

Direct connections (ADR 0018) need the far computer's address, typed once. The owner wants a Mac and a Windows PC on one network to find
each other, so that he only types the password. It was "a later step" in the design of 2026-12-22.

## What a person sees

**Near computer, page Computers, new part "Found on your network"**

```
 Found on your network
 Office PC       Windows · 192.168.1.20    [Connect]
 Living room     Mac · 192.168.1.31        [Connect]
```

- Connect asks for that computer's password, as for a typed address. After that it is in the list above and is not shown here any more.
- Nothing found: one line that says what to check. Typing an address stays, for VPNs and other networks.

**Far computer, page This computer, part "Direct connections"**: a switch "Let others on this network find it", on by default, shown
while direct connections are on.

**A saved computer with a new address** (the router gave it another one): Connect works all the same, and the new address is kept.

## Rules

1. A computer shows itself only while direct connections are on, a password is set and the port is open.
2. Being found gives nothing. The password (OPAQUE) or the stored key decides, as before. What is found is a claim by anybody on the
   network and is treated so: cleaned, limited in number and length, own-network addresses only.
3. Told to the network: a name, the system (macOS, Windows, Linux), the direct id and the port. Not: whether a server is used, the version, who is signed in.
   The id is already told to anyone who calls the port. It is the same on every network, so it can be recognised; the switch turns that off.
4. Where the system service shares the PC, the service shows it, also at the sign-in screen. The switch then needs an administrator, like the others.
5. The app looks only while its Computers page is open (Claude's call: no traffic and no question by macOS before it is of use).
6. A version that is being tried (ADR 0019) neither looks nor shows itself.

## Ways considered

| Way | For | Against |
|---|---|---|
| **mDNS / DNS-SD (chosen)** | The standard way of printers and AirPlay; networks and firewalls know it | Stays inside one network |
| A broadcast of our own | A little less code | Same limits, and firewalls do not know it |
| Through the server | Works across networks | Not for computers without a server, which is what this is for |

How, in particular (Claude's calls):
- **Showing itself:** a small answerer of our own (first the crate `mdns-sd`, replaced after a review, see ADR 0020), service `_remvanta._tcp.local.`. It answers beside the system's own mDNS program.
- **Looking:** our own one-shot questions (RFC 6762, 5.1 and 6.7) from a port of their own, repeated every few seconds. The usual way, listening on UDP
  5353, makes Windows ask the person about its firewall on a PC that only wants to connect, and a Cancel there leaves a rule that blocks. Answers
  to such a question come straight back and need no rule. On Linux the question also goes out from 5353, because `ufw` lets only those answers in.
- **A new address:** the saved one is always called first. Only when that fails is the found one tried, and it counts only when the stored key is proven.
  It replaces the saved one only when that was a number in the network this computer is in now: a name or a VPN's address stays.

## Not part of it

Finding over a VPN, a guest network or between VLANs; the web browser as near computer; showing which computers are on in the main list.
A computer on the person's server can be in both parts until it was reached directly once: only then is it proven to be the same.

It has failed if: a computer shows itself with the switch off; something found gets the app to trust, save or overwrite without a proof; or
opening the page makes Windows ask about its firewall.
