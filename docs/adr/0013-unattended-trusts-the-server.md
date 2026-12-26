# 0013: With nobody there, the host trusts its server's signed word about who is asking

Date: 2026-12-20. Status: accepted. The owner asked for it in his own words on 2026-12-20: many computers of
his own, mostly at home; he will not walk to one to accept; a computer is added once and put in a group, and
everyone in that group uses it. Replaces rule 4 of [0008](0008-unattended-access.md) (a known controller) and
its "three separate yeses" title.

Changed by [0021](0021-one-server-one-page.md): since 0.11.0 there is no pasted line (rule 2). A computer asks, and is accepted on the web page.
The box "It can be reached when nobody is here" is ticked on the computer, and accepting cannot turn it on.

## Decision

A session that nobody at the host answers starts when all of these hold:

1. **The policy allows it.** "Unattended access" is on in the policy of the computer's group. A new server's
   first policy has it on.
2. **The host's own switch is on.** It is stored on that computer. Adding a computer with the one pasted line
   turns it on, and the page that asks for the line says so with a ticked box (Mac) or in its text. It can be
   turned off on that computer at any time, which ends such sessions at once. Nobody can turn it on from the
   console.
3. **The person is in the computer's group** with the rights they ask for, and uses two-step sign-in.
4. **The server signs who the person is.** With the grant the server sends a statement, signed with its key
   (label `remvanta/user/v1`): this session, this user, and when that user last passed their second step.
   The host checks the signature against the server key it pinned when it was added, checks that the
   statement is for this session, and refuses a second step older than 7 days.

The host no longer asks whether it has met the controller device before. A first connection can be
unattended. A browser can connect this way too ([0012](0012-browser-controls.md)).

When a request leaves `unattended` out, the server chooses: unattended when rules 1 to 3 hold and the host
runs 0.3.0 or newer, otherwise someone there is asked. A policy with the switch off makes every session of
that group an asked one.

Everything else of 0008 stays: the banner with Stop on the host, the audit event `session.unattended`, the
host holding an attended session to what its person approved.

## What is given up

Said plainly, because it is the price of the feature:

- **Who the user is, and whether they may use a computer, now comes from the server.** Before, a host let in
  only a device it had met once with a person watching. Now it lets in whoever its server vouches for.
- **Someone who takes over the server can control every computer whose switch is on.** They hold the key
  that signs the statements.
- **Someone who takes over one person's sign-in, with their second step, can control every computer of that
  person's groups whose switch is on.** No earlier visit is needed.

What still holds: the screen and the keys travel between the two computers, not through the server; a host
shows its banner; the switch on the host is the host's own; a host added before 0.3.0 keeps its switch as it was (one that was
on now lets in everyone in its group, not only controllers it had met); the audit log on the server names every such session.

## Why accept that

The other design asked for a person at the far computer at least once for each controller, and again after
any reinstall. For one owner with many computers of his own, that is the trip the product exists to remove.
His server is his own machine. Protecting it (HTTPS, two-step sign-in for everyone, updates, backups) is the
same work that protects everything else on it.

## Cost and care

- Run the server only where you trust the people who can reach its files.
- Give two-step sign-in to everyone. The server refuses an unattended session without it.
- Keep the switch off on a computer that other people use, or put it in a group whose policy has unattended
  off. Then someone there is asked each time.
- A 0.3.0 host with a server from before 0.3.0 gets no statement and refuses unattended sessions. Update the
  server first.

## Tested

`core/crates/engine/src/grant.rs` (a lying server that holds the signing key: wrong session, wrong user, an
old second step, a missing statement), the server suite, `scripts/e2e-core.sh` (a controller the host never
met connects with nobody there; the host comes back after the server was away) and
`scripts/e2e-browser-control.sh`. No outside security review has been done.
