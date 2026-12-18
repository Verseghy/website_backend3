#!/usr/bin/env bash
# install-browsers.sh: install Playwright's browsers and their system packages
# on a GitHub runner, also when its Ubuntu mirror is slow.
#
# Why this exists: the "E2E" and "Admin test" CI jobs (required contexts,
# ADR 0022 section 3) install about 190 Ubuntu packages, 138 MB, most of them
# for WebKit. On 2026-12-08 some runners' first mirror sent them at about
# 50 kB/s, and the jobs hit their time limits before a test ran. The image's
# second mirror was fast at that moment, but apt moves on only when a request
# fails, and it has no setting for a lowest acceptable speed.
#
# So the packages are first only downloaded, in attempts with a time limit:
#   - odd attempts use the runner's own mirror list, even ones the same list
#     without its first choice (`priority:1`). No other host is ever added, and
#     apt checks Ubuntu's signatures as always, whichever mirror answers;
#   - apt keeps what an attempt downloaded, so the next one goes on from
#     there, and a short first limit costs a slow runner little;
#   - download-only never starts dpkg, so the limit cannot stop an
#     installation half-way.
# Then `playwright install --with-deps` installs them from apt's cache and
# downloads the browsers. On a fast mirror the extra cost is a few seconds: a
# second `apt-get update` that finds nothing new.
#
# It needs apt to keep its downloads, as on the runners' virtual machines. A
# container base image deletes them after each `apt-get update`
# (/etc/apt/apt.conf.d/docker-clean), and the install would download them all
# again, with no limit. In a log, the install must say "Need to get 0 B/...".
#
# Rejected: measuring the mirrors first (on a slow runner the 14 MB package
# index came at 11 MB/s, and then the packages crawled); caching the .deb
# files (a cache goes stale with each Ubuntu update, and `apt-get update`
# still needs a mirror); a shorter package list kept here (it would have to
# follow every Playwright release).
#
# Usage, from admin/ (npx runs the Playwright that package-lock.json pins):
#   install-browsers.sh [--mirrors FILE] [--limits "SECONDS..."] BROWSER...
#
#   --mirrors FILE  apt's mirror list (default: /etc/apt/apt-mirrors.txt, which
#                   the runner image's sources name as mirror+file:)
#   --limits LIST   one time limit per download attempt, in seconds
#                   (default: "60 180 300"; a fast mirror needs about 15)
#
# It changes the machine's packages and mirror list: for CI runners only.
#
# Exit codes: 0 installed, 1 no attempt downloaded the packages, 2 usage
# error; otherwise the exit code of `playwright install`.
set -euo pipefail

die_usage() {
  echo "error: $*" >&2
  echo 'Usage: install-browsers.sh [--mirrors FILE] [--limits "SECONDS..."] BROWSER...' >&2
  exit 2
}

mirrors=/etc/apt/apt-mirrors.txt
limits=(60 180 300)
while [[ ${1-} == -* ]]; do
  case $1 in
    --mirrors)
      [[ -n ${2-} ]] || die_usage "--mirrors needs a file."
      mirrors=$2
      ;;
    --limits)
      [[ ${2-} =~ ^[1-9][0-9]*(\ [1-9][0-9]*)*$ ]] || die_usage "--limits needs whole seconds above 0, separated by single spaces."
      read -ra limits <<<"$2"
      ;;
    *) die_usage "unknown option '$1'." ;;
  esac
  shift 2
done
(($# > 0)) || die_usage "name at least one browser, for example chromium."

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# apt's sandbox user `_apt` must be able to read apt.conf.
chmod 755 "$work"
echo 'APT::Get::Download-Only "true";' >"$work/apt.conf"

# The two mirror lists. Without a second mirror every attempt uses the
# runner's own apt configuration: retrying still helps, so this is no error.
has_fallback=false
if [[ -f $mirrors ]]; then
  cp "$mirrors" "$work/all"
  grep -vw 'priority:1' "$mirrors" >"$work/fallback" || true
  if grep -q '^http' "$work/fallback" && ! cmp -s "$work/all" "$work/fallback"; then
    has_fallback=true
  fi
fi
if [[ $has_fallback == false ]]; then
  echo "::warning::$mirrors names no second mirror after a priority:1 one, so a slow mirror can only be retried. Compare scripts/ci/install-browsers.sh with the runner image."
fi

downloaded=false
for i in "${!limits[@]}"; do
  if [[ $has_fallback == true ]]; then
    list=all
    ((i % 2 == 0)) || list=fallback
    sudo cp "$work/$list" "$mirrors"
  fi
  echo "Download attempt $((i + 1)) of ${#limits[@]}, at most ${limits[i]} s."
  # As root, Playwright calls apt-get without a sudo of its own: APT_CONFIG
  # reaches apt, and `timeout` (also root) may signal the whole process group.
  # sudo resets PATH, which would hide setup-node's Node.js.
  status=0
  sudo env "PATH=$PATH" "APT_CONFIG=$work/apt.conf" \
    timeout --kill-after=10s "${limits[i]}s" \
    npx --no -- playwright install-deps "$@" || status=$?
  if ((status == 0)); then
    downloaded=true
    break
  fi
  echo "::warning::Download attempt $((i + 1)) of the browsers' system packages ended with exit code $status (124 and 137: over its ${limits[i]} s limit)."
done
if [[ $downloaded == false ]]; then
  echo "::error::No attempt downloaded the browsers' system packages; apt's output above says why. If the Ubuntu mirrors were slow or down, run the job again later."
  exit 1
fi

npx --no -- playwright install --with-deps "$@"
