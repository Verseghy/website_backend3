#!/usr/bin/env bash
# sanitiser-outputs.sh: write what the sanitiser makes of generated HTML to a
# directory, for the test of the live sink chain (docs/design/editor.md
# section 13.6, P6).
#
# Why this exists: the inputs come from proptest, in Rust, and the chain that
# they must survive needs browsers. The two properties of P1
# (tests/rich_text/properties.rs) write their cases down when the variable
# RICH_TEXT_OUTPUTS_DIR names a directory (tests/rich_text/outputs.rs), and
# admin/e2e/sink-chain.spec.ts reads them. The "E2E" CI job, the nightly run
# (.github/workflows/rich-text-nightly.yml) and a developer all use this one
# command, so a failure of one of them is repeated with the line that it
# prints.
#
# It runs the properties themselves, so it fails when P1 does.
#
# Usage, from anywhere in the repository:
#   sanitiser-outputs.sh --out DIR [--cases N] [--seed N]
#
#   --out DIR    where the files go; created if it is missing. Files that an
#                earlier run left there are replaced.
#   --cases N    cases per property (default 512, which is also the least
#                that the properties run)
#   --seed N     proptest's seed, 0 to 18446744073709551615 (default: a new
#                random one, which is printed). The same seed and number of
#                cases give the same files, from the same generators.
#
# Exit codes: 0 written, 1 a property failed or the files are not whole,
# 2 usage error.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)

# Each property of P1, and the name under which it writes its cases.
PROPERTIES=(
  properties::sanitising_twice_equals_sanitising_once
  properties::foreign_content_in_integration_points_settles_and_leaves_nothing
)
GENERATORS=(soup foreign-soup)
LEAST_CASES=512
MOST_CASES=1000000
MOST_SEED=18446744073709551615

die_usage() {
  echo "error: $*" >&2
  echo "Usage: sanitiser-outputs.sh --out DIR [--cases N] [--seed N]" >&2
  exit 2
}

# is_number TEXT LEAST MOST: a decimal number in the range, with no sign and no
# leading zero. Two numbers of one length are compared as text, because the
# largest seed does not fit into the shell's own arithmetic.
is_number() {
  [[ $1 =~ ^(0|[1-9][0-9]*)$ ]] || return 1
  local LC_ALL=C
  ((${#1} > ${#2})) || { ((${#1} == ${#2})) && [[ ! $1 < $2 ]]; } || return 1
  ((${#1} < ${#3})) || { ((${#1} == ${#3})) && [[ ! $1 > $3 ]]; }
}

out=""
cases=$LEAST_CASES
seed=""
while (($# > 0)); do
  case $1 in
    --out | --cases | --seed)
      [[ -n ${2-} ]] || die_usage "$1 needs a value."
      case $1 in
        --out) out=$2 ;;
        --cases) cases=$2 ;;
        --seed) seed=$2 ;;
      esac
      shift 2
      ;;
    *) die_usage "unknown argument: $1" ;;
  esac
done
[[ -n $out ]] || die_usage "--out is missing."
is_number "$cases" "$LEAST_CASES" "$MOST_CASES" ||
  die_usage "--cases must be a number from $LEAST_CASES to $MOST_CASES, not \"$cases\"."
if [[ -z $seed ]]; then
  seed=$(od -An -N4 -tu4 /dev/urandom | tr -d ' ')
fi
is_number "$seed" 0 "$MOST_SEED" ||
  die_usage "--seed must be a number from 0 to $MOST_SEED, not \"$seed\"."

mkdir -p -- "$out"
out=$(cd -- "$out" && pwd)
# So that files of an earlier run are not taken for this one's.
for name in "${GENERATORS[@]}"; do
  rm -f -- "${out:?}/${name:?}.jsonl" "${out:?}/${name:?}.count.json"
done

echo "Writing $cases cases per property with seed $seed to $out."
echo "The same cases again: bash scripts/ci/sanitiser-outputs.sh --cases $cases --seed $seed --out DIR"

cd "$ROOT"
# No file of failed seeds: proptest would run its cases before the new ones,
# and the seed above already repeats them all.
if ! RICH_TEXT_OUTPUTS_DIR=$out PROPTEST_CASES=$cases PROPTEST_RNG_SEED=$seed \
  PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 \
  cargo test --locked --test rich_text -- --exact "${PROPERTIES[@]}"; then
  echo "error: P1 failed, or its test did not build; see above." >&2
  exit 1
fi

# cargo also succeeds when no test has the names above.
for name in "${GENERATORS[@]}"; do
  if ! counted=$(jq -er --arg name "$name" --arg seed "$seed" --argjson cases "$cases" \
    'select(.generator == $name and .seed == $seed and .cases == $cases) | .lines' \
    "$out/$name.count.json"); then
    echo "error: the tests wrote no count of $name for this run; do the names in this script still match tests/rich_text/properties.rs?" >&2
    exit 1
  fi
  lines=$(wc -l <"$out/$name.jsonl")
  if ((counted != cases || lines != cases)); then
    echo "error: $name.jsonl has $lines lines and counts $counted, not $cases." >&2
    exit 1
  fi
done
echo "Wrote $cases cases each of: ${GENERATORS[*]}."
