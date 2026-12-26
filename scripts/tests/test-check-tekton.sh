#!/usr/bin/env bash
# Tests for scripts/ci/check-tekton.sh (ADR 0022 section 1, ADR 0145).
#
# The real .tekton/push.yaml must pass; copies of it with one invariant
# broken, for each of the two builds in turn, must fail: the nested timeouts,
# the image tag, the build arg, the strategy, the BuildRun fields that
# Shipwright forbids with an inline build spec (the overrides, a trigger and a
# named Build), and a failed build that fails the run. So must copies that
# break the order of the two builds, master-only triggering and the absence of
# a PR pipeline. One copy per build restores the BuildRun of the first PAC
# build (spec.timeout beside spec.build.spec), which the controller failed on
# 2026-10-24 with BuildRunBuildFieldOverrideForbidden.
# Run from the repository root:
#   bash scripts/tests/test-check-tekton.sh
# Needs mikefarah yq v4 and jq; no network access.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
SCRIPT="$ROOT/scripts/ci/check-tekton.sh"
REAL="$ROOT/.tekton/push.yaml"

tests_run=0
failures=0

# run_case NAME EXPECTED_EXIT [--contains TEXT] -- COMMAND...
# Runs COMMAND, compares its exit code and, optionally, looks for TEXT in its
# combined output. Prints one TAP-style line per case.
run_case() {
  local name=$1 expected=$2 needle=""
  shift 2
  if [[ ${1-} == --contains ]]; then
    needle=$2
    shift 2
  fi
  [[ ${1-} == -- ]] && shift
  local output status=0
  output=$("$@" 2>&1) || status=$?
  tests_run=$((tests_run + 1))
  if [[ $status -ne $expected ]]; then
    failures=$((failures + 1))
    printf 'not ok %d - %s (exit %d, expected %d)\n%s\n' "$tests_run" "$name" "$status" "$expected" "$output" | sed '2,$s/^/    # /'
  elif [[ -n $needle && $output != *"$needle"* ]]; then
    failures=$((failures + 1))
    printf 'not ok %d - %s (output lacks "%s")\n%s\n' "$tests_run" "$name" "$needle" "$output" | sed '2,$s/^/    # /'
  else
    printf 'ok %d - %s\n' "$tests_run" "$name"
  fi
}

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

# variant NAME SED_SCRIPT: copy the real push.yaml into a fresh fixture root,
# apply SED_SCRIPT to it, and print the root.
variant() {
  local dir="$WORK/$1"
  mkdir -p "$dir/.tekton"
  sed -e "$2" "$REAL" >"$dir/.tekton/push.yaml"
  if cmp -s "$REAL" "$dir/.tekton/push.yaml" && [[ $2 != 's/^$//' ]]; then
    echo "fixture '$1': the sed script changed nothing; the test is stale" >&2
    return 1
  fi
  printf '%s' "$dir"
}

run_case "the real .tekton/push.yaml passes" 0 --contains "Tekton OK" -- bash "$SCRIPT" --root "$ROOT"
run_case "an unchanged copy passes" 0 -- bash "$SCRIPT" --root "$(variant same 's/^$//')"

# Rules 3 and 4, for each of the two builds alike. Every case breaks the
# BuildRun or the task of one build only, and its message must name that task,
# so neither build is held less strictly than the other.
#
# build_cases TASK GENERATE_NAME DOCKERFILE IMAGE_TAG BUILD_TIMEOUT WAIT_TIMEOUT
#             TASK_TIMEOUT: the values are those of the real file.
build_cases() {
  local task=$1 generate_name=$2 dockerfile=$3 tag=$4 build_t=$5 wait_t=$6 task_t=$7
  # The sed address of the BuildRun's line, and the ones of the task's lines.
  local at="/\"generateName\":\"$generate_name\"/"
  local in="/- name: $task\$/,/exit 1; }\$/"

  # Rule 4: nested timeouts.
  # The innermost layer is spec.build.spec.timeout: another value there that
  # still nests passes, so the check reads that field and not spec.timeout.
  run_case "$task: a shorter spec.build.spec.timeout passes" 0 --contains "Tekton OK" -- \
    bash "$SCRIPT" --root "$(variant "$task-br-shorter" "$at s/,\"timeout\":\"$build_t\"}}}}/,\"timeout\":\"12m0s\"}}}}/")"
  run_case "$task: a BuildRun timeout equal to oc wait fails" 1 \
    --contains "$task: timeouts: BuildRun spec.build.spec.timeout ($wait_t) must be smaller than oc wait --timeout ($wait_t)" -- \
    bash "$SCRIPT" --root "$(variant "$task-br-equal" "$at s/\"timeout\":\"$build_t\"/\"timeout\":\"$wait_t\"/")"
  run_case "$task: oc wait longer than the task fails" 1 \
    --contains "$task: timeouts: oc wait --timeout (1h) must be smaller than task timeout ($task_t)" -- \
    bash "$SCRIPT" --root "$(variant "$task-wait-long" "$in s/--timeout=$wait_t/--timeout=1h/")"
  run_case "$task: a missing task timeout fails" 1 --contains "$task: timeouts: task timeout is missing" -- \
    bash "$SCRIPT" --root "$(variant "$task-task-missing" "$in { /timeout: '$task_t'/d }")"
  run_case "$task: a missing BuildRun timeout fails" 1 --contains "$task: timeouts: BuildRun spec.build.spec.timeout is missing" -- \
    bash "$SCRIPT" --root "$(variant "$task-br-missing" "$at s/,\"timeout\":\"$build_t\"}}}}/}}}}/")"
  run_case "$task: a missing oc wait timeout fails" 1 --contains "$task: timeouts: oc wait --timeout is missing" -- \
    bash "$SCRIPT" --root "$(variant "$task-wait-missing" "$in s/ --timeout=$wait_t//")"

  # Rule 3: the BuildRun.
  run_case "$task: a :latest image tag fails" 1 --contains "$task: BuildRun: output.image must be ghcr.io/verseghy/website_backend3:$tag" -- \
    bash "$SCRIPT" --root "$(variant "$task-latest" "$at s/website_backend3:$tag/website_backend3:latest/")"
  run_case "$task: a missing SOURCE_COMMIT build arg fails" 1 --contains "$task: BuildRun: paramValues build-args must include SOURCE_COMMIT={{ revision }}" -- \
    bash "$SCRIPT" --root "$(variant "$task-no-arg" "$at s/,{\"name\":\"build-args\",\"values\":\[{\"value\":\"SOURCE_COMMIT={{ revision }}\"}\]}//")"
  run_case "$task: the cluster buildah strategy fails" 1 --contains "$task: BuildRun: strategy must be {name: buildah-ubi9" -- \
    bash "$SCRIPT" --root "$(variant "$task-cluster-strategy" "$at s/\"name\":\"buildah-ubi9\",\"kind\":\"BuildStrategy\"/\"name\":\"buildah\",\"kind\":\"ClusterBuildStrategy\"/")"
  run_case "$task: a Dockerfile name fails" 1 --contains "$task: BuildRun: paramValues must set dockerfile=$dockerfile." -- \
    bash "$SCRIPT" --root "$(variant "$task-dockerfile" "$at s/\"value\":\"$dockerfile\"/\"value\":\"Dockerfile\"/")"
  run_case "$task: a wrong generateName fails" 1 --contains "$task: BuildRun: metadata.generateName must be $generate_name." -- \
    bash "$SCRIPT" --root "$(variant "$task-gen-name" "$at s/\"generateName\":\"$generate_name\"/\"generateName\":\"backend2-pac-\"/")"
  run_case "$task: another repository fails" 1 --contains "$task: BuildRun: source.git.url must be" -- \
    bash "$SCRIPT" --root "$(variant "$task-url" "$at s|https://github.com/Verseghy/website_backend3|https://github.com/example/website_backend3|")"
  run_case "$task: a pinned branch revision fails" 1 --contains "$task: BuildRun: source.git.revision" -- \
    bash "$SCRIPT" --root "$(variant "$task-revision" "$at s/\"revision\":\"{{ revision }}\"/\"revision\":\"master\"/")"
  run_case "$task: stepResources fail" 1 --contains "$task: BuildRun: stepResources must not be set" -- \
    bash "$SCRIPT" --root "$(variant "$task-step-resources" "$at s/,\"timeout\":\"$build_t\"}}}}/,\"timeout\":\"$build_t\",\"stepResources\":[]}}}}/")"
  run_case "$task: broken BuildRun JSON fails" 1 --contains "$task: the BuildRun in SCRIPT is not valid JSON" -- \
    bash "$SCRIPT" --root "$(variant "$task-bad-json" "$at s/\"kind\":\"BuildRun\",/\"kind\":\"BuildRun\"/")"
  run_case "$task: a SCRIPT without the BuildRun fails" 1 --contains "$task: SCRIPT does not start with BR=" -- \
    bash "$SCRIPT" --root "$(variant "$task-no-buildrun" "$at d")"
  run_case "$task: a task without a SCRIPT fails" 1 --contains "$task: the task has no SCRIPT parameter" -- \
    bash "$SCRIPT" --root "$(variant "$task-no-script" "$in s/- name: SCRIPT/- name: ARGS/")"

  # Rule 3: a build that failed fails the run. Each entry is "fixture~what the
  # SCRIPT does~sed command", and each of them can leave the run green after a
  # failed build.
  # shellcheck disable=SC2016 # the variables are the SCRIPT's
  local -a hiding=(
    'goes-on~reports a failed build and goes on~s/; exit 1; }$/; }/'
    'exits-first~exits with 0 before it exits with 1~s/; exit 1; }$/; exit 0; exit 1; }/'
    'wait-exits~exits with 0 after a wait that timed out~s/^ *oc wait .*/& || exit 0/'
    'made-up~sets the verdict itself~s/succeeded=$(oc get .*/succeeded=True/'
    'other-status~reads another condition~s/=="Succeeded")].status/=="Ready")].status/'
    'exits-early~exits with 0 after it made the BuildRun~s/^ *echo "==> Created .*/&; exit 0/'
    'trap~turns every exit into 0~s/^\( *\)echo "==> Succeeded=.*/&\n\1trap "exit 0" EXIT/'
  )
  local entry fixture what change
  for entry in "${hiding[@]}"; do
    IFS='~' read -r fixture what change <<<"$entry"
    run_case "$task: a SCRIPT that $what fails" 1 --contains "$task: SCRIPT must go on after BR= with exactly these lines" -- \
      bash "$SCRIPT" --root "$(variant "$task-$fixture" "$in { $change }")"
  done
  run_case "$task: a SCRIPT that exits with 0 before the BuildRun fails" 1 --contains "$task: SCRIPT does not start with BR=" -- \
    bash "$SCRIPT" --root "$(variant "$task-exits-at-once" "$at s/^ */&exit 0\n&/")"
  local field
  for field in 'onError: continue' 'retries: 1' 'when: []'; do
    run_case "$task: ${field%%:*} fails" 1 --contains "$task: ${field%%:*} must not be set" -- \
      bash "$SCRIPT" --root "$(variant "$task-${field%%:*}" "s/^      - name: $task\$/&\\n        $field/")"
  done

  # Rule 3: no BuildRun-level override next to the inline build spec.
  # Regression: the BuildRun of the first PAC build, with the timeout it had
  # then (1h30m0s) in spec.timeout beside spec.build.spec instead of inside it.
  # The fixture is made once, before the two cases that read it, so neither
  # depends on the other; under set -e a stale sed script stops the run here.
  local spec='"spec":{"build":{"spec":{' br_override
  br_override=$(variant "$task-br-override" "$at { s/$spec/\"spec\":{\"timeout\":\"1h30m0s\",\"build\":{\"spec\":{/; s/,\"timeout\":\"$build_t\"}}}}/}}}}/ }")
  run_case "$task: spec.timeout beside spec.build.spec (the first PAC build) fails" 1 \
    --contains "$task: BuildRun: spec.timeout must not be set next to the inline spec.build.spec; Shipwright fails such a BuildRun with reason BuildRunBuildFieldOverrideForbidden: \"cannot use 'timeout' override and 'buildSpec' simultaneously\"" -- \
    bash "$SCRIPT" --root "$br_override"
  run_case "$task: the first PAC build's BuildRun also lacks the innermost timeout" 1 --contains "BuildRun spec.build.spec.timeout is missing" -- \
    bash "$SCRIPT" --root "$br_override"
  run_case "$task: spec.timeout fails even beside a valid spec.build.spec.timeout" 1 --contains "cannot use 'timeout' override and 'buildSpec' simultaneously" -- \
    bash "$SCRIPT" --root "$(variant "$task-br-both" "$at s/$spec/\"spec\":{\"timeout\":\"1h30m0s\",\"build\":{\"spec\":{/")"

  # The other overrides Shipwright rejects next to spec.build.spec, one copy
  # each. Each entry is "fixture|JSON to insert|Shipwright's message"; the JSON
  # lands at the start of the BuildRun spec, beside spec.build.
  local -a overrides=(
    "ovr-output|\"output\":{\"image\":\"ghcr.io/verseghy/website_backend3:latest\"},|cannot use 'output' override and 'buildSpec' simultaneously"
    "ovr-params|\"paramValues\":[{\"name\":\"dockerfile\",\"value\":\"Containerfile\"}],|cannot use 'paramValues' override and 'buildSpec' simultaneously"
    "ovr-env|\"env\":[{\"name\":\"A\",\"value\":\"b\"}],|cannot use 'env' override and 'buildSpec' simultaneously"
    "ovr-node-selector|\"nodeSelector\":{\"kubernetes.io/arch\":\"amd64\"},|cannot use 'nodeSelector' override and 'buildSpec' simultaneously"
    "ovr-tolerations|\"tolerations\":[{\"key\":\"a\",\"operator\":\"Exists\"}],|cannot use 'tolerations' override and 'buildSpec' simultaneously"
    "ovr-scheduler|\"schedulerName\":\"default-scheduler\",|cannot use 'schedulerName' override and 'buildSpec' simultaneously"
    "ovr-runtime-class|\"runtimeClassName\":\"runc\",|cannot use 'runtimeClassName' override and 'buildSpec' simultaneously"
  )
  local insert message
  for entry in "${overrides[@]}"; do
    IFS='|' read -r fixture insert message <<<"$entry"
    run_case "$task: ${fixture#ovr-} beside spec.build.spec fails" 1 --contains "$message" -- \
      bash "$SCRIPT" --root "$(variant "$task-$fixture" "$at s|$spec|\"spec\":{$insert\"build\":{\"spec\":{|")"
  done
  # A trigger is rejected from inside the inline build spec, so its fixture puts
  # it there and the message says "in", not "next to".
  run_case "$task: trigger inside spec.build.spec fails" 1 \
    --contains "$task: BuildRun: spec.build.spec.trigger must not be set in a BuildRun's inline build spec; Shipwright fails such a BuildRun with reason BuildRunBuildFieldOverrideForbidden: \"cannot use 'triggers' override in the 'BuildRun', only allowed in the 'Build'\"" -- \
    bash "$SCRIPT" --root "$(variant "$task-ovr-trigger" "$at s/$spec/&\"trigger\":{\"when\":[]},/")"
  # A Build named in spec.build.name beside the inline spec is ambiguous, a
  # different reason from the overrides; admission accepts it too.
  run_case "$task: spec.build.name beside spec.build.spec fails" 1 \
    --contains "$task: BuildRun: spec.build.name must not be set next to the inline spec.build.spec; Shipwright fails such a BuildRun with reason BuildRunAmbiguousBuild: \"fields 'buildRef' and 'buildSpec' are mutually exclusive\"" -- \
    bash "$SCRIPT" --root "$(variant "$task-build-name" "$at s/$spec/\"spec\":{\"build\":{\"name\":\"backend3\",\"spec\":{/")"
  # Shipwright rejects a list or map override only when it is non-empty, and the
  # check mirrors that, so its message never claims a rejection that does not
  # happen.
  run_case "$task: an empty spec.env list passes, as Shipwright accepts it" 0 --contains "Tekton OK" -- \
    bash "$SCRIPT" --root "$(variant "$task-ovr-env-empty" "$at s/$spec/\"spec\":{\"env\":[],\"build\":{\"spec\":{/")"
}
build_cases trigger-shipwright-build backend3-pac- Containerfile \
  '{{ revision }}' 30m0s 40m 45m0s
build_cases trigger-editor-check-build backend3-editor-check-pac- Containerfile.editor-check \
  'editor-check-{{ revision }}' 15m0s 25m 30m0s

# Rule 3: the tags that Image Updater must take, and must not take.
run_case "the backend3 image under another tag fails with the updater's rule" 1 --contains "Image Updater only accepts full commit SHA tags" -- \
  bash "$SCRIPT" --root "$(variant server-tag '/"generateName":"backend3-pac-"/ s/website_backend3:{{ revision }}/website_backend3:v1/')"
run_case "the editor check's image under the backend3 image's tag fails" 1 --contains "Image Updater must not take it for a backend3 image" -- \
  bash "$SCRIPT" --root "$(variant editor-check-tag 's/website_backend3:editor-check-{{ revision }}/website_backend3:{{ revision }}/')"

# Rule 3: the two tasks and their order.
run_case "a pipeline without the editor check's task fails" 1 --contains "must be trigger-shipwright-build and then trigger-editor-check-build" -- \
  bash "$SCRIPT" --root "$(variant one-task '/- name: trigger-editor-check-build/,/exit 1; }/d')"
run_case "a third task fails" 1 --contains "must be trigger-shipwright-build and then trigger-editor-check-build" -- \
  bash "$SCRIPT" --root "$(variant third-task '$ a\      - name: another\n        params: []')"
run_case "the editor check's build beside the backend3 build fails" 1 --contains "trigger-editor-check-build must have runAfter: [trigger-shipwright-build]" -- \
  bash "$SCRIPT" --root "$(variant parallel '/^        runAfter:$/,/^          - trigger-shipwright-build$/d')"
run_case "a backend3 build that waits for the other fails" 1 --contains "trigger-shipwright-build must have no runAfter" -- \
  bash "$SCRIPT" --root "$(variant server-waits 's/^      - name: trigger-shipwright-build$/&\n        runAfter: [trigger-editor-check-build]/')"
run_case "a finally task fails" 1 --contains "spec.pipelineSpec.finally must not be set" -- \
  bash "$SCRIPT" --root "$(variant finally 's/^    tasks:$/    finally: [{"name": "report"}]\n&/')"

# Rule 4: the PipelineRun holds both tasks, one after the other.
# 61m0s against 1h30m0s compares minutes with hours, so this case also fails
# when the check misreads the minutes of a duration: the real file's values
# keep their order even if a minute counted as a second.
run_case "tasks that together are longer than the PipelineRun fail" 1 \
  --contains "the task timeouts together (91m) must be smaller than PipelineRun timeouts.pipeline (1h30m0s)" -- \
  bash "$SCRIPT" --root "$(variant task-long "s/timeout: '45m0s'/timeout: '61m0s'/")"
run_case "a PipelineRun timeout equal to both tasks fails" 1 \
  --contains "the task timeouts together (75m) must be smaller than PipelineRun timeouts.pipeline (1h15m0s)" -- \
  bash "$SCRIPT" --root "$(variant pipe-equal "s/pipeline: '1h30m0s'/pipeline: '1h15m0s'/")"
for layer in tasks finally; do
  run_case "a $layer timeout of the PipelineRun fails" 1 \
    --contains "PipelineRun spec.timeouts must set pipeline alone" -- \
    bash "$SCRIPT" --root "$(variant "pipe-$layer" "s/^    pipeline: '1h30m0s'/&\n    $layer: '50m0s'/")"
done
run_case "a missing pipeline timeout fails" 1 --contains "PipelineRun timeouts.pipeline is missing" -- \
  bash "$SCRIPT" --root "$(variant pipe-missing "s/pipeline: '1h30m0s'/finally: '1h30m0s'/")"

# Rule 2: PipelineRun triggers.
run_case "a main target branch fails" 1 --contains "on-target-branch must be '[master]'" -- \
  bash "$SCRIPT" --root "$(variant main "s/on-target-branch: '\[master\]'/on-target-branch: '[main]'/")"
run_case "a pull_request event fails" 1 --contains "on-event must be '[push]'" -- \
  bash "$SCRIPT" --root "$(variant pr-event "s/on-event: '\[push\]'/on-event: '[pull_request]'/")"
run_case "a renamed PipelineRun fails" 1 --contains "build-backend3" -- \
  bash "$SCRIPT" --root "$(variant name 's/name: build-backend3/name: build-backend2/')"
run_case "a missing no-eviction annotation fails" 1 --contains "prefer-no-eviction must be 'true'" -- \
  bash "$SCRIPT" --root "$(variant evictable '/^    descheduler\.alpha\.kubernetes\.io\/prefer-no-eviction:/d')"

# Rule 1: only push.yaml.
dir=$(variant with-pr 's/^$//')
cp "$dir/.tekton/push.yaml" "$dir/.tekton/pull-request.yaml"
run_case "a .tekton/pull-request.yaml fails" 1 --contains "must hold only push.yaml" -- bash "$SCRIPT" --root "$dir"
mkdir -p "$WORK/no-push/.tekton"
run_case "a .tekton/ without push.yaml fails" 1 --contains "found: none" -- bash "$SCRIPT" --root "$WORK/no-push"
run_case "a root without .tekton/ is a usage error" 2 --contains "does not exist" -- bash "$SCRIPT" --root "$WORK"

echo "1..$tests_run"
if ((failures > 0)); then
  echo "# $failures of $tests_run test(s) failed: $(basename "$0")"
  exit 1
fi
echo "# all $tests_run tests passed: $(basename "$0")"
