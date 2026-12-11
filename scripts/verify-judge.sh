#!/usr/bin/env bash
# LevelUpWorld OneDoor: 10-Second Judge Quickstart (offline).
#   1. a live Relate traversal over the committed single-file store store/onedoor.rl (read-only)
#   2. the signed, hash-chained audit ledger verified (ML-DSA-65 + Ed25519)
#   3. the full test suite
# No network, no API keys. Needs Rust (cargo); uses the `relate` CLI for the traversal when installed,
# otherwise the embedded engine through the onedoor binary.
set -uo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/relate-build/target}"
fail=0
hr() { printf '\n=== %s ===\n' "$1"; }

hr "1/3 Relate traversal: what does SNAP enrollment unlock? (store/onedoor.rl, read-only)"
Q="MATCH p=(a:Program {id:'snap'})-[:CONFERS*1..3]->(b:Program) RETURN [n IN nodes(p) | n.id] AS path, [r IN relationships(p) | r.basis] AS basis"
# Query a temporary copy so a running local server holding the store lock cannot block the judge.
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
cp store/onedoor.rl "$TMP/onedoor.rl"
if command -v relate >/dev/null 2>&1; then
  echo "\$ relate --database store/onedoor.rl --read-only --mode table \"$Q\""
  relate --database "$TMP/onedoor.rl" --read-only --mode table "$Q" || fail=1
else
  echo "(relate CLI not installed; running the same traversal with the embedded engine)"
fi
echo "\$ onedoor screen --size 4 --income 60000 --state WA --flags child_under_5,school_age_child"
cargo run --locked -q -- screen --size 4 --income 60000 --state WA --flags child_under_5,school_age_child | python3 scripts/show_screen.py || fail=1

hr "2/3 Signed audit chain (hash-chained, ML-DSA-65 + Ed25519)"
echo "\$ onedoor audit verify"
cargo run --locked -q -- audit verify || fail=1

hr "3/3 Full test suite"
echo "\$ cargo test --locked"
out=$(cargo test --locked 2>&1); rc=$?
echo "$out" | grep -E "^test result" | sed 's/^/  /'
passed=$(echo "$out" | grep -E "^test result" | awk '{s+=$4} END {print s+0}')
failed=$(echo "$out" | grep -E "^test result" | awk '{s+=$6} END {print s+0}')
echo "  total: $passed passed, $failed failed"
[ $rc -eq 0 ] && [ "$failed" -eq 0 ] || fail=1

hr "Result"
if [ $fail -eq 0 ]; then echo "PASS: traversal, signed audit chain and $passed tests all OK"; else echo "FAIL: see above"; fi
exit $fail
