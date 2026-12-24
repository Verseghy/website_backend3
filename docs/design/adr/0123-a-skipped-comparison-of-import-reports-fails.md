# 0123. A skipped comparison of import reports fails

- Status: Accepted (2026-12-23)
- Decision questions: none: records the maintainer's answer of 2026-12-23 to item D385 of the third decision register (research: DECISIONS R87 (D385)), on how `compare_import_reports` ends when another run of it holds its lock: "Fail when skipped". It amends the lock paragraph of [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4 for this one task.

## Context

| Fact | Source |
|---|---|
| "Every task also takes a Postgres advisory lock keyed by its name. If the lock is already held, the task logs that and exits 0. This keeps a manual run and a scheduled run from overlapping." | [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4 |
| `compare_import_reports` compares the reports of the two import runs that its arguments name. The run that holds the lock may compare two others, so it does not answer for the one that was skipped. | [data-migration.md](../data-migration.md) §11.4 |
| The nightly rehearsal and gate G3 of the cut-over decide by its result. | [cutover.md](../cutover.md) §5.2, §7 |
| Under the rule of ADR 0016, a skipped run printed a line that starts with `SKIPPED` and exited with 0, the exit code of an equal pair. A script that read the exit code alone could not tell the two apart. | data-migration.md §11.4, before this ADR |

The maintainer answered on 2026-12-23, with the recommended option (research: DECISIONS R87 (D385)). The register's question, the answer, the consequence that it gave for that option, and its reason:

- **D385**, "Should the comparison of two import runs fail when it could not run because another comparison was still running?": "Fail when skipped". Its consequence: "Nobody can take a skipped comparison for a good one. A small change, and an exception to ADR 0016 in a new short ADR." The reason: "This command exists only to give a yes or a no before the go-live, so "I did not look" must never look like a yes."

## Decision

### 1. A skipped comparison fails

A run of `compare_import_reports` that finds its lock held compares nothing, as before. It prints the line that starts with `SKIPPED` to stdout, and then ends with an error, so `backend3-cli` exits with 1. The error, on stderr, says that nothing was compared and to run the task again once the other run has ended.

So the exit code 0 means that the two reports are equal, and nothing else does. A script needs no second check. One that also looks for the line that starts with `EQUAL` keeps working, because an equal pair still prints it and exits with 0, and no other run prints it.

The task's own failures share the exit code 1. The output tells them apart: a last line that starts with `DIFFERENT` for two reports that differ, the `SKIPPED` line for a skipped run, and neither for a directory or a `key:value` argument that the task refuses, whose reason is on stderr. An argument that is not `key:value` never reaches the task: `backend3-cli` refuses it first and exits with 2, as for every task. So a script takes every code other than 0 as "not shown to be equal", not 1 alone.

### 2. What this amends

| Amended text | Change |
|---|---|
| ADR 0016 §4: "If the lock is already held, the task logs that and exits 0." | Not for `compare_import_reports`, which logs that and fails (section 1). |

Every other task keeps the rule, and everything else in ADR 0016 holds. `compare_import_reports` still takes the lock of its own name, only tries it and never waits for it.

## Consequences

- Positive: a comparison that did not happen can no longer pass for a good one, whatever its caller reads.
- Negative:
  - two comparisons at the same time make the later one fail, although nothing is wrong with its reports. Somebody has to run it again;
  - one task differs from all the others, so the documents that state the rule name the exception.
- Follow-up work, in this ADR's PR: the task and its tests, the Status line of ADR 0016, both ADR indexes, the overview's ADR paragraph, data-migration.md §11.4, cutover.md §5.2 and §7, `AGENTS.md`, recipe 6 of the project skill and the documentation of `with_task_lock`; and in editor.md §3.9 and three other tasks' module documentation, the wording that gave a skipped run's exit code 0 as every task's. A script that may still run an image from before this ADR keeps looking for the `EQUAL` line.
- What must be true in code and tests: with the lock held by another session, the task prints the `SKIPPED` line and no line that starts with `EQUAL`, and fails, also for two equal reports; once the lock is free, the same call succeeds (`tests/tasks/compare_import_reports.rs`, and `tests/cli/compare_import_reports.rs` for the built binary's output and exit code). That is this task's test for the "lock already held" path, which ADR 0016 asks for. The shared helper `with_task_lock` behaves as before; only its documentation names the exception.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep the general rule, as built: a skipped run exits with 0 | third decision register D385 | Not chosen: every script has to look for the word `EQUAL` too. |

## References

- research: DECISIONS R87 (D385), the answer of 2026-12-23; research: third decision register D385 (the question, its context and the options)
- Amends: [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4
- Related: [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) (the nightly rehearsal and the go/no-go checks); [ADR 0017](0017-legacy-data-import-normalisation-and-defect-resolution.md) (the import whose reports are compared); [data-migration.md](../data-migration.md) V12, §11.4; [cutover.md](../cutover.md) §5.2, §7; [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision)
