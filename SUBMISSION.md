# DoraHacks submission: Stellar Hacks: Full Orbit

> Fill the placeholders from `deployments/testnet.json` after running `./scripts/demo.sh`.
> Paste the sections below into the BUIDL form.

## Title

Merge Bounty

## One-liner

Put money on a GitHub issue, and it pays out on Stellar the moment the PR that fixes it is merged.

## Links

- Repo: `https://github.com/skymiller1509-blip/merge-bounty`
- Demo video (optional): `[VIDEO_URL]`
- Contract (testnet): `CCCBGDWCP44XUORQ4IVTGQQO4SVKFWCGPAZFNXV4MBLWKEXWYDCL47MJ` · https://stellar.expert/explorer/testnet/contract/CCCBGDWCP44XUORQ4IVTGQQO4SVKFWCGPAZFNXV4MBLWKEXWYDCL47MJ

## Description

Open-source maintainers and the companies that depend on their projects want
to pay for specific fixes, but bounty platforms take a cut, pay out weeks
later, and often can't pay contributors in every country. Merge Bounty makes
the payout part of the merge itself.

**How it works**

1. A maintainer registers their repository on a Soroban escrow contract and
   names a *releaser* key that lives only in the repo's GitHub Actions secrets.
2. Anyone funds a bounty on an issue (any Soroban token; the demo uses testnet
   XLM), and anyone can top it up. Every contribution is tracked per funder.
3. A contributor adds `bounty: G…` to their PR description (or several lines
   with percentages to split with co-authors).
4. When the maintainer merges a PR that closes the issue, the Merge Bounty
   GitHub Action calls `release` on the contract, signed by the releaser key.
   The contributor is paid within seconds and the Action comments the
   transaction link on the PR.

**Safety built into the contract**

- Only the repo's releaser can release its bounties; the maintainer key alone can't.
- Optional challenge window: a release waits N hours and the maintainer can veto it (e.g. if the releaser key leaked).
- Maintainer cancel and permissionless refund after expiry, both returning each funder exactly what they put in.
- Up to 10-way splits by basis points with exact rounding, one open bounty per issue, bounded amounts and expiries.
- No admin and no upgrade path. Events for every state change.
- Anti-squatting: the web UI marks a repo **verified** only if the repo itself publishes the contract ID and maintainer address in `.github/merge-bounty.json`.

**What's in the repo**

- Rust Soroban contract with 37 unit tests (`cargo test`).
- TypeScript GitHub Action (`pull_request_target` on merge, plus manual re-run), with 15 tests.
- Static web UI with Stellar Wallets Kit (Varial/Freighter, xBull, Albedo, LOBSTR…) to register repos, fund, top up, refund and finalize.
- `./scripts/demo.sh`: one command that deploys to testnet and runs the full flow with friendbot-funded keys, then prints every transaction hash.
- Trust model doc that spells out exactly what you're trusting.

**Who it's for:** maintainers, sponsoring companies, and contributors anywhere
who want to be paid for merged work in minutes, not months.

## What's mocked or unfinished

- The demo runs the real Action code on a **recorded** "PR merged" event, not a live GitHub merge, and doesn't post the PR comment (no GitHub token). On a real repo it runs on the actual merge.
- The demo token is native testnet XLM so judges don't need trustlines or a faucet. The contract accepts any Soroban token, including testnet USDC.
- Repository ownership isn't proven on-chain; it is checked by the `.github/merge-bounty.json` file the repo publishes (see `docs/TRUST_MODEL.md`).
- The web UI reads the newest 50 bounties straight from the contract; there's no indexer yet.
- Not audited. Testnet only.

## On-chain proof (testnet)

| Step | Transaction |
|---|---|
| Contract | `CCCBGDWCP44XUORQ4IVTGQQO4SVKFWCGPAZFNXV4MBLWKEXWYDCL47MJ` |
| Deploy | `54c5992818d2ef1fb8a6f11306b687a120493ef54035c2c603b987eade5b4959` |
| register_repo | `95a1a0fa84971bb13bc817a4a1f3d9b7f258d0f521002cb248450794e7114ccf` |
| create_bounty (100 XLM) | `7b372a6723e2c2c1af16bad88ad403881f18bf28e4b949d784c43db4c9a249b7` |
| top_up (50 XLM, second funder) | `a747fda6bcccf12bfdc485108fcf1ae285d1df7151ba9a7109e2e2edfec15394` |
| release by the GitHub Action, 70/30 split | `d10dd6e837bfb4b3686636358d24573d639fd3d6d46b849607b2a608dc2f1e7d` |
| cancel second bounty → refunds | `b3b8f1ce832f5d1126af44661d5b886d1360fef957046efc37e8ee64908ef902` |

## How to run

```bash
./scripts/demo.sh          # needs Rust + wasm32v1-none, Stellar CLI 30.x, Node 22.12+
cd web && npm install && npm run dev
```

## Tech

Soroban Rust SDK 30.0.0 · Stellar CLI 30.0.1 · @stellar/stellar-sdk 17 · Stellar Wallets Kit 2.8 · Protocol 30 testnet
