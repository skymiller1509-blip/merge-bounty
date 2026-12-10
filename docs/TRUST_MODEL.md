# Trust model

Merge Bounty moves money based on something that happens off-chain (a PR
merge on GitHub). A blockchain can't see GitHub, so something has to vouch for
the merge. This document says exactly who that is and what each party can and
cannot do.

## Roles

| Role | Key | Can | Cannot |
|---|---|---|---|
| **Funder** | any Stellar account | create a bounty, top up, get their exact contribution back on cancel or expiry | withdraw early on their own, change who gets paid |
| **Maintainer** (repo `owner`) | the account that called `register_repo` | rotate the releaser key, set the challenge window, cancel (refunds funders), extend expiry, veto a pending release, hand the repo to a new maintainer | release funds (unless it also holds the releaser key), take funders' money on cancel |
| **Releaser** | a separate key held as a GitHub Actions secret | call `release` for bounties of *its* repository, choosing recipients and split | touch other repositories' bounties, refund, cancel, release a bounty twice |
| **Anyone** | — | `refund_expired` after expiry, `finalize` after the challenge window | anything else |
| **Contract deployer** | — | nothing after deployment: there is no admin and no upgrade function | — |

## What the contract enforces (tested in `contracts/merge-bounty/src/test.rs`)

- Only the repository's registered releaser can release (`release_by_stranger_is_rejected`, `maintainer_key_alone_cannot_release`).
- A bounty pays out once; payouts must sum to exactly 100% across ≤ 10 distinct recipients; integer dust goes to the last recipient so the escrow always empties exactly.
- Each funder's contribution is tracked; cancel and expiry refund each funder exactly what they put in.
- Expiry refunds are permissionless, so funders never depend on the maintainer to get money back.
- Optional challenge window: releases become *pending* and the maintainer can veto (e.g. a leaked releaser key) before anyone can `finalize`.
- One open bounty per issue; amounts and expiries are bounded; repository names are normalised (lowercase `owner/name`).
- State is written before token transfers (checks-effects-interactions); Soroban also blocks re-entrancy.

## What you are trusting (honestly)

1. **The releaser key and the GitHub Action.** Whoever holds the releaser
   secret can pay a repo's open bounties to any address. It lives in the
   repository's Actions secrets, so you are trusting GitHub's secret storage
   and the repo's admins. Mitigations: the challenge window + maintainer veto,
   GitHub *environments* with required reviewers on the workflow, rotating the
   key with `update_repo`, and keeping the releaser account funded with only
   enough XLM for fees.
2. **The maintainer's judgement.** Merging a PR is the approval. The payout
   address comes from the PR description (`bounty: G...`), which the PR author
   writes; the maintainer should check it before merging, just as they review
   the code. A maintainer can also cancel a bounty after work is done; that
   refunds funders (not the maintainer, unless they were the funder), so it
   can't be used to steal, but it can be used to stiff a contributor.
3. **Repository registration.** The contract can't check that the account
   registering `acme/widgets` controls the GitHub repo. First registration
   wins. To stop squatting from fooling funders, the web UI only shows a
   **verified** badge when the repository itself publishes
   `.github/merge-bounty.json` with this contract ID and the same maintainer
   address. Funders should only fund verified repositories. A future version
   could replace this with an on-chain attestation from a GitHub OIDC token
   (see Roadmap in the README).
4. **The token.** Bounties can be in any Soroban token. The demo uses native
   XLM via its Stellar Asset Contract. With classic assets such as USDC,
   recipients need a trustline or the release transaction fails (funds stay
   safely in escrow and the Action can be re-run after the trustline exists).

## Workflow safety

The example workflow uses `pull_request_target` so fork PRs can be paid. It
never checks out or executes PR code, which is what makes
`pull_request_target` safe here. Do not add `actions/checkout` of the PR head
to that workflow.
