#!/usr/bin/env bash
# Build the contract, create friendbot-funded testnet keys, deploy a fresh
# MergeBounty, and write deployments/testnet.json + web/public/deployment.json.
source "$(dirname "$0")/lib.sh"
need

step "Building contract"
(cd "$ROOT" && stellar contract build >/dev/null) || die "contract build failed"
[[ -f "$WASM" ]] || die "wasm not found at $WASM"
echo "  $(wc -c <"$WASM" | tr -d ' ') bytes  ${WASM#$ROOT/}"

step "Creating friendbot-funded testnet keys ($PREFIX-*)"
MAINTAINER="$(key maintainer)"; echo "  maintainer  $MAINTAINER"
RELEASER="$(key releaser)";     echo "  releaser    $RELEASER"

step "Deploying MergeBounty to $NETWORK"
DEPLOY_ERR="$LOG_DIR/deploy.err"
CONTRACT_ID="$(stellar contract deploy --wasm "$WASM" --source-account "$PREFIX-maintainer" \
  --network "$NETWORK" --alias merge_bounty 2>"$DEPLOY_ERR")" || { cat "$DEPLOY_ERR" >&2; die "deploy failed"; }
DEPLOY_TX="$(grep -oE '\b[0-9a-f]{64}\b' "$DEPLOY_ERR" | tail -1 || true)"
echo "  contract    $CONTRACT_ID"

# Native XLM's Stellar Asset Contract (already deployed on testnet).
TOKEN_ID="$(stellar contract id asset --asset native --network "$NETWORK")"
echo "  token (XLM) $TOKEN_ID"

cat >"$DEPLOY_FILE" <<JSON
{
  "network": "$NETWORK",
  "rpcUrl": "https://soroban-testnet.stellar.org",
  "networkPassphrase": "Test SDF Network ; September 2015",
  "contractId": "$CONTRACT_ID",
  "tokenId": "$TOKEN_ID",
  "maintainer": "$MAINTAINER",
  "releaser": "$RELEASER",
  "deployTx": "$DEPLOY_TX",
  "deployedAt": "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
}
JSON
cp "$DEPLOY_FILE" "$ROOT/web/public/deployment.json"
echo "  wrote deployments/$NETWORK.json and web/public/deployment.json"
