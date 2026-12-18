# Phase 0 proof

A test program. It captures this Mac's screen with libwebrtc and shows it in a browser page, to prove the path
the Rust core will use. It is not product code.

**It has no sign-in, no consent dialog and no peer verification.** It listens on `127.0.0.1` only. Do not change
that, and do not run it on a computer you do not own.

## Run

```bash
cargo run -- --codec h264
```

Open `http://127.0.0.1:8477/`. The page shows the screen and what the browser measured: codec, frames decoded,
size, and whether the connection is direct or relayed. macOS asks for Screen Recording permission for the app
that started the program.

Options:

| Option | Meaning |
|---|---|
| `--codec h264` or `--codec vp8` | Offer only that codec |
| `--turn-url`, `--turn-user`, `--turn-pass` | A TURN server to use |
| `--relay-only` | Use only the relay, on both sides |
| `--hardware` | Ask for the VideoToolbox encoder |
| `--port` | Port to listen on, default 8477 |
| `--list-sources` | Print the screens the capturer reports |

## Result

Recorded in [decision record 0004](../../docs/adr/0004-libwebrtc-source.md), including what was not shown.
