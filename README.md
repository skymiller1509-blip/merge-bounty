# Merge Bounty

**Put money on a GitHub issue. It pays out on Stellar the moment the PR that fixes it is merged.**

Merge Bounty is a Soroban escrow plus a GitHub Action. A maintainer (or any
sponsor) locks tokens on an issue. A contributor puts their Stellar address in
the PR description. When the maintainer merges a PR that closes the issue, the
repository's GitHub Action calls the contract and the contributor is paid, in
the same minute, with a link to the transaction posted on the PR.

- **Who it's for:** open-source maintainers and companies that sponsor fixes
  in the projects they depend on, and contributors anywhere in the world who
  want to be paid for merged work without invoices, platform fees or waiting
  for a monthly payout run.
- **Why Stellar:** settlement in seconds for a fraction of a cent, native
  stablecoins (USDC/EURC) as well as XLM, and Soroban contracts small enough to
  audit in an afternoon.

> Status: hackathon build for Stellar Hacks: Full Orbit. Testnet only. Not
> audited. See [What's real and what's mocked](#whats-real-and-whats-mocked).

## How it works

```
 maintainer / sponsors                     GitHub                            Stellar (Soroban)
 ─────────────────────                     ──────                            ─────────────────
 register_repo(owner, "acme/widgets", releaser, challenge)  ───────────────▶  Repo record
 create_bounty(issue #12, 100 USDC, expiry)                 ───────────────▶  escrow ← tokens
 top_up(...) by anyone                                      ───────────────▶  escrow ← tokens

                              PR #34: "Fixes #12"
                              bounty: GCONTRIB… 70%
                              bounty: GCOAUTH…  30%
                              ── merged ──▶ Merge Bounty Action
                                            (signs with releaser key) ─────▶  release(#12, PR 34, 70/30)
                                            comments tx link on PR   ◀─────   pays contributors
```

Contract features (`contracts/merge-bounty`):

- **Per-repo releaser key**: only the key the repo's Action holds can release that repo's bounties.
- **Multi-funder top-ups** with per-funder accounting.
- **Splits**: up to 10 recipients by basis points; rounding dust goes to the last one so escrow always empties exactly.
- **Challenge window** (optional, per repo): releases are pending for N hours; the maintainer can **veto**, anyone can **finalize** after.
- **Maintainer cancel** and **permissionless refund after expiry**, both returning each funder exactly what they put in.
- **Extend expiry**, **rotate releaser**, **transfer repo** to a new maintainer.
- **Events** for every state change (`bounty_created`, `bounty_funded`, `release_requested`, `bounty_paid`, `release_vetoed`, `bounty_refunded`, `bounty_closed`, `bounty_extended`, `repo_registered`, `repo_updated`).
- No admin, no upgrade path, nobody can move escrow outside these rules.

Read [docs/TRUST_MODEL.md](docs/TRUST_MODEL.md) for who can do what and what you are trusting.

## How to run

### Prerequisites

| Tool | Version | Install |
|---|---|---|
| Rust + wasm target | stable (≥ 1.91) | `curl https://sh.rustup.rs -sSf \| sh` then `rustup target add wasm32v1-none` |
| Stellar CLI | 30.0.1 | https://developers.stellar.org/docs/tools/cli (e.g. `brew install stellar-cli` or `cargo install --locked stellar-cli`) |
| Node.js | 22.12+ | https://nodejs.org |

No accounts, secrets or environment variables are needed: the demo creates
friendbot-funded testnet keys through the Stellar CLI.

### One command: end-to-end demo on testnet

```bash
./scripts/demo.sh
```

It builds and deploys a fresh contract, registers a repo, funds an issue with
100 XLM, has a second funder top up 50 XLM, then runs the **real GitHub Action
code** (`action/dist/index.js`) on a recorded "PR merged" event whose
description says `Fixes #1` with a 70/30 split. The Action finds the bounty and
releases it, signed by the releaser key. It then opens a second bounty and
cancels it to show refunds. It prints balances, the contract ID and every
transaction hash, and saves them to `deployments/testnet.json`.

Optional env: `DEMO_REPO=yourname/yourrepo` (default `merge-bounty/demo`),
`KEY_PREFIX` (default `mb`, keys are stored as `mb-maintainer`, `mb-funder`, …).

### Web UI

```bash
cd web && npm install && npm run dev     # http://127.0.0.1:5173
```

Reads `web/public/deployment.json` (written by the demo/deploy script). Connect
Varial (formerly Freighter), xBull, Albedo, LOBSTR, Hana… via Stellar Wallets
Kit, set the wallet to **Testnet**, fund a bounty or top up, and see all
bounties with their status, a **verified/unverified** repo badge, and
Refund/Finalize buttons when those are available.

### Tests

```bash
cargo test                       # 37 contract unit tests (soroban-sdk testutils)
cd action && npm ci && npm test  # 15 Action tests (parsing, encoding, PR comment)
```

### Use it on a real repository (testnet)

1. Create a releaser key: `stellar keys generate my-releaser --network testnet --fund`.
2. In the web UI (or CLI) call **register repo** with your maintainer wallet,
   `owner/name` and the releaser's `G…` address.
3. Commit `.github/merge-bounty.json` (see `examples/merge-bounty.json`) with the
   contract ID and your maintainer address. This turns the badge **verified**.
4. Copy `examples/merge-bounty.yml` to `.github/workflows/`, add secret
   `MERGE_BOUNTY_RELEASER_SECRET` (`stellar keys secret my-releaser`) and
   variable `MERGE_BOUNTY_CONTRACT_ID`.
5. Fund an issue in the web UI. Contributors add `bounty: G…` to their PR
   description. Merge → paid.

If a PR was merged without a bounty line, edit the description and run the
workflow manually with that PR number (`workflow_dispatch`).

## On-chain references (testnet)

| What | ID / hash |
|---|---|
| MergeBounty contract | `CCCBGDWCP44XUORQ4IVTGQQO4SVKFWCGPAZFNXV4MBLWKEXWYDCL47MJ` |
| Deploy | `54c5992818d2ef1fb8a6f11306b687a120493ef54035c2c603b987eade5b4959` |
| register_repo | `95a1a0fa84971bb13bc817a4a1f3d9b7f258d0f521002cb248450794e7114ccf` |
| create_bounty | `7b372a6723e2c2c1af16bad88ad403881f18bf28e4b949d784c43db4c9a249b7` |
| top_up | `a747fda6bcccf12bfdc485108fcf1ae285d1df7151ba9a7109e2e2edfec15394` |
| release by GitHub Action (70/30 split) | `d10dd6e837bfb4b3686636358d24573d639fd3d6d46b849607b2a608dc2f1e7d` |
| cancel → refunds | `b3b8f1ce832f5d1126af44661d5b886d1360fef957046efc37e8ee64908ef902` |

All of these come from `./scripts/demo.sh` and are saved in
`deployments/testnet.json`. Explorer: `https://stellar.expert/explorer/testnet/tx/<hash>`.

## What's real and what's mocked

| Part | Status |
|---|---|
| Soroban contract | Real. 37 unit tests. Deployed to testnet by the demo script. |
| GitHub Action | Real code. The demo runs it locally on a **recorded** `pull_request: closed` event instead of a live GitHub merge, and with PR comments turned off (no GitHub token). In a real repo it runs on the actual merge and comments on the PR. |
| Token | Native **testnet XLM** (via its Stellar Asset Contract) so nobody needs trustlines or a faucet. Any Soroban token works, including testnet USDC. |
| Keys | Friendbot-funded testnet keys created by the Stellar CLI. |
| Repo ownership | Not proven on-chain. Verified by the repo publishing `.github/merge-bounty.json`; see the trust model. |
| Web UI | Real wallet signing through Stellar Wallets Kit, against the deployed contract. Lists the 50 newest bounties by reading the contract directly (no indexer). |

## Project layout

```
contracts/merge-bounty/   Soroban contract (Rust) + tests
action/                   GitHub Action (TypeScript); dist/index.js is the bundled build
web/                      Static UI (Vite + TypeScript + Stellar Wallets Kit)
scripts/                  deploy.sh, demo.sh (testnet only)
examples/                 workflow + .github/merge-bounty.json for adopting repos
docs/TRUST_MODEL.md       who can do what
deployments/              written by the scripts: contract ID + tx hashes
```

## Roadmap

- Prove repo control on-chain: the Action signs a registration with a GitHub OIDC token, verified by an attestation service.
- Pay in USDC/EURC by default with a "create trustline" step in the web UI for recipients.
- Event indexer (RPC `getEvents`) for a searchable bounty board across repos.
- Passkey smart accounts so contributors without a wallet can claim.

## License

MIT, see [LICENSE](LICENSE).
