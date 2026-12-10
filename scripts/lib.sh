#!/usr/bin/env bash
# Shared helpers for deploy.sh and demo.sh. Testnet only.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
NETWORK="${NETWORK:-testnet}"
PREFIX="${KEY_PREFIX:-mb}"          # identities are stored as mb-maintainer, mb-funder, ...
DEPLOY_FILE="$ROOT/deployments/$NETWORK.json"
WASM="$ROOT/target/wasm32v1-none/release/merge_bounty.wasm"
LOG_DIR="$ROOT/.demo"
mkdir -p "$LOG_DIR" "$ROOT/deployments"

if [[ "$NETWORK" != "testnet" ]]; then
  echo "These scripts only target testnet (friendbot-funded keys). NETWORK=$NETWORK refused." >&2
  exit 1
fi

step() { printf '\n\033[1;35m▸ %s\033[0m\n' "$*"; }
die()  { printf '\033[1;31m✗ %s\033[0m\n' "$*" >&2; exit 1; }

need() {
  command -v stellar >/dev/null || die "stellar CLI not found. Install v30+: https://developers.stellar.org/docs/tools/cli"
  command -v cargo   >/dev/null || die "Rust not found. Install https://rustup.rs then: rustup target add wasm32v1-none"
  command -v node    >/dev/null || die "Node.js not found (need 22.12+)"
  local major; major="$(node -p 'process.versions.node.split(".")[0]')"
  (( major >= 22 )) || die "Node $major found; need 22.12+"
}

# key <role>: make sure a friendbot-funded identity exists; print its G-address.
key() {
  local name="$PREFIX-$1"
  if ! stellar keys address "$name" >/dev/null 2>&1; then
    stellar keys generate "$name" --network "$NETWORK" --fund >/dev/null 2>&1 \
      || die "could not create/fund $name (friendbot down? retry in a minute)"
  else
    # Testnet is reset from time to time; re-fund quietly (fails harmlessly if funded).
    stellar keys fund "$name" --network "$NETWORK" >/dev/null 2>&1 || true
  fi
  stellar keys address "$name"
}

LAST_TX=""
# invoke <signer-role> <fn> [args...]: send a contract call. Prints the return
# value and stores the transaction hash in $LOG_DIR/last.tx (read it with last_tx).
invoke() {
  local signer="$1"; shift
  local err="$LOG_DIR/last.err"
  local out
  if ! out="$(stellar contract invoke --id "$CONTRACT_ID" --source-account "$PREFIX-$signer" \
        --network "$NETWORK" --send yes -- "$@" 2>"$err")"; then
    cat "$err" >&2
    die "invoke $1 failed"
  fi
  grep -oE '\b[0-9a-f]{64}\b' "$err" | tail -1 >"$LOG_DIR/last.tx" || true
  echo "$out"
}
last_tx() { cat "$LOG_DIR/last.tx" 2>/dev/null || true; }

# view <fn> [args...]: read-only simulation.
view() {
  stellar contract invoke --id "$CONTRACT_ID" --source-account "$PREFIX-maintainer" \
    --network "$NETWORK" --send no -- "$@" 2>/dev/null
}

# balance <address>: native XLM balance in stroops via the Stellar Asset Contract.
balance() {
  stellar contract invoke --id "$TOKEN_ID" --source-account "$PREFIX-maintainer" \
    --network "$NETWORK" --send no -- balance --id "$1" 2>/dev/null | tr -d '"'
}

# xlm <stroops>: pretty-print.
xlm() {
  node -e 'const v=BigInt(process.argv[1]);const w=v/10000000n,f=(v%10000000n).toString().padStart(7,"0").replace(/0+$/,"");console.log(`${w}${f?"."+f:""} XLM`)' "$1"
}

explorer_tx() { echo "https://stellar.expert/explorer/testnet/tx/$1"; }
