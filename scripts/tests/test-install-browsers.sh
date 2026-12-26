#!/usr/bin/env bash
# Tests for scripts/ci/install-browsers.sh (the browser install of the "E2E"
# and "Admin test" CI jobs).
#
# `sudo` and `npx` are stubs, first on PATH: nothing is installed and no
# mirror is contacted. The npx stub logs each Playwright command with its user
# and the mirrors that apt would see at that moment, and behaves as the case's
# plan says. `timeout` is the real one. Run from the repository root:
#   bash scripts/tests/test-install-browsers.sh
# Needs no network access.
# The stubs are single-quoted: their `$` is for the stub, not this script.
# shellcheck disable=SC2016
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
SCRIPT="$ROOT/scripts/ci/install-browsers.sh"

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
trap 'rm -rf "$WORK"' EXIT
mkdir "$WORK/bin" "$WORK/root-bin"

# Like the real one, the sudo stub drops the caller's environment and PATH (only
# the npx stub's own variables stay). So the cases fail if APT_CONFIG no longer
# reaches apt, which would then run dpkg under the time limit, or if root no
# longer finds setup-node's npx. The npx in root's PATH only fails: without it,
# such a mistake could start the machine's real npx.
cat >"$WORK/bin/sudo" <<'STUB'
#!/usr/bin/env bash
exec env -i PATH="${CALLS%/*}/root-bin:/usr/bin:/bin" AS_ROOT=1 PLAN="$PLAN" CALLS="$CALLS" \
  MIRRORS="$MIRRORS" FINAL_STATUS="$FINAL_STATUS" "$@"
STUB
printf '#!/usr/bin/env bash\nexit 98\n' >"$WORK/root-bin/npx"

# The plan has one word per install-deps call: ok, fail or slow (runs into the
# time limit). The final `playwright install` exits with $FINAL_STATUS.
cat >"$WORK/bin/npx" <<'STUB'
#!/usr/bin/env bash
[[ "$1 $2 $3" == "--no -- playwright" ]] || { echo "npx stub: unexpected $*" >&2; exit 99; }
shift 3
user=runner
if [[ -n ${AS_ROOT-} ]]; then user=root; fi
mode=install
if [[ -n ${APT_CONFIG-} ]]; then mode=$(cat "$APT_CONFIG"); fi
hosts=$(sed -E 's#^https?://([^/]+)/.*#\1#' "$MIRRORS" 2>/dev/null | paste -sd, -)
echo "$user: $* | $mode | $hosts" >>"$CALLS"
[[ $1 == install-deps ]] || exit "$FINAL_STATUS"
read -r step rest <"$PLAN"
echo "$rest" >"$PLAN"
case $step in
  ok) exit 0 ;;
  fail) exit 1 ;;
  slow) sleep 30 ;;
  *) echo "npx stub: no step left in the plan" >&2; exit 99 ;;
esac
STUB
chmod +x "$WORK/bin/sudo" "$WORK/bin/npx" "$WORK/root-bin/npx"

# The list that the ubuntu-24.04 runner image writes.
IMAGE_MIRRORS=$'http://azure.example/ubuntu/\tpriority:1\nhttps://archive.example/ubuntu/\tpriority:2\nhttps://security.example/ubuntu/\tpriority:3\n'

# run PLAN MIRRORS [ARG...]: run the script with the stubs. MIRRORS is the
# mirror list's content; `none` means no such file. Sets output, status and
# calls (the npx log).
run() {
  printf '%s\n' "$1" >"$WORK/plan"
  rm -f "$WORK/mirrors"
  [[ $2 == none ]] || printf '%s' "$2" >"$WORK/mirrors"
  : >"$WORK/calls"
  shift 2
  status=0
  output=$(env -u APT_CONFIG PATH="$WORK/bin:$PATH" PLAN="$WORK/plan" CALLS="$WORK/calls" \
    MIRRORS="$WORK/mirrors" FINAL_STATUS="${FINAL_STATUS-0}" \
    bash "$SCRIPT" --mirrors "$WORK/mirrors" "$@" 2>&1) || status=$?
  calls=$(<"$WORK/calls")
}

DOWNLOAD='APT::Get::Download-Only "true";'
ALL=azure.example,archive.example,security.example
FALLBACK=archive.example,security.example

run "ok" "$IMAGE_MIRRORS" chromium webkit
check "a fast mirror: exit code" 0 "$status"
check "a fast mirror: one download, then the install, with the image's mirrors" \
  "root: install-deps chromium webkit | $DOWNLOAD | $ALL
runner: install --with-deps chromium webkit | install | $ALL" "$calls"
check "a fast mirror: no warning" "" "$(grep '^::' <<<"$output" || true)"

run "slow ok" "$IMAGE_MIRRORS" --limits "1 20" chromium
check "a slow mirror: exit code" 0 "$status"
check "a slow mirror: the next attempt and the install leave it out" \
  "root: install-deps chromium | $DOWNLOAD | $ALL
root: install-deps chromium | $DOWNLOAD | $FALLBACK
runner: install --with-deps chromium | install | $FALLBACK" "$calls"
check_has "a slow mirror: the warning names the limit" "attempt 1 of the browsers' system packages ended with exit code 124 (124 and 137: over its 1 s limit)"

run "fail fail ok" "$IMAGE_MIRRORS" chromium
check "two failures: the default limits allow a third attempt, with every mirror again" \
  "root: install-deps chromium | $DOWNLOAD | $ALL
root: install-deps chromium | $DOWNLOAD | $FALLBACK
root: install-deps chromium | $DOWNLOAD | $ALL
runner: install --with-deps chromium | install | $ALL" "$calls"

run "fail fail fail" "$IMAGE_MIRRORS" chromium
check "no attempt succeeds: exit code" 1 "$status"
check "no attempt succeeds: three downloads and no install" 3 "$(wc -l <"$WORK/calls")"
for attempt in "1 of 3, at most 60 s." "2 of 3, at most 180 s." "3 of 3, at most 300 s."; do
  check_has "the default limits: $attempt" "Download attempt $attempt"
done
check_has "no attempt succeeds: the error says what to do" "::error::No attempt downloaded the browsers' system packages"

FINAL_STATUS=7 run "ok" "$IMAGE_MIRRORS" chromium
check "a failed install fails the script" 7 "$status"

# Runner images that list their mirrors in another way: retry, and say so.
single=$'https://archive.example/ubuntu/\tpriority:1\n'
run "fail ok" "$single" chromium
check "a single mirror is retried, never removed" "$single" "$(cat "$WORK/mirrors")"$'\n'
check_has "a single mirror: warning" "names no second mirror"
unranked=$'https://archive.example/ubuntu/\tpriority:2\nhttps://security.example/ubuntu/\tpriority:10\n'
run "fail ok" "$unranked" chromium
check "a list without priority:1 stays whole" "$unranked" "$(cat "$WORK/mirrors")"$'\n'
check_has "a list without priority:1: warning" "names no second mirror"
run "fail ok" none chromium
check "no mirror list: exit code" 0 "$status"
check "no mirror list: none is written" "no" "$([[ -e $WORK/mirrors ]] && echo yes || echo no)"
check_has "no mirror list: warning" "names no second mirror"

# Usage errors, before anything runs.
for args in "" "--bogus x chromium" "--limits" "--limits 0 chromium" "--limits 1m chromium" "--mirrors"; do
  # shellcheck disable=SC2086 # the words are separate arguments.
  run "ok" "$IMAGE_MIRRORS" $args
  check "usage error: '$args'" "2 " "$status $calls"
done

# Every job must use the script: a plain `playwright install` has no limit.
workflows="$ROOT/.github/workflows"
check "ci.yml installs the three browsers with the script, in two jobs" 2 \
  "$(grep -cE '^ +run: bash \.\./scripts/ci/install-browsers\.sh chromium firefox webkit$' "$workflows/ci.yml")"
check "the scheduled workflows install theirs with the script" \
  $'chromium firefox webkit\nchromium' \
  "$(sed -nE 's#^ +run: bash \.\./scripts/ci/install-browsers\.sh (.*)$#\1#p' "$workflows"/{rich-text-nightly,site-drift}.yml)"
check "no workflow runs playwright install itself" "" \
  "$(grep -nE '^[^#]*playwright install' "$workflows"/*.yml || true)"

echo "1..$tests_run"
if ((failures > 0)); then
  echo "# $failures of $tests_run test(s) failed: $(basename "$0")"
  exit 1
fi
echo "# all $tests_run tests passed: $(basename "$0")"
