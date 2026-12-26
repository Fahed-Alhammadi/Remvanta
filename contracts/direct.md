# Two apps without a server

How one Remvanta app reaches another by its address. The design is in
`docs/superpowers/specs/2026-12-22-direct-connection-design.md`. The far computer is the **host**, the near one
the **caller**. The code is `core/crates/engine/src/direct/`.

## Being found

While a host listens, has a password and its owner did not turn it off, it answers mDNS questions (RFC 6762, 6763) for
`_remvanta._tcp.local.` on the private and link-local IPv4 networks it is on, and not over an interface whose name says that it is a VPN's. The instance is its device id, the port is in
the SRV record, and the TXT record holds:

| Key | Holds |
|---|---|
| `v` | `1` |
| `id` | the host's device id, as in `host_proof` |
| `name` | the computer's name |
| `platform` | `macos`, `windows` or `linux` |

- All of it is a claim by anybody on the network. A caller cleans the name, takes only addresses of its own network, and trusts nothing before the proof below.
- A caller asks from a port of its own (RFC 6762, 5.1), so that the answer comes straight back to it.
- A caller with a stored key may call a host where it is found when its stored address fails. The proof with that key is the same.

## The connection

TCP, port 47820 unless the host's owner chose another. Both ends refuse addresses that are not on their own
network: private, link-local and unique local ones count, and 100.64.0.0/10 only over a VPN interface.

1. The caller sends a header: the four bytes `RMVD` and one byte, the version (1). The host answers with its own
   header. When the versions differ, the host closes after its header, and the caller says which side is older.
2. Then frames: a 2-byte big-endian length and that many bytes.
3. The first two frames are the handshake `Noise_NN_25519_ChaChaPoly_SHA512`, with the header as its prologue. It encrypts, and proves
   nobody's identity. Its hash (64 bytes) names this one connection.
4. Every later frame is one encrypted message, JSON with the field `t`. A frame is at most 65535 bytes.

## The proof

| Order | From | `t` | Holds |
|---|---|---|---|
| 1 | host | `host_proof` | `device_id`, `public_key`, `signature` over *host*, and `replaced` when its key took another's place |
| 2a | caller that knows the host | `caller_proof` | see below; sent only when the host's key is the stored one |
| 2b | caller with the password | `login1`, answered by `login2`, then `login3` | OPAQUE messages |
| 3b | the same caller | `caller_proof` | after `login3`, in the same go |
| 4 | host | `welcome` | `session_id`, `name`, `platform`, `key_protection`, `capabilities`, `expires_at`, `system` (what it runs, in the words a server is told; the menu of keys follows it), `on_server` when it is on a server, and `at`, its own address that this connection came in at |

`caller_proof` holds `device_id`, `public_key`, `signature` over *caller*, `name`, `platform`, `key_protection` and the
`capabilities` asked for.

- The signed bytes are length-prefixed fields, as in `docs/security/peer-binding.md`, with the label
  `remvanta/direct/v1`: *host* is `host`, the hash, the host's id; *caller* is `caller`, the hash, the caller's id, the host's id;
  *replaced* is `replaced`, the host's id, the new public key, signed with the old key. Vectors:
  `contracts/vectors/direct-messages.json`.
- `on_server` holds `device_id`, the id the host's server gave it, and `signature`, made with the key that server knows over
  *server*: `server`, the hash, the host's id here, `device_id`. The caller keeps both with the hash, in place of what an earlier
  `welcome` said, also when this one says nothing. It counts only while the signature fits the public key the caller's own server
  lists for that id; then the two entries are one computer. It opens nothing: who may connect does not depend on it. Older
  versions leave it out or ignore it.
- A caller takes nothing for the host's word that comes before `host_proof`, also not `refused`.
- `at` shows whether something in between passes the connection on. A caller that called where the host was found, not where a person said, keeps that
  address only when it is the same as `at`.
- OPAQUE uses Ristretto255, triple Diffie-Hellman with SHA-512, and Argon2id. Its context is the hash of the connection,
  so a password proof cannot be passed on to another one. The password never travels.
- A caller that finds another key than the stored one stops there, unless `replaced` is signed by the stored key and names the new one.
- After a proof by password each side stores the other's key. An id that is already stored with another key is refused:
  the host answers `broken`, the caller treats it as another computer.
- A password proof counts only while that password is still set when the host lets the caller in.

A host may answer with `refused` (`code`, `wait` in seconds) in place of any message after its proof:

| `code` | Meaning |
|---|---|
| `wrong_password` | the password proof failed |
| `too_many` | too many wrong passwords; `wait` says how long |
| `not_known` | this caller is not, or no longer, on the host's list with this key |
| `busy` | somebody else is connected; said only to a caller that proved itself |

Limits: 10 seconds to prove; 8 callers unproven at once, 2 from one address, 4 more places for addresses a known caller used before; 5
wrong passwords from an address in 15 minutes; 30 in an hour from all addresses, then passwords rest for 15 minutes. An attempt
that does not finish is a wrong one.

## The session

After `welcome` both sides send only `signal`: an envelope as on the server's WebSocket, for this one session, with one of the types
`rtc.hello`, `rtc.offer`, `rtc.answer`, `rtc.ice`, `lease.renew` and `session.end`. Anything else is dropped. The peer binding is the one of
`docs/security/peer-binding.md`, with policy revision 0. There are no STUN or TURN servers. `lease.renew` is sent every 5 seconds; a side
that got none for 30 seconds ends the session.
