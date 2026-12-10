# AGENTS.md

Instructions for humans and coding agents running or changing this repo.

## Start the demo (one command)

```bash
./scripts/demo.sh
```

Requires Rust stable with `wasm32v1-none` (`rustup target add wasm32v1-none`),
Stellar CLI 30.x, and Node.js 22.12+. No env vars or secrets: the script makes
friendbot-funded **testnet** keys (`mb-*`) with the Stellar CLI, deploys a fresh
contract, and runs the full fund → top up → merge → release → cancel/refund flow.
Output: contract ID + tx hashes on screen and in `deployments/testnet.json`.

## Other commands

| Task | Command |
|---|---|
| Contract tests | `cargo test` |
| Lint | `cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings` |
| Build wasm | `stellar contract build` → `target/wasm32v1-none/release/merge_bounty.wasm` |
| Deploy only | `./scripts/deploy.sh` |
| Action tests | `cd action && npm ci && npm test && npm run typecheck` |
| Rebuild Action bundle | `cd action && npm run build` (commit `action/dist/index.js`) |
| Web UI | `cd web && npm install && npm run dev` |

## Rules

- Scripts refuse any network other than testnet. Never commit secret keys;
  `stellar keys` stores them outside the repo.
- Contract functions panic with `Error` codes (see `lib.rs`); keep tests in
  `contracts/merge-bounty/src/test.rs` covering every new path.
- The example workflow uses `pull_request_target`; never add a checkout of PR
  code to it (see `docs/TRUST_MODEL.md`).
