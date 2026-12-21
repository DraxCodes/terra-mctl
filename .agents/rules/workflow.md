---
trigger: always_on
description: Mandatory workflow rules for TERRA-MCTL (atomic commits, version bumping, verification, GitHub push, and terra-relay backend deployment).
---

Follow all rules in `AGENTS.md` at the repository root on every task:
1. Make clean **atomic conventional commits** for completed changes.
2. **Bump the version** (`Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`) on user-facing features/fixes (`chore(release): bump to v...`).
3. Verify `cargo test --lib`, `cargo test --bin terra-relay`, `cargo check --bins`, and `wasm32-unknown-unknown`.
4. Keep `deploy/Dockerfile` and `.github/workflows/deploy-relay.yml` synced with any `terra_relay.rs` imports.
5. **Push to `origin main`** and deploy/verify `terra-relay` on `antax` (`ssh server.dranarchy.xyz`, `/home/drax/terra-mctl`) whenever backend code changes.
