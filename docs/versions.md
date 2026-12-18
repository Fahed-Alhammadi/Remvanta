# Versions

Looked up at the source on 2026-12-18. Check again before pinning anything new; do not rely on this table.

| Item | Version | Used for |
|---|---|---|
| Go | 1.27.5 | Server |
| Rust | 1.100.1 stable (the development Mac has 1.99.1) | Core |
| `libwebrtc` crate | 0.5.1 (`webrtc-sys` 0.4.1) | Core, see decision record 0004 |
| tokio | 1.54.2 | Core |
| tokio-tungstenite | 0.30.0 | Proof only |
| PostgreSQL | 17.12 | Server image |
| pgx | 5.13.0 | Server |
| coturn | 4.19.2 | Server image |
| Node.js | 26.15.1 LTS | Console build |
| React | 19.3.1 | Console |
| Vite | 8.4.4 | Console build |
| TypeScript | 7.1.2 | Console |
| Sparkle | 2.11.0 | macOS updates |
| Xcode | 27.2 | macOS app |

GitHub Actions are pinned by commit in the workflow files, with the version in a comment.
