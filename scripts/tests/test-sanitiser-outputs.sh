#!/usr/bin/env bash
# Tests for scripts/ci/sanitiser-outputs.sh (the generated bodies of the live
# sink chain's test).
#
# `cargo` is a stub, first on PATH: nothing is compiled. It logs its arguments
# and the variables that the script sets, and writes the files that the case's
# plan says. That the real tests write such files is what
# tests/rich_text/outputs.rs and the "E2E" CI job show; the names that the
# script, the Rust source and the browser test share are compared here.
# Run from the repository root:
#   bash scripts/tests/test-sanitiser-outputs.sh
# Needs no network access.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
SCRIPT="$ROOT/scripts/ci/sanitiser-outputs.sh"

tests_run=0
failures=0

# check NAME EXPECTED ACTUAL: one TAP-style line; a failure shows both values.
check() {
  tests_run=$((tests_run + 1))
  if [[ $2 == "$3" ]]; then
    printf 'ok %d - %s\n' "$tests_run" "$1"
  else
    failures=$((failures + 1))
    printf 'not ok %d - %s\nexpected:\n%s\nactual:\n%s\n' "$tests_run" "$1" "$2" "$3" | sed '2,$s/^/    # /'
  fi
}

# check_has NAME TEXT: the last run's output contains TEXT.
check_has() {
  if [[ $output == *"$2"* ]]; then check "$1" "" ""; else check "$1" "$2" "$output"; fi
}

WORK=$(mktemp -d)
trap 'rm -rf "${WORK:?}"' EXIT
mkdir "$WORK/bin"

# The plan is one word: `whole` (the files of a run that passed), `short` (one
# line is missing), `behind` (the count is one less), `none` (no test ran) or
# `red` (whole files, and a property that failed).
cat >"$WORK/bin/cargo" <<'STUB'
#!/usr/bin/env bash
{
  echo "cargo $*"
  echo "in $PWD"
  echo "cases=$PROPTEST_CASES seed=$PROPTEST_RNG_SEED persistence-off=$PROPTEST_DISABLE_FAILURE_PERSISTENCE"
  echo "out=$RICH_TEXT_OUTPUTS_DIR"
} >"$CALL"
if [[ $PLAN != none ]]; then
  for name in soup foreign-soup; do
    lines=$PROPTEST_CASES
    counted=$PROPTEST_CASES
    if [[ $PLAN == short ]]; then lines=$((lines - 1)); fi
    if [[ $PLAN == behind ]]; then counted=$((counted - 1)); fi
    for ((i = 0; i < lines; i++)); do echo '{"input":"","output":""}'; done >"$RICH_TEXT_OUTPUTS_DIR/$name.jsonl"
    printf '{"cases":%s,"generator":"%s","lines":%s,"seed":"%s"}\n' \
      "$PROPTEST_CASES" "$name" "$counted" "$PROPTEST_RNG_SEED" >"$RICH_TEXT_OUTPUTS_DIR/$name.count.json"
  done
fi
[[ $PLAN != red ]]
STUB
chmod +x "$WORK/bin/cargo"

# run PLAN [ARG...]: run the script with the stub; sets $output, $status and
# $call, what the stub logged (nothing if it was not started).
run() {
  local plan=$1
  shift
  : >"$WORK/call"
  status=0
  output=$(cd "$WORK" && PATH="$WORK/bin:$PATH" PLAN="$plan" CALL="$WORK/call" bash "$SCRIPT" "$@" 2>&1) || status=$?
  call=$(cat "$WORK/call")
}

echo "# The command"
run whole --out made/here --cases 600 --seed 18446744073709551615
check "whole files: exit 0" 0 "$status"
check "the two properties of P1 run from the root, with proptest's own variables" \
  "cargo test --locked --test rich_text -- --exact properties::sanitising_twice_equals_sanitising_once properties::foreign_content_in_integration_points_settles_and_leaves_nothing
in $ROOT
cases=600 seed=18446744073709551615 persistence-off=1
out=$WORK/made/here" "$call"
check_has "the output says how to repeat the run" \
  "bash scripts/ci/sanitiser-outputs.sh --cases 600 --seed 18446744073709551615 --out DIR"

run whole --out made/here
check "no numbers: exit 0" 0 "$status"
check_has "no --cases: 512" "Writing 512 cases per property"
first=$(sed -n 's/^cases=512 seed=\([0-9]*\) .*/\1/p' <<<"$call")
check_has "no --seed: the random one is printed" "with seed ${first:-none} to"
run whole --out made/here
second=$(sed -n 's/^cases=512 seed=\([0-9]*\) .*/\1/p' <<<"$call")
check "no --seed: another run has another seed" different \
  "$([[ $first == "$second" ]] && echo "$first twice" || echo different)"

echo "# Files that are not whole"
run short --out made/here
check "a line is missing: exit 1" 1 "$status"
check_has "a line is missing: it is said" "soup.jsonl has 511 lines and counts 512, not 512"
run behind --out made/here
check "the count is behind: exit 1" 1 "$status"
run none --out made/here
check "no test ran, although an earlier run left files: exit 1" 1 "$status"
check_has "no test ran: it is said" "the tests wrote no count of soup"
run red --out made/here
check "a property failed: exit 1" 1 "$status"
check_has "a property failed: it is said" "P1 failed"

echo "# Usage errors"
for arguments in "" "--out" "--out x --cases 511" "--out x --cases 1000001" "--out x --cases 0600" \
  "--out x --cases 6e3" "--out x --seed -1" "--out x --seed 18446744073709551616" "--out x --seed 1;id" \
  "--out x --what 1"; do
  # The arguments are meant to be split into words.
  # shellcheck disable=SC2086
  run whole $arguments
  check "\"$arguments\": exit 2, and nothing runs" "2 " "$status $call"
done

echo "# The names that the Rust tests use"
properties=$(sed -n 's/^  properties::\(.*\)$/\1/p' "$SCRIPT")
check "the script names two properties" 2 "$(wc -l <<<"$properties")"
while read -r property; do
  check "properties.rs has $property" 1 "$(grep -c "fn $property(" "$ROOT/tests/rich_text/properties.rs")"
done <<<"$properties"
generators=$(sed -n 's/^GENERATORS=(\(.*\))$/\1/p' "$SCRIPT")
check "the generators are the ones that write" "$generators" \
  "$(sed -n 's/^ *record("\([a-z-]*\)".*/\1/p' "$ROOT/tests/rich_text/properties.rs" | paste -sd' ')"
check "and the ones that the browser test reads" "$generators" \
  "$(sed -n 's/^export const GENERATORS = \[\(.*\)\] as const$/\1/p' "$ROOT/admin/e2e/sanitised-outputs.ts" | tr -d '",')"

echo
if ((failures > 0)); then
  echo "$failures of $tests_run checks failed."
  exit 1
fi
echo "All $tests_run checks passed."
