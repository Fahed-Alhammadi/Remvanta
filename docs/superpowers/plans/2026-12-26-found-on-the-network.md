# Found on your network: implementation plan

Executed task by task in one session, then read by fresh reviewers.

**Goal:** computers with direct connections on find each other, and a saved computer is still reached after its address changed.
**Spec:** [`2026-12-26-found-on-the-network-design.md`](../specs/2026-12-26-found-on-the-network-design.md)
**New crates:** `mdns-sd` 0.23.1 (showing), `simple-dns` 0.13.1 (reading answers).

## Constraints

- Service `_remvanta._tcp.local.`; TXT `v=1`, `id`, `name`, `platform`. Instance and host name are made from the id, so two computers with one name do not clash.
- IPv4 interfaces of the own network only; no loopback, no VPN interface.
- No listening on UDP 5353 only to look, except on Linux (bound to the group's address, so nobody else's answers are taken).
- State files only gain fields, with defaults: `discoverable` is true in books and hand-overs written before.

## Review focus (each has a test)

1. A stranger answers with a saved computer's id: the saved address is still called first, and the stranger's is never kept.
2. Damaged, huge, endless or misleading answers: ignored, names cleaned, at most 64 kept.
3. A computer with two network cards is listed once; this computer never.
4. A saved name or VPN address is not overwritten by one found at home.
5. The switch, the password or the port goes away: the computer stops showing itself at once.

## Tasks

- [ ] **1. Core, `direct/nearby.rs`:** `Card { device_id, name, platform, port }`, `Shown::start(Card) -> Result<Shown>`, `Shown::alive()`;
  `question(id: u16) -> Vec<u8>`, `answer(packet, from: IpAddr, id: Option<u16>) -> Vec<Nearby>`, `look(tell)`; `Nearby { device_id, name, platform, address }`;
  `List` (keeps, forgets after 15 s, once each). `address::neighbour()`.
- [ ] **2. Core, engine:** commands `direct_search` (looks for the next 30 s; sent again while wanted) and `direct_discoverable { enabled }`; event `direct_found { items, problem }`;
  `discoverable` in `direct`; other addresses tried in `direct_call`; `Door::keep` takes a new address by the rule in the spec.
- [ ] **3. Agent `find [NAME]`; `scripts/e2e-direct.sh`:** found, connected by password from what was found, hidden with the switch, found again after an address change, not found with `ufw`-like rules (Linux).
- [ ] **4. App:** "Found on your network" on Computers, the switch on This computer, `direct_found` in `core.ts`.
- [ ] **5. Service:** `direct_discoverable` in `wish()`, `discoverable` in `DirectStatus`. `Info.plist`: `NSBonjourServices`, text of the question.
- [ ] **6. Real machines:** Windows (also: no firewall question when only looking), Mac, Linux, in both directions.
- [ ] **7. Documents:** ADR 0020, contract, core-interface, features, tested, README, website, changelog, guides. Fresh review, fixes.
