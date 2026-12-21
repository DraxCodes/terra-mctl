# TERRA-MCTL Agent Engineering & Release Rules

These rules apply automatically to every agent working in this repository (Antigravity/Gemini, Claude, Codex, and subagents).

## 1. Atomic Conventional Commits
- Always group changes into small, logical **atomic commits** using Conventional Commits (`feat(scope): ...`, `fix(scope): ...`, `chore(release): ...`).
- Every commit should compile cleanly on its own. Never bundle unrelated features into a single giant commit unless explicitly asked.

## 2. Version Bumping & Changelog
- Whenever shipping user-facing features, fixes, or backend upgrades, bump the package version in `Cargo.toml` (e.g., `0.4.0-beta.1` → `0.4.0-beta.2`), update `Cargo.lock` (`cargo check --lib` or `cargo update -w`), and add a concise dated entry to `CHANGELOG.md` as a dedicated `chore(release): bump to vX.Y.Z-...` commit.

## 3. Verification Before Pushing
Before pushing to `origin/main`, verify:
1. `cargo test --lib` passes cleanly.
2. `cargo test --bin terra-relay` passes cleanly.
3. `cargo check --bins` passes cleanly.
4. `cargo check --lib --target wasm32-unknown-unknown` passes cleanly (when the `wasm32` target is installed).

## 4. Backend (`terra-relay`) & Docker/CI Parity
- `terra_relay.rs` compiles in Linux Docker (`deploy/Dockerfile`) and `ubuntu-latest` CI without desktop GUI/WebKitGTK packages. Keep desktop-only crates (like `wry`) scoped to desktop targets or optional features so `terra-relay` builds cleanly on bare Linux.
- Whenever `src/bin/terra_relay.rs` imports a new module (`#[path = "../..."]`), update **both** `deploy/Dockerfile` (`COPY ...`) and `.github/workflows/deploy-relay.yml` (`on.push.paths`).

## 5. Push to GitHub & Deploy Backend (`antax`)
- After committing and bumping the version, push to `origin main`.
- Confirm both `CI` and `Build & Deploy terra-relay` GitHub Actions workflows succeed.
- Whenever `src/bin/terra_relay.rs`, `deploy/`, or relay-imported modules change, deploy to the live `antax` server over SSH (`ssh -o BatchMode=yes server.dranarchy.xyz`, which connects as `drax` to `antax`, directory `/home/drax/terra-mctl` — note `/home/drax/terra-mctl` is a synced build directory, not a git repo, and preserves `cache/`, `data/`, `tiles/`, and `deploy/.env`):
  1. Stream the updated build files (`Cargo.toml`, `Cargo.lock`, `build.rs`, `.dockerignore`, `src/`, `deploy/Dockerfile`, `deploy/docker-compose.yml`, `deploy/init_timescale.sql`) via `tar -cf - ... | ssh server.dranarchy.xyz "tar -xf - -C /home/drax/terra-mctl"`.
  2. Rebuild and restart `terra-relay`: `ssh server.dranarchy.xyz "cd ~/terra-mctl/deploy && docker compose up -d --build terra-relay"`.
  3. Verify `docker exec terra-relay curl -fsS http://127.0.0.1:8787/health` (and any new endpoints/logs).
