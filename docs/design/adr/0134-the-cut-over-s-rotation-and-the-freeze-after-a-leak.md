# 0134. The cut-over's rotation, and the freeze after a leak

- Status: Accepted (2026-12-23)
- Decision questions: none: records the maintainer's answers of 2026-12-23 to items D378 to D382 of the third decision register (research: DECISIONS R87 (D378 to D382)), on which credentials the cut-over replaces, who enters the new values, and whether a leak may lift the freeze. It amends [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) §7 and §9 and [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §11.

## Context

The private rotation guide was written and tried in local containers. Five points of it needed the maintainer's answer, because the accepted ADRs say something else or leave the point open:

| Accepted text | Source |
|---|---|
| "The full inventory is in the private runbook, and every item in it is rotated." The guide's inventory also lists credentials that the window leaves alone. | ADR 0003 §9 |
| The maintainer confirms the inventory in the private runbook. | ADR 0023 §11 |
| "Put the new value in its 1Password item", without saying who does it. On 2026-10-25 the maintainer had answered the question about the inventory with "You will rotate them", said to Claude. | ADR 0023 §11, step 1; research: DECISIONS R9 (D60) |
| "Restart the consumers", for each credential. | ADR 0023 §11, step 4 |
| "Once set, the freeze is never lifted except by a rollback." And: "At every point in the plan, at most one of the two admins accepts writes." While MySQL is frozen, it also refuses to change a password. | ADR 0003 §9, §7 |

The maintainer answered all five on 2026-12-23, each with the recommended option (research: DECISIONS R87 (D378 to D382)). The register's question, the answer, and what the register said about that option:

- **D378**, "Is the list of the nine passwords and keys that are replaced at the cut-over complete?": "Yes, these nine". Its consequence: "The guide stays as it is, and the cut-over plan's open point is closed."
- **D379**, "Who enters the new passwords and keys into 1Password at the cut-over?": "You, in the 1Password app". Its consequence: "Nine items to prepare before the window and nine fields to copy in it, and the edge token. No Claude session ever has a value." The question's context says that Claude can run everything after that with the maintainer's approval of each command, and that this option limits the answer of October to the steps after 1Password.
- **D380**, "When should the token be replaced with which the edge server reads 1Password?": "On a quiet day after the go-live". The reason: "A mistake then stops nothing, because the running site does not need a new value at that moment."
- **D381**, "May MySQL's old root password go on working inside MySQL's own pod until MySQL is switched off?": "Yes, no restart". Its consequence begins: "No pause of the public site."
- **D382**, "If a MySQL password leaks after the freeze, may the freeze be lifted for less than a second to change it?": "Yes, for a leak only, with you present". Its consequence: "A leaked password can be replaced at once. The plan gets this one exception."

## Decision

### 1. Nine credentials are replaced

The cut-over replaces the nine credentials that [cutover.md](../cutover.md) §11 names. Where ADR 0003 and ADR 0023 say "every credential", they mean these nine. The private guide also lists the credentials that the window leaves alone, each with its reason.

The token with which the edge reads 1Password is one of those. It is replaced on a quiet day after the go-live.

### 2. Who does what

- **The maintainer enters every new value**, in the 1Password app. No Claude session ever has one.
- **The steps after that** show no value: the refresh, the change in the databases, the restarts and the checks. In the window, a Claude session can run them, with the maintainer's approval of each command. That is what "You will rotate them" still means.
- **The other database steps** stay with the maintainer, by hand ([cutover.md](../cutover.md) §3): the import run, the freeze and unfreeze, the reset, and PostgreSQL read-only. So do the rotation's steps in the dress rehearsal (cutover.md §5.3).
- **Before the window**, the maintainer prepares the new values, except the token for the edge's metrics ([ADR 0112](0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §1). The edge makes that one itself when it is replaced in phase 1, and the maintainer then copies it into 1Password.

### 3. MySQL is not restarted

MySQL takes its new passwords while it runs. Its own pod is not restarted, so its old root password works inside that pod, and only there, until MySQL is switched off.

### 4. One exception to the freeze

If a MySQL password leaks after the freeze, in the window or in the parallel run, the freeze may be lifted for less than a second to replace it. This needs both:

- a MySQL password has leaked: no other reason lifts the freeze this way;
- the maintainer is present.

In that moment the old admin could save something, also while backend3 is the writable admin. So afterwards it is checked that the freeze is back and that nothing was written meanwhile.

### 5. What this amends

| Amended text | Change |
|---|---|
| ADR 0003 §7: "At every point in the plan, at most one of the two admins accepts writes." | One exception: section 4. |
| ADR 0003 §9: "The full inventory is in the private runbook, and every item in it is rotated." | The nine credentials of section 1 are rotated. |
| ADR 0003 §9: "Once set, the freeze is never lifted except by a rollback." | Or by the reverse move, as §8 of that ADR already has it, or for the exception of section 4. |
| ADR 0023 §11: "the maintainer confirms it there" | Confirmed on 2026-12-23. |
| ADR 0023 §11, step 1: "Put the new value in its 1Password item." | The maintainer does this (section 2). |
| ADR 0023 §11, step 4: "Restart the consumers" | Not MySQL's own pod (section 3). |

Everything else in both ADRs holds. The rotation is still the first phase of the window, before the freeze, and a rollback does not undo it.

## Consequences

- Positive:
  - no new value is ever on the machine that Claude works on;
  - the public site does not pause for the rotation, and the window carries no change of the token through which the new values reach the edge;
  - a leaked MySQL password can be replaced at once, also in the parallel run.
- Negative:
  - the maintainer has more to do by hand, days before the window and in it;
  - while the freeze is lifted, a save in the old admin is possible, and backend3 might not have it. The check afterwards finds it, and a person then decides what to do.
- Follow-up work:
  - in this ADR's PR: the Status lines of ADR 0003 and ADR 0023, both ADR indexes, the overview's ADR paragraph and cutover.md;
  - in Verseghy/runbooks, private: the rotation guide has the commands.
- What must be true in code and tests: nothing new.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Replace one or more of the other credentials in the window too | third decision register D378 | Not chosen: the nine are all that the website's own workloads and the monitoring of the edge use. Each of the others can be replaced on its own day. |
| Claude enters the values with 1Password's command-line tool | third decision register D379 | Not chosen: the new values would pass through the machine that Claude works on. |
| Replace the edge's 1Password token before the window, or in it | third decision register D380 | Not chosen: before the window it would have to be finished and checked first, and a mistake in the window would stop all of it. |
| Restart MySQL in the window | third decision register D381 | Not chosen: the public site would wait for some seconds, with a few failed requests. |
| Never lift the freeze | third decision register D382 | Not chosen: a leaked password would stay valid until MySQL is switched off, or MySQL would have to be cut off from the network. |

## References

- research: DECISIONS R87 (D378 to D382), the answers of 2026-12-23; research: third decision register D378 to D382 (the questions, their context and the options)
- research: DECISIONS R9 (D60), the answer of 2026-10-25
- Amends: [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) §7, §9; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §11
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); [ADR 0112](0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §1 (the token for the edge's metrics); [ADR 0133](0133-a-new-second-factor-key-means-enrolling-again.md) (a later change of the second factor key); [cutover.md](../cutover.md) §3, §6, §11; [parity.md](../parity.md) PLT-32
