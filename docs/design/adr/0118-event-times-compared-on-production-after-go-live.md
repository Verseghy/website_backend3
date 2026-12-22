# 0118. Event times compared on production after go-live

- Status: Accepted (2026-12-22)
- Decision questions: none: records the maintainer's answer of 2026-12-22 to item D368 of the third decision register (research: DECISIONS R82 (D368)), on how a chrono-tz update is checked against the stored events after go-live: "Compare on production, just before and after the deploy". It amends step 5 of "backend3's side" in [ADR 0041](0041-budapest-midnight-parity-and-a-two-sided-tz-data-procedure.md) §3 and, with it, the same step in the first "Negative" item of the Consequences of [ADR 0010](0010-all-instants-stored-as-timestamptz.md).

## Context

An event's start and end are stored as instants. New tz data in chrono-tz can move the Budapest wall times that both APIs show for them ([ADR 0010](0010-all-instants-stored-as-timestamptz.md)).

| Fact | Source |
|---|---|
| Step 5 for a PR that moves chrono-tz: "before it merges, the operator runs a read-only task `events_tz_report` on staging, against the newest copy of the production data, under the old and the new build." ADR 0010 has the same sentence. | ADR 0041 §3; ADR 0010, Consequences |
| After go-live, staging holds no production data, so none of production's events. | research: DECISIONS R79 (D360) |
| Images are built only from `master`, so only after a merge, and staging always runs production's image. | [ADR 0022](0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md) §1; website_k8s@085f50d:verseghy-website/staging/backend3/kustomization.yaml |
| The snapshot test of ADR 0041 §2 fails before the merge when new tz data moves a Budapest midnight. | `tests/tz_parity/mod.rs` |

So after go-live step 5 cannot be done as written. The maintainer answered on 2026-12-22, with the recommended option (research: DECISIONS R82 (D368)). The register's question, the answer, and the consequence that it gave for that option:

- **D368**, "After go-live, how should an update of the time zone data be checked against the stored events?": "Compare on production, just before and after the deploy". Its consequence: "The operator runs the read-only task on production before the new image is deployed and again right after, on the same day, and corrects any event that moved. A wrong time could show on the site for a few minutes. ADR 0041 and the runbook get this as the rule; no new code."

## Decision

### 1. The comparison after go-live

From go-live on ([cutover.md](../cutover.md) §6), the comparison no longer comes before the merge of the PR that moves chrono-tz. It comes with the deploy of the first image that carries the new chrono-tz:

1. **Before the deploy.** The operator runs `events_tz_report` on production and saves the output, just before they merge the website_k8s PR that brings the image.
2. **Right after the deploy.** When the rollout has finished, the operator runs it on production again. The output's `# tz data:` line must name the new version; otherwise the old build answered.
3. **On the same Budapest day.** The report lists the events that end on or after the midnight of its day (research: DECISIONS R60 (D275)), so only two runs of one day list the same events.
4. **The comparison.** The operator diffs the two outputs and enters again every event that moved, with the times of the first output. That includes an event in the trash, because a restore brings its stored instants back.
5. **What is written down.** Only the count of changed events, as before (ADR 0003): in a comment on the PR that moved chrono-tz, which has merged by then (this ADR's reading; D368 does not name the place).

A rollback to an image with the old chrono-tz changes the tz data back. Events saved under the new data can then move, the corrected ones included, so the operator does the same comparison around the rollback: just before it and right after it (this ADR's reading; D368 does not name a rollback).

A chrono-tz with the same tz data version needs no comparison: D368 asks about an update of the time zone data.

Until go-live, step 5 holds as ADR 0041 writes it. Steps 1 to 4 of ADR 0041 §3 do not change: they still come before the merge. The exact commands are in the private operations runbook.

### 2. The stored calendar days

When new tz data moves the midnight of a stored day, ADR 0041 §3 counts the values on such days "on staging, with the newest copy of the production data", and runs the one-off task that moves them "first on staging, where the number it moves is step 1's count"; staging has no such copy after go-live, and D368 names only events, so the change that first needs these steps says where it counts and where it first runs the task.

### 3. What this amends

| Amended text | Change |
|---|---|
| ADR 0041 §3, "backend3's side", step 5: "before it merges, the operator runs a read-only task `events_tz_report` on staging, against the newest copy of the production data, under the old and the new build" | From go-live on: on production, just before and right after the deploy (section 1). |
| ADR 0010, Consequences, the first "Negative" item: "Before it merges, the operator runs a read-only task `events_tz_report` on staging, against the newest copy of the production data, under the old and the new build." | The same. |

Everything else in both ADRs holds, except what section 2 leaves to that later change.

## Consequences

**Positive**

- The comparison reads the real events, with the build that serves them.
- It needs no new code, and no image that was built from an unmerged PR.

**Negative**

- An event that moved shows a wrong time on the public site until the operator has entered it again.
- The first run cannot be made up for after the deploy, because the old build is gone.
- An event that an editor saves between the two runs differs as well. Its history tells it from one that moved.

**Follow-up work**

- In this ADR's PR: the Status lines of ADR 0010 and ADR 0041, both ADR indexes, the overview's ADR paragraph, `AGENTS.md`, `CLAUDE.md`, and the module documentation of the task.
- In Verseghy/runbooks, private: the operator's procedure with its commands.

**What must be true in code and tests**

- Nothing new. `events_tz_report` and its tests stay as they are.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Build an image of the pull request and compare before the merge | third decision register D368 | Not chosen: nothing wrong would ever be shown, but it needs a way to run an unmerged image against production's events, and production images are built only from `master` (ADR 0022 §1). |
| Rely on the automated tests alone | third decision register D368 | Not chosen: the stored events would not be compared at all. |

## References

- research: DECISIONS R82 (D368), the answer of 2026-12-22; research: third decision register D368 (the question, its context and the options)
- research: DECISIONS R60 (D275) and R79 (D360)
- Amended: [ADR 0041](0041-budapest-midnight-parity-and-a-two-sided-tz-data-procedure.md) §3; [ADR 0010](0010-all-instants-stored-as-timestamptz.md), Consequences
- Related: [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md); [ADR 0022](0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md) §1; [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); [cutover.md](../cutover.md) §6
