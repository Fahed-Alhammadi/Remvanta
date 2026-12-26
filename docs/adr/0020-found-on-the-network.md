# 0020: Computers on one network find each other

Date: 2026-12-26. Status: replaced on 2026-12-26 by [0021](0021-one-server-one-page.md): finding computers on the network was removed in 0.11.0.
Before that: accepted. The owner asked for it and approved the design
([`docs/superpowers/specs/2026-12-26-found-on-the-network-design.md`](../superpowers/specs/2026-12-26-found-on-the-network-design.md)).
It adds to [0018](0018-direct-connection.md). What was sent is in `contracts/direct.md`, up to 0.10.0.

## Decision

1. **A computer that takes direct connections shows itself on its network** with mDNS, the way printers do. A switch turns that off;
   it is on unless a person turns it off, also on computers that already took direct connections before this version.
2. **Being found opens nothing.** What is found is anybody's claim. The password or the stored key decides, as before.
3. **A saved computer is also called where it is found,** after its saved address failed. It must prove the stored key. The new address is
   kept only in place of a number in the network this computer is in, and only when the computer says that it has it itself: a name or a VPN's address stays.
4. **Looking does not listen on the mDNS port.** The question leaves from a port of its own and the answer comes straight back. Otherwise Windows would ask
   about its firewall on a PC that only wants to connect, and Cancel there leaves a rule that blocks. On Linux the question is also sent the usual way,
   because `ufw` lets in nothing else.
5. **The app looks only while its page Computers is open.**

## Ways turned down

- **A ready-made mDNS library** for answering: see Reviewed.
- **A broadcast of our own:** the same limits, and firewalls do not know it.
- **Through the server:** not for computers without one.
- **The systems' own programs** (Bonjour, Avahi, Windows' DNS client): three interfaces, and Avahi is not on every Linux.

## Reviewed

Fresh reviewers read it twice before the release, and what they found was fixed with tests: a false computer's "no" was believed without a proof, a
call passed on by somebody could replace a saved address, and smaller faults. The library that answered at first (`mdns-sd` 0.23.1) keeps records that others send
without a limit, so anybody on the network could have filled the computer's memory. A small answerer of our own took its place (`direct/nearby.rs`): it
remembers nothing, answers neighbours only, and at most 30 times a second. No outside security review has been done.

## What is given up

- Everyone on the network sees the computer's name, system, address and an id that stays the same, so a laptop can be recognised on another network.
  Anyone who called its port could learn the id before. The switch is for those who mind.
- A VPN is known by the name of its interface. One with an unusual name also gets to see the computer.
- It stays inside one network: not over a VPN, a guest network or between VLANs. IPv4 only.
- Someone on the network can show false computers, or hide a true one. They get no password out of it, and an address that is typed still works.
