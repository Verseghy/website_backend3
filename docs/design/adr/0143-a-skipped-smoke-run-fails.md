# 0143. A skipped smoke run fails

- Status: Proposed (2026-12-25)
- Decision questions: Q1 (end of the Context), on how `smoke_public_api` ends when another run of it holds its lock. Until the maintainer answers, this ADR stays Proposed ([ADR 0001](0001-record-architecture-decisions.md) §6). It would amend the lock paragraph of [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4 for this one task, as [ADR 0123](0123-a-skipped-comparison-of-import-reports-fails.md) amended it for `compare_import_reports`.

## Context

| Fact | Source |
|---|---|
| "Every task also takes a Postgres advisory lock keyed by its name. If the lock is already held, the task logs that and exits 0. This keeps a manual run and a scheduled run from overlapping." | [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4 |
| `compare_import_reports` is the one exception: it fails when another run holds its lock, so that its exit code 0 means two equal reports and nothing else. | [ADR 0123](0123-a-skipped-comparison-of-import-reports-fails.md) §1 |
| The maintainer's answer on that task was "Fail when skipped", the option that the decision register recommended. The register gave the reason for its recommendation: "This command exists only to give a yes or a no before the go-live, so "I did not look" must never look like a yes." | research: DECISIONS R87 (D385), quoted in ADR 0123 |
| `smoke_public_api` asks the server that its argument names whether its public API is as the contract says. The run that holds the lock may ask another server, so it does not answer for the one that was skipped. | [cutover.md](../cutover.md) §5.2 |
| The nightly rehearsal and gate G8 of the cut-over decide by its result. | cutover.md §5.2, §7 |

**Q1. Should a smoke run fail when it could not run because another smoke run was still running?** Recommended: yes, for the reason that the register gave for D385. The other answer is the general rule of ADR 0016: the run says `SKIPPED` and exits with 0, and every script that starts it must also look for the word `PASSED`.

## Decision

### 1. A skipped smoke run fails (awaiting the maintainer)

A run of `smoke_public_api` that finds its lock held asks the server nothing and writes no report. It prints a line that starts with `SKIPPED` to stdout and ends with an error, so `backend3-cli` exits with 1.

So the exit code 0 means that every check of the suite passed, and nothing else does: a run in which a check could not look at everything, because an earlier one failed or because the site is empty, fails as well. A last line that starts with `PASSED` or `FAILED`, or the `SKIPPED` line, says which it was. A refused argument prints none of them, and its reason is on stderr.

### 2. What this amends, once accepted

| Amended text | Change |
|---|---|
| ADR 0016 §4: "If the lock is already held, the task logs that and exits 0." | Not for `smoke_public_api` either, which logs that and fails (section 1). |

Every other task but `compare_import_reports` keeps the rule. `smoke_public_api` takes the lock of its own name, only tries it and never waits for it.

## Consequences

- Positive: a smoke run that did not happen cannot pass for a good one, whatever its caller reads.
- Negative:
  - two runs at the same time make the later one fail, although nothing is wrong with the server. Somebody has to run it again;
  - a second task differs from the others, so the documents that state the rule name both.
- Follow-up work, on acceptance:
  - the Status lines of this ADR and of ADR 0016, their rows in both indexes, and a sentence in the list of acceptances above the index in [docs/design/README.md](../README.md#architecture-decision-records);
  - in this ADR, "It would amend" in the header, "(awaiting the maintainer)" in the heading of section 1, and "once accepted" in the heading of section 2 and in the References; in both index rows, "Would amend" and "once accepted";
  - the word "Proposed" beside this ADR's number, wherever `git grep "ADR 0143"` finds it: cutover.md §5.2 (with "awaiting the maintainer"), `AGENTS.md`, recipe 6 of the project skill, `src/tasks/mod.rs`, `src/tasks/smoke_public_api/mod.rs` (with "would amend") and `src/models/task_lock.rs`.
- Follow-up work, on the other answer: the last arm of the task's `run`, its two tests of the held lock, and the sentences that name the exception, in the same files.
- What must be true in code and tests: with the lock held by another session, the task prints the `SKIPPED` line and no line that starts with `PASSED`, makes no report directory and fails (`tests/tasks/smoke_public_api/mod.rs`, and `tests/cli/smoke_public_api.rs` for the built binary's output and exit code). That is this task's test for the "lock already held" path, which ADR 0016 asks for.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep the general rule: a skipped run exits with 0 | ADR 0016 §4 | Every script would have to look for the word `PASSED` too, and one that forgets takes a run that asked nothing for a good one. |
| Take no lock | none | Every task takes it (ADR 0016 §4), and it keeps two runs from asking one server at once. |

## References

- Amends, once accepted: [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4
- Related: [ADR 0123](0123-a-skipped-comparison-of-import-reports-fails.md) (the same for `compare_import_reports`; research: DECISIONS R87 (D385)); [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) (the smoke suite, the nightly rehearsal and the go/no-go checks); [cutover.md](../cutover.md) §5.2, §7
