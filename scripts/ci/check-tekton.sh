#!/usr/bin/env bash
# check-tekton.sh: check the invariants of the PAC master build.
#
# Why this exists: .tekton/push.yaml is the only production delivery path
# (ADR 0022 section 1), and a mistake in it shows up only after a merge, when
# PAC runs it on the hub. Its rules are easy to break by hand: the image tag
# must be the commit SHA, the four timeouts must nest, the inline build spec
# takes no BuildRun-level overrides (admission accepts them; the Shipwright
# controller then fails the BuildRun), the small image of the editor's check
# must never hold up or break the backend3 image (ADR 0145), and there must be
# no PR build. scripts/tests/test-check-tekton.sh runs this script against the real
# file, so the "Test" CI job enforces it on every pull request.
#
# Rules (ADR 0022 section 1, ADR 0145 sections 2 and 3):
#   1. .tekton/ holds exactly one pipeline file, push.yaml (no
#      pull-request.yaml: PR builds would queue with master builds behind
#      `concurrency_limit: 1`).
#   2. push.yaml is a tekton.dev/v1 PipelineRun named build-backend3 that runs
#      only on push events to master, and whose pods the hub's descheduler
#      leaves alone (annotation prefer-no-eviction).
#   3. It has exactly two tasks, trigger-shipwright-build and then
#      trigger-editor-check-build, which runs after the first one alone. So the
#      backend3 image waits for nothing and is pushed before the small one
#      starts. Neither task has a `when`, `onError` or `retries`, there is no
#      `finally` task, and after the line that creates its BuildRun each SCRIPT is
#      SCRIPT_REST below, word for word, which exits with 1 unless the BuildRun
#      succeeded: a build that failed always fails the run.
#      Each SCRIPT creates a Shipwright BuildRun with source revision
#      {{ revision }} of https://github.com/Verseghy/website_backend3, strategy
#      buildah-ubi9 of kind BuildStrategy, the build arg
#      SOURCE_COMMIT={{ revision }}, no stepResources, and
#        - the first: generateName backend3-pac-, dockerfile=Containerfile and
#          output ghcr.io/verseghy/website_backend3:{{ revision }};
#        - the second: generateName backend3-editor-check-pac-,
#          dockerfile=Containerfile.editor-check and output
#          ghcr.io/verseghy/website_backend3:editor-check-{{ revision }}, a tag
#          that Image Updater does not take for a backend3 image.
#      Because the build spec is inline (spec.build.spec), the BuildRun names
#      no Build (spec.build.name), sets none of Shipwright's BuildRun-level
#      overrides of a referenced Build (spec.timeout, spec.output,
#      spec.paramValues, spec.env, spec.nodeSelector, spec.tolerations,
#      spec.schedulerName, spec.runtimeClassName) and no
#      spec.build.spec.trigger.
#   4. Each timeout is set and strictly larger than what is inside it: in each
#      task, BuildRun spec.build.spec.timeout < oc wait --timeout < task
#      timeout, and both task timeouts together, because the tasks run one
#      after the other, < PipelineRun timeouts.pipeline. Its timeouts.tasks and
#      timeouts.finally are not set: each would be one more layer.
#
# Usage: check-tekton.sh [--root DIR]   (default: the current directory)
#
# Exit codes: 0 compliant, 1 at least one violation, 2 usage error.
set -euo pipefail

readonly REPO_URL='https://github.com/Verseghy/website_backend3'
readonly PACKAGE='ghcr.io/verseghy/website_backend3'
readonly SERVER_TASK=trigger-shipwright-build
readonly EDITOR_CHECK_TASK=trigger-editor-check-build
# What a SCRIPT does after its first line, which creates the BuildRun $BR. WAIT
# stands for the timeout, the one part in which the two tasks differ. It is
# compared as text, because a pattern lets through a word that hides a failed
# build, such as `|| exit 0`.
SCRIPT_REST=$(
  cat <<'EOF'
echo "==> Created $BR (revision {{ revision }})"
oc wait --for=jsonpath='{.status.completionTime}' "$BR" --timeout=WAIT
succeeded=$(oc get "$BR" -o jsonpath='{.status.conditions[?(@.type=="Succeeded")].status}')
echo "==> Succeeded=$succeeded"
[ "$succeeded" = True ] || { oc get "$BR" -o jsonpath='{.status.conditions[?(@.type=="Succeeded")].message}{"\n"}'; exit 1; }
EOF
)
readonly SCRIPT_REST

usage() {
  echo "Usage: check-tekton.sh [--root DIR]   (default: the current directory)"
}

die_usage() {
  echo "error: $*" >&2
  exit 2
}

problems=()
# The task that the functions below look at, which starts their messages.
TASK=""
# The sum of the tasks' timeouts in seconds; "" once one of them is unreadable.
TASKS_SECONDS=0
# The BuildRun object embedded in the task SCRIPT, as compact JSON. PAC's
# `{{ revision }}` placeholder only appears inside JSON strings, so the text
# parses as is.
BUILDRUN_JSON=""

# problem MESSAGE: record one violation, of the task TASK if there is one.
problem() {
  problems+=("${TASK:+$TASK: }$1")
}

# buildrun_get EXPR: print the jq EXPR of BUILDRUN_JSON as text ("" when
# null or absent).
buildrun_get() {
  printf '%s' "$BUILDRUN_JSON" | jq -r "($1) // \"\" | tostring"
}

# duration_seconds DURATION: print a Go duration such as 1h30m0s, 100m or
# 90s in seconds; print nothing for anything else.
duration_seconds() {
  local d=$1
  [[ -n $d && $d =~ ^(([0-9]+)h)?(([0-9]+)m)?(([0-9]+)s)?$ ]] || return 0
  printf '%d' $((10#${BASH_REMATCH[2]:-0} * 3600 + 10#${BASH_REMATCH[4]:-0} * 60 + 10#${BASH_REMATCH[6]:-0}))
}

# yq_get FILE EXPR: print the scalar EXPR selects in FILE ("" when absent).
yq_get() {
  yq -r "($2) // \"\"" "$1"
}

# shipwright_rejects TEST WHAT REASON MESSAGE HINT: record a violation when
# the jq boolean TEST is true for BUILDRUN_JSON.
#   TEST     jq expression that mirrors Shipwright's own condition (a pointer
#            field is set, or a list or map is non-empty), so this check
#            rejects exactly what the controller rejects.
#   WHAT     the clause that names the offending field and where it is.
#   REASON   Shipwright's condition reason, such as
#            BuildRunBuildFieldOverrideForbidden.
#   MESSAGE  Shipwright's condition message, verbatim, so the CI output can
#            be matched against a failed BuildRun's status.
#   HINT     what to write instead.
shipwright_rejects() {
  local test=$1 what=$2 reason=$3 message=$4 hint=$5
  if [[ $(buildrun_get "$test") == true ]]; then
    problem "BuildRun: $what; Shipwright fails such a BuildRun with reason $reason: \"$message\". $hint"
  fi
}

# forbid_override TEST FIELD MESSAGE HINT: shipwright_rejects for a
# BuildRun-level FIELD that overrides a referenced Build, which Shipwright
# rejects with reason BuildRunBuildFieldOverrideForbidden. TEST, MESSAGE and
# HINT are as for shipwright_rejects; FIELD is the field path to name.
forbid_override() {
  local test=$1 field=$2 message=$3 hint=$4
  shipwright_rejects "$test" "$field must not be set next to the inline spec.build.spec" \
    BuildRunBuildFieldOverrideForbidden "$message" "$hint"
}

# check_inline_overrides: apply the last sentence of rule 3.
#
# Why: a BuildRun's spec.timeout, spec.output, spec.paramValues and the other
# fields below override the values of a Build it references by name. With an
# inline spec.build.spec there is nothing to override, and the Shipwright
# controller fails the BuildRun at once, before any build pod exists. Naming a
# Build in spec.build.name beside the inline spec fails the same way, as an
# ambiguous build. The CRD schema and the Shipwright conversion webhook accept
# all of these (oc create --dry-run=server passes), so only this check catches
# the mistake before the merge. The first PAC build of backend3 failed this
# way on 2026-10-24, on Builds for Red Hat OpenShift 1.8.2, with spec.timeout.
#
# The conditions, reasons and messages are those that BuildRunFields in
# pkg/validate/validate.go returns for a BuildRun with spec.build.spec set, in
# the Shipwright source that the 1.8.2 controller image is built from
# (redhat-openshift-builds/shipwright-io-build@99ba109). Two of its results
# are not repeated here: stepResources, because rule 3 already rejects it at
# every level of the BuildRun, and BuildRunNoRefOrSpec (neither name nor
# spec), because without an inline spec the source and strategy checks of
# rule 3 already fail.
check_inline_overrides() {
  [[ $(buildrun_get '.spec.build.spec != null') == true ]] || return 0
  local inside="Set it inside spec.build.spec instead."
  shipwright_rejects '.spec.build.name != null' \
    "spec.build.name must not be set next to the inline spec.build.spec" \
    BuildRunAmbiguousBuild "fields 'buildRef' and 'buildSpec' are mutually exclusive" \
    "Remove it; this BuildRun builds from its inline spec, not from a Build object."
  forbid_override '.spec.timeout != null' spec.timeout \
    "cannot use 'timeout' override and 'buildSpec' simultaneously" \
    "Set the build timeout in spec.build.spec.timeout instead (ADR 0022 section 1)."
  forbid_override '.spec.output != null' spec.output \
    "cannot use 'output' override and 'buildSpec' simultaneously" "$inside"
  forbid_override '(.spec.paramValues // [] | length) > 0' spec.paramValues \
    "cannot use 'paramValues' override and 'buildSpec' simultaneously" "$inside"
  forbid_override '(.spec.env // [] | length) > 0' spec.env \
    "cannot use 'env' override and 'buildSpec' simultaneously" "$inside"
  # The trigger sits inside the inline spec, not beside it, so it gets its own
  # wording; the reason is the same override reason.
  shipwright_rejects '.spec.build.spec.trigger != null' \
    "spec.build.spec.trigger must not be set in a BuildRun's inline build spec" \
    BuildRunBuildFieldOverrideForbidden \
    "cannot use 'triggers' override in the 'BuildRun', only allowed in the 'Build'" \
    "Remove it; PAC already triggers this build."
  forbid_override '(.spec.nodeSelector // {} | length) > 0' spec.nodeSelector \
    "cannot use 'nodeSelector' override and 'buildSpec' simultaneously" "$inside"
  forbid_override '(.spec.tolerations // [] | length) > 0' spec.tolerations \
    "cannot use 'tolerations' override and 'buildSpec' simultaneously" "$inside"
  forbid_override '.spec.schedulerName != null' spec.schedulerName \
    "cannot use 'schedulerName' override and 'buildSpec' simultaneously" "$inside"
  forbid_override '.spec.runtimeClassName != null' spec.runtimeClassName \
    "cannot use 'runtimeClassName' override and 'buildSpec' simultaneously" "$inside"
}

# check_push_yaml FILE: apply rules 2-4 to the PipelineRun in FILE.
check_push_yaml() {
  local file=$1
  if ! yq 'true' "$file" >/dev/null 2>&1; then
    problem ".tekton/push.yaml is not valid YAML."
    return
  fi

  [[ $(yq_get "$file" .apiVersion) == tekton.dev/v1 ]] || problem "push.yaml: apiVersion must be tekton.dev/v1."
  [[ $(yq_get "$file" .kind) == PipelineRun ]] || problem "push.yaml: kind must be PipelineRun."
  [[ $(yq_get "$file" .metadata.name) == build-backend3 ]] || problem "push.yaml: metadata.name must be build-backend3."
  [[ $(yq_get "$file" '.metadata.annotations["pipelinesascode.tekton.dev/on-event"]') == '[push]' ]] ||
    problem "push.yaml: annotation pipelinesascode.tekton.dev/on-event must be '[push]' (master builds only)."
  [[ $(yq_get "$file" '.metadata.annotations["pipelinesascode.tekton.dev/on-target-branch"]') == '[master]' ]] ||
    problem "push.yaml: annotation pipelinesascode.tekton.dev/on-target-branch must be '[master]'."
  [[ $(yq_get "$file" '.metadata.annotations["descheduler.alpha.kubernetes.io/prefer-no-eviction"]') == true ]] ||
    problem "push.yaml: annotation descheduler.alpha.kubernetes.io/prefer-no-eviction must be 'true' (the hub's descheduler would evict the pod that waits for the build)."

  # Rule 3: the tasks and their order.
  local tasks
  tasks=$(yq -o json -I 0 '[.spec.pipelineSpec.tasks[].name]' "$file")
  if [[ $tasks != "[\"$SERVER_TASK\",\"$EDITOR_CHECK_TASK\"]" ]]; then
    problem "push.yaml: spec.pipelineSpec.tasks must be $SERVER_TASK and then $EDITOR_CHECK_TASK (found $tasks)."
    return
  fi
  [[ $(yq '.spec.pipelineSpec.finally // [] | length' "$file") == 0 ]] ||
    problem "push.yaml: spec.pipelineSpec.finally must not be set; its tasks would run after a failed backend3 build too."
  [[ $(yq '.spec.pipelineSpec.tasks[0] | has("runAfter")' "$file") == false ]] ||
    problem "push.yaml: $SERVER_TASK must have no runAfter; the backend3 image waits for nothing (ADR 0145 section 3)."
  [[ $(yq -o json -I 0 '.spec.pipelineSpec.tasks[1].runAfter' "$file") == "[\"$SERVER_TASK\"]" ]] ||
    problem "push.yaml: $EDITOR_CHECK_TASK must have runAfter: [$SERVER_TASK], so that the backend3 image comes first (ADR 0145 section 3)."

  check_task "$file" 0 backend3-pac- Containerfile "$PACKAGE:{{ revision }}" \
    "Image Updater only accepts full commit SHA tags."
  check_task "$file" 1 backend3-editor-check-pac- Containerfile.editor-check "$PACKAGE:editor-check-{{ revision }}" \
    "Image Updater must not take it for a backend3 image (ADR 0145 section 2)."

  # Rule 4, the outermost layer: the tasks run one after the other.
  [[ $(yq '.spec.timeouts // {} | del(.pipeline) | length' "$file") == 0 ]] ||
    problem "timeouts: PipelineRun spec.timeouts must set pipeline alone; tasks or finally would be one more layer, which nothing compares with the others."
  local pipe_t pipe_secs
  pipe_t=$(yq_get "$file" '.spec.timeouts.pipeline')
  pipe_secs=$(duration_seconds "$pipe_t")
  if [[ -z $pipe_secs ]]; then
    problem "timeouts: PipelineRun timeouts.pipeline is missing or not a duration such as 1h30m0s (found '$pipe_t')."
  elif [[ -n $TASKS_SECONDS ]] && ((TASKS_SECONDS >= pipe_secs)); then
    problem "timeouts: the task timeouts together ($((TASKS_SECONDS / 60))m) must be smaller than PipelineRun timeouts.pipeline ($pipe_t); the tasks run one after the other."
  fi
}

# check_task FILE INDEX GENERATE_NAME DOCKERFILE IMAGE WHY: apply rule 3 to the
# task at INDEX of the PipelineRun in FILE, and the layers of rule 4 inside it.
# WHY says what depends on the image's tag.
check_task() {
  local file=$1 index=$2 generate_name=$3 dockerfile=$4 image=$5 why=$6
  local task=".spec.pipelineSpec.tasks[$index]"
  TASK=$(yq_get "$file" "$task.name")

  local field
  for field in when onError retries; do
    [[ $(yq "$task | has(\"$field\")" "$file") == false ]] ||
      problem "$field must not be set; a build that is skipped, fails unseen or runs again breaks ADR 0145 section 3."
  done

  # Rule 4: nested timeouts. The task's own is read first, so that the sum of
  # the tasks is known even when the SCRIPT below is not readable.
  local task_t task_secs
  task_t=$(yq_get "$file" "$task.timeout")
  task_secs=$(duration_seconds "$task_t")
  if [[ -z $task_secs ]]; then
    TASKS_SECONDS=""
  elif [[ -n $TASKS_SECONDS ]]; then
    TASKS_SECONDS=$((TASKS_SECONDS + task_secs))
  fi

  check_script "$file" "$task" "$generate_name" "$dockerfile" "$image" "$why" "$task_t"
  TASK=""
}

# check_script FILE TASK_PATH GENERATE_NAME DOCKERFILE IMAGE WHY TASK_TIMEOUT:
# apply rules 3 and 4 to the SCRIPT of the task at the yq path TASK_PATH.
check_script() {
  local file=$1 task=$2 generate_name=$3 dockerfile=$4 image=$5 why=$6 task_t=$7
  local script json rest
  script=$(yq_get "$file" "$task.params[] | select(.name == \"SCRIPT\") | .value")
  if [[ -z $script ]]; then
    problem "the task has no SCRIPT parameter."
    return
  fi
  json=$(sed -n "1s/^BR=\$(echo '\(.*\)' | oc create -o name -f -)\$/\1/p" <<<"$script")
  if [[ -z $json ]]; then
    problem "SCRIPT does not start with BR=\$(echo '<BuildRun JSON>' | oc create -o name -f -)."
    return
  fi
  if ! BUILDRUN_JSON=$(printf '%s' "$json" | jq -c . 2>/dev/null); then
    problem "the BuildRun in SCRIPT is not valid JSON."
    return
  fi
  rest=$(sed -e 1d -e 's/^\(oc wait .* --timeout=\)[0-9hms]*$/\1WAIT/' <<<"$script")
  [[ $rest == "$SCRIPT_REST" ]] ||
    problem "SCRIPT must go on after BR= with exactly these lines, with oc wait's timeout for WAIT, so that a build that failed always fails the run:
      ${SCRIPT_REST//$'\n'/$'\n'      }"

  [[ $(buildrun_get .kind) == BuildRun ]] || problem "BuildRun: kind must be BuildRun."
  [[ $(buildrun_get .metadata.generateName) == "$generate_name" ]] || problem "BuildRun: metadata.generateName must be $generate_name."
  [[ $(buildrun_get .spec.build.spec.source.git.url) == "$REPO_URL" ]] || problem "BuildRun: source.git.url must be $REPO_URL."
  [[ $(buildrun_get .spec.build.spec.source.git.revision) == '{{ revision }}' ]] || problem "BuildRun: source.git.revision must be {{ revision }}, the pushed commit."
  [[ $(buildrun_get .spec.build.spec.strategy.name) == buildah-ubi9 && $(buildrun_get .spec.build.spec.strategy.kind) == BuildStrategy ]] ||
    problem "BuildRun: strategy must be {name: buildah-ubi9, kind: BuildStrategy} (the UBI 9 copy; the cluster strategy needs x86-64-v3)."
  [[ $(buildrun_get '.spec.build.spec.paramValues[]? | select(.name == "dockerfile") | .value') == "$dockerfile" ]] ||
    problem "BuildRun: paramValues must set dockerfile=$dockerfile."
  [[ $(buildrun_get 'any(.spec.build.spec.paramValues[]? | select(.name == "build-args") | .values[]?.value; . == "SOURCE_COMMIT={{ revision }}")') == true ]] ||
    problem "BuildRun: paramValues build-args must include SOURCE_COMMIT={{ revision }} (the admin footer's source link and the image's labels)."
  [[ $(buildrun_get .spec.build.spec.output.image) == "$image" ]] ||
    problem "BuildRun: output.image must be $image; $why"
  [[ $(buildrun_get '[.. | objects | select(has("stepResources"))] | length') == 0 ]] ||
    problem "BuildRun: stepResources must not be set; capacity comes from the buildah-ubi9 strategy (ADR 0022 section 1)."
  check_inline_overrides

  # Rule 4: nested timeouts. The innermost layer is the inline build spec's
  # timeout, which the Shipwright controller copies onto the build TaskRun;
  # the BuildRun's own spec.timeout is forbidden next to it (rule 3).
  local build_t wait_t
  build_t=$(buildrun_get .spec.build.spec.timeout)
  wait_t=$(printf '%s\n' "$script" | sed -n 's/.*oc wait .*--timeout=\([0-9hms]*\).*/\1/p' | head -n 1)
  local -a names=("BuildRun spec.build.spec.timeout" "oc wait --timeout" "task timeout")
  local -a values=("$build_t" "$wait_t" "$task_t")
  local -a secs=()
  local i ok=1
  for i in 0 1 2; do
    secs[i]=$(duration_seconds "${values[i]}")
    if [[ -z ${secs[i]} ]]; then
      problem "timeouts: ${names[i]} is missing or not a duration such as 1h30m0s (found '${values[i]}')."
      ok=0
    fi
  done
  if ((ok)); then
    for i in 0 1; do
      if ((secs[i] >= secs[i + 1])); then
        problem "timeouts: ${names[i]} (${values[i]}) must be smaller than ${names[i + 1]} (${values[i + 1]}); each layer is larger than the one inside it."
      fi
    done
  fi
}

main() {
  local root=.
  while (($# > 0)); do
    case $1 in
      --root) [[ $# -ge 2 ]] || die_usage "--root needs a directory"; root=$2; shift 2 ;;
      -h | --help) usage; return 0 ;;
      *) die_usage "unknown argument '$1'" ;;
    esac
  done
  command -v yq >/dev/null || die_usage "yq (mikefarah, v4) is required but not installed."
  command -v jq >/dev/null || die_usage "jq is required but not installed."
  [[ -d $root/.tekton ]] || die_usage "'$root/.tekton' does not exist."

  local -a pipeline_files=()
  local f
  while IFS= read -r -d '' f; do
    pipeline_files+=("${f##*/}")
  done < <(find "$root/.tekton" -maxdepth 1 -type f \( -name '*.yaml' -o -name '*.yml' \) -print0 | sort -z)
  if [[ ${pipeline_files[*]-} != push.yaml ]]; then
    problem ".tekton/ must hold only push.yaml (found: ${pipeline_files[*]-none}). PR images are not built on the hub (ADR 0022 section 1)."
  fi
  if [[ -f $root/.tekton/push.yaml ]]; then
    check_push_yaml "$root/.tekton/push.yaml"
  fi

  if ((${#problems[@]} == 0)); then
    echo "Tekton OK: .tekton/push.yaml builds master only, the backend3 image first and the editor check's after it, tags the commit SHA and nests its timeouts."
    return 0
  fi
  {
    echo "Tekton check failed (ADR 0022 section 1, ADR 0145):"
    local p
    for p in "${problems[@]}"; do
      echo "  - $p"
    done
  } >&2
  return 1
}

main "$@"
