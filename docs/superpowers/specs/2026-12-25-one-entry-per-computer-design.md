# One entry for each computer

Date: 2026-12-25. Status: approved by the owner in conversation ("Build it"). It adds to
[ADR 0018](../../adr/0018-direct-connection.md).

## Why

A computer that is on the person's server and is also reached by its address was listed twice: it has one identity on the
server and another for direct connections, on purpose, and nothing told the app that they are one computer.

## Goals

- The page Computers shows each computer once, with one Connect button.
- The two identities are joined only on proof, never by name or address.
- A server's rules are not gone around: when the server refuses, the address is not tried.

## Not goals

- Joining them before the two computers met directly once with this version. Until then both entries stay.
- Any change to who may connect, to the password, or to what the server knows. It is not told of direct connections.

## Ways considered

1. **By name or address.** No protocol change, but two computers can share a name, and another computer could take a name.
2. **The server hands out the direct ids.** Every computer would tell its server its direct id. It joins entries without a
   meeting, but it makes the server part of direct connections, which ADR 0018 turned down.
3. **The computer proves it when it is reached directly.** Chosen. Works with every server version, and the server learns nothing.

## The proof

- `welcome` gets one optional field, `on_server`: `device_id` (the id the server gave it) and `signature`, made with the key the
  server knows, over the fields `server`, the hash of this connection, the host's direct id, the server's id for it.
  It is sent only to a caller that has proved itself, and only by a host that is on a server.
- The caller keeps the id, the hash and the signature with the saved computer. It replaces what was kept at every
  meeting, also with nothing: a computer that left its server says so by saying nothing.
- They count as one computer only while the signature fits the public key in the list the person's server gives now. No list
  (signed out, never loaded): not joined. Another key in the list: not joined any more.
- The hash and the direct id are inside the signature, so a computer cannot pass on what another one signed for it.
- Older versions leave the field out or ignore it.

## The page

- One list: the server's computers first, each with its address when joined, then those known by address only.
- Connect and View only go through the server when it answers and lists the computer as anything but offline. They use the
  address when the server cannot be reached, nobody is signed in, or the computer is offline there.
- Every other answer of the server ("needs a permission", "needs a newer app", a refusal) stands.
- Where the system service took over from the app, the server says so (`handover_from`), and the entry stays joined.
- Two saved entries proven to be one computer (it was set up again): the newer one is used; removing removes both.
- Remove this address takes away the address only. Removed from the server: the by-address entry stays.

## Left to the builder

Names of the types, where the check lives in the core, the exact texts.

## Plan

1. Protocol crate: the signed message, a new entry in the vectors (the others stay as they are), tests in Rust and Go.
2. Engine: `on_server` in `welcome`, kept in the book, checked against the last list; tests with a lying host.
3. App: the joined list and the choice of the way, as plain functions with tests; then the page.
4. A fresh security review. End-to-end: an app and a computer that are on one server and also meet by address.
5. Contract, core interface, ADR 0018, features, tested, changelog.
