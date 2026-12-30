#!/usr/bin/env bash
# Runs every gate. `--fast` skips cargo test and the web build.
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
FAST=0
[[ "${1:-}" == "--fast" ]] && FAST=1
FAILED=()
run() {
  local name="$1"; shift
  printf '\n\033[1m── %s\033[0m\n' "$name"
  if "$@"; then printf '\033[32m   pass\033[0m  %s\n' "$name"; else printf '\033[31m   FAIL\033[0m  %s\n' "$name"; FAILED+=("$name"); fi
}
run "cargo fmt"       cargo fmt --all --check
run "cargo clippy"    cargo clippy --workspace --all-targets -- -D warnings
run "plans"           node scripts/check-plans.mjs
run "env docs"        node scripts/check-env-docs.mjs
run "catalog"         node scripts/sync-catalog.mjs --check
run "lab library"     node scripts/sync-lab-library.mjs --check
run "agent guide"     node packages/cli/scripts/copy-instructions.mjs --check
run "templates"       node scripts/sync-templates.mjs --check
run "key facts"       node scripts/sync-key-facts.mjs --check
run "npm cli tests"   bash -c 'cd packages/cli && node --test'
run "mcp tests"       bash -c 'cd packages/mcp && node --test'
run "sdk tests"       bash -c 'cd packages/sdk && node scripts/generate.mjs --check && node --test'
run "skill reference" node packages/skill/scripts/build-reference.mjs --check
run "web worker tests" bash -c 'cd workers/web && node --test'
run "web lib tests"   node apps/web/scripts/run-lib-tests.mjs
run "web typecheck"   bash -c "cd apps/web && npm run check"
if [[ $FAST -eq 0 ]]; then
  run "cargo test"    cargo test --workspace
  run "web build"     bash -c 'cd apps/web && npm run build'
fi
[[ ${#FAILED[@]} -eq 0 ]] && { printf '\n\033[32mall gates pass\033[0m\n'; exit 0; }
printf '\n\033[31m%d gate(s) failed:\033[0m\n' "${#FAILED[@]}"; printf '  %s\n' "${FAILED[@]}"; exit 1
