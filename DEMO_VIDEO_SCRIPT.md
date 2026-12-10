# Demo video script (about 2 minutes)

Record at 1080p. Terminal font large. Have `./scripts/demo.sh` already run once
so you can show real transactions instantly, then run it again live if time
allows (it takes about a minute on testnet).

| Time | Show | Say |
|---|---|---|
| 0:00–0:12 | Title card: **Merge Bounty**, one-liner | "Paying someone for fixing an open-source issue still means invoices, platform fees and weeks of waiting. Merge Bounty makes the payment happen at the merge." |
| 0:12–0:30 | GitHub issue #1, then the web UI bounty table showing it funded | "A maintainer, or any company that depends on the project, locks tokens on an issue in a Soroban escrow. Anyone can top it up. Here, two funders have put 150 XLM on issue 1." |
| 0:30–0:45 | PR description with `Fixes #1` and two `bounty: G… 70%/30%` lines | "The contributor just adds their Stellar address to the PR, and can split it with a co-author." |
| 0:45–1:10 | Terminal: `./scripts/demo.sh` output, step 4: `[action] #1: released … tx …` and the `+105 XLM / +45 XLM` balances | "When the PR is merged, our GitHub Action calls the contract, signed by a releaser key that only this repo's Actions hold. The escrow pays 70/30 in seconds. On a real repo the Action also comments the transaction link on the PR; here we replay a recorded merge event." |
| 1:10–1:25 | stellar.expert transaction page for the release: two transfers + `bounty_paid` events | "Here it is on testnet: two payouts and the contract's events, all verifiable." |
| 1:25–1:45 | Code: `release` / `veto` / `refund_expired` in `lib.rs`, then `cargo test` → 37 passed | "Only the repo's releaser can release. Repos can add a challenge window so the maintainer can veto a bad release. If nothing ships, any funder gets their exact contribution back after expiry, no permission needed. There's no admin key at all. 37 tests cover it." |
| 1:45–1:55 | Web UI: verified badge, Connect wallet (Varial) | "Funders only see a verified badge when the repo itself publishes the contract in its .github folder, so nobody can squat a project name." |
| 1:55–2:05 | README "How to run" | "Clone it, run one script, and you get the whole flow on testnet. Merge Bounty: get paid when it's merged." |

## Shots to capture beforehand

1. The web UI with at least one Open, one Released and one Cancelled bounty.
2. The stellar.expert pages for the release and cancel transactions.
3. A mock PR description in a GitHub repo you own (can be a draft PR) showing the `bounty:` lines.
