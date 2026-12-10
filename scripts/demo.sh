#!/usr/bin/env bash
# One-command end-to-end demo on Stellar testnet.
#
#   ./scripts/demo.sh
#
# 1. builds + deploys a fresh MergeBounty contract (scripts/deploy.sh)
# 2. maintainer registers a repo with a separate releaser key
# 3. maintainer funds issue #1 with 100 XLM, a second funder tops it up with 50
# 4. a PR "Fixes #1" with a 70/30 split is merged: the real GitHub Action code
#    (action/dist/index.js) runs against a recorded pull_request event and
#    releases the escrow, signed by the releaser key
# 5. a second bounty is cancelled by the maintainer and both funders are refunded
# 6. prints balances, contract ID and every transaction hash, and saves them
#
# Everything uses friendbot-funded testnet keys stored by the Stellar CLI as
# mb-maintainer, mb-funder, mb-contributor, mb-coauthor, mb-releaser.
# Env: DEMO_REPO (default merge-bounty/demo), KEY_PREFIX (default mb).
source "$(dirname "$0")/lib.sh"

REPO="$(echo "${DEMO_REPO:-merge-bounty/demo}" | tr '[:upper:]' '[:lower:]')"
STROOPS=10000000

"$ROOT/scripts/deploy.sh"
CONTRACT_ID="$(node -p "require('$DEPLOY_FILE').contractId")"
TOKEN_ID="$(node -p "require('$DEPLOY_FILE').tokenId")"
DEPLOY_TX="$(node -p "require('$DEPLOY_FILE').deployTx")"

step "Demo accounts"
MAINTAINER="$(key maintainer)"
RELEASER="$(key releaser)"
FUNDER="$(key funder)"
CONTRIB="$(key contributor)"
COAUTHOR="$(key coauthor)"
printf '  maintainer  %s\n  releaser    %s\n  funder      %s\n  contributor %s\n  co-author   %s\n' \
  "$MAINTAINER" "$RELEASER" "$FUNDER" "$CONTRIB" "$COAUTHOR"

step "1. Maintainer registers $REPO (releaser = GitHub Action key, no challenge window)"
invoke maintainer register_repo --owner "$MAINTAINER" --repo "$REPO" --releaser "$RELEASER" --challenge_secs 0 >/dev/null
TX_REGISTER="$(last_tx)"; echo "  tx $TX_REGISTER"

EXPIRES=$(( $(date +%s) + 7 * 86400 ))
step "2. Maintainer funds $REPO#1 with 100 XLM (expires in 7 days)"
BOUNTY_ID="$(invoke maintainer create_bounty --funder "$MAINTAINER" --repo "$REPO" --issue 1 \
  --token "$TOKEN_ID" --amount $((100 * STROOPS)) --expires_at "$EXPIRES" | tr -d '"')"
TX_CREATE="$(last_tx)"; echo "  bounty id $BOUNTY_ID · tx $TX_CREATE"

step "3. A second funder tops it up with 50 XLM"
invoke funder top_up --funder "$FUNDER" --id "$BOUNTY_ID" --amount $((50 * STROOPS)) >/dev/null
TX_TOPUP="$(last_tx)"; echo "  tx $TX_TOPUP"
echo "  escrow now holds $(xlm "$(balance "$CONTRACT_ID")")"

C_BEFORE="$(balance "$CONTRIB")"; A_BEFORE="$(balance "$COAUTHOR")"

step "4. PR #7 \"Fixes #1\" is merged → GitHub Action releases the bounty (70/30 split)"
EVENT="$LOG_DIR/pull_request.closed.json"
node -e '
const [repo, a, b, out] = process.argv.slice(1);
const body = `Fixes #1\n\nAdds the widget cache.\n\nbounty: ${a} 70%\nbounty: ${b} 30%\n`;
require("fs").writeFileSync(out, JSON.stringify({
  action: "closed",
  pull_request: { number: 7, merged: true, body, user: { login: "contributor" }, labels: [] },
  repository: { full_name: repo },
}, null, 2));' "$REPO" "$CONTRIB" "$COAUTHOR" "$EVENT"
echo "  event: ${EVENT#$ROOT/}"

ACTION_OUT="$LOG_DIR/action.out"; : >"$ACTION_OUT"
GITHUB_EVENT_PATH="$EVENT" GITHUB_REPOSITORY="$REPO" GITHUB_OUTPUT="$ACTION_OUT" \
INPUT_CONTRACT_ID="$CONTRACT_ID" INPUT_NETWORK=testnet \
INPUT_RELEASER_SECRET="$(stellar keys secret "$PREFIX-releaser")" \
INPUT_GITHUB_TOKEN="" INPUT_COMMENT=false \
  node "$ROOT/action/dist/index.js" | sed -e 's/^/  [action] /' -e '/::add-mask::/d'
TX_RELEASE="$(node -e '
const t=require("fs").readFileSync(process.argv[1],"utf8");
const m=/tx_hashes<<(\S+)\n([\s\S]*?)\n\1/.exec(t); console.log(m?m[2].split(",")[0]:"")' "$ACTION_OUT")"
[[ -n "$TX_RELEASE" ]] || die "the action did not release the bounty (see output above)"
echo "  tx $TX_RELEASE"
C_AFTER="$(balance "$CONTRIB")"; A_AFTER="$(balance "$COAUTHOR")"
echo "  contributor +$(xlm $((C_AFTER - C_BEFORE)))   co-author +$(xlm $((A_AFTER - A_BEFORE)))"
STATUS="$(view get_bounty --id "$BOUNTY_ID" | node -p 'JSON.stringify(JSON.parse(require("fs").readFileSync(0)).status)' || echo unknown)"
echo "  bounty $BOUNTY_ID status: $STATUS"

step "5. Second bounty on $REPO#2, then maintainer cancels → every funder refunded"
BOUNTY2="$(invoke maintainer create_bounty --funder "$MAINTAINER" --repo "$REPO" --issue 2 \
  --token "$TOKEN_ID" --amount $((20 * STROOPS)) --expires_at "$EXPIRES" | tr -d '"')"
TX_CREATE2="$(last_tx)"
invoke funder top_up --funder "$FUNDER" --id "$BOUNTY2" --amount $((5 * STROOPS)) >/dev/null
TX_TOPUP2="$(last_tx)"
F_BEFORE="$(balance "$FUNDER")"
invoke maintainer cancel --id "$BOUNTY2" >/dev/null
TX_CANCEL="$(last_tx)"
echo "  bounty $BOUNTY2 cancelled · funder refunded +$(xlm $(( $(balance "$FUNDER") - F_BEFORE )))"
echo "  escrow balance now $(xlm "$(balance "$CONTRACT_ID")")"

node -e '
const fs=require("fs"); const f=process.argv[1]; const d=JSON.parse(fs.readFileSync(f,"utf8"));
const [repo,b1,b2,...tx]=process.argv.slice(2);
const names=["deploy","register_repo","create_bounty","top_up","release (GitHub Action)","create_bounty #2","top_up #2","cancel #2"];
d.demo={repo,bounties:[Number(b1),Number(b2)],transactions:Object.fromEntries(names.map((n,i)=>[n,tx[i]]))};
fs.writeFileSync(f,JSON.stringify(d,null,2)+"\n");' \
  "$DEPLOY_FILE" "$REPO" "$BOUNTY_ID" "$BOUNTY2" \
  "$DEPLOY_TX" "$TX_REGISTER" "$TX_CREATE" "$TX_TOPUP" "$TX_RELEASE" "$TX_CREATE2" "$TX_TOPUP2" "$TX_CANCEL"
cp "$DEPLOY_FILE" "$ROOT/web/public/deployment.json"

step "Done — verify on-chain"
echo "  contract  https://stellar.expert/explorer/testnet/contract/$CONTRACT_ID"
for pair in "register:$TX_REGISTER" "fund:$TX_CREATE" "top-up:$TX_TOPUP" "release:$TX_RELEASE" "cancel:$TX_CANCEL"; do
  printf '  %-9s %s\n' "${pair%%:*}" "$(explorer_tx "${pair#*:}")"
done
echo
echo "  Saved to deployments/testnet.json. Next: cd web && npm install && npm run dev"
