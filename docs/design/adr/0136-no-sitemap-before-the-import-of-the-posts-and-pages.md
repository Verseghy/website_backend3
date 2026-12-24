# 0136. No sitemap before the import of the posts and pages

- Status: Accepted (2026-10-25)
- Decision questions: none: records the maintainer's answer of 2026-10-25 to item D54 of the decision register (research: DECISIONS R9 (D54)), on whether the sitemap's worker waits for the import: "Accept". Written on 2026-12-24 with the worker. Section 2 builds the check per table, as the answer to item D298 of 2026-12-19 has it for the orphan sweep (research: DECISIONS R65 (D298)). It amends [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §4.

## Context

| Fact | Source |
|---|---|
| A background job regenerates `/storage/sitemap.xml` after every change that alters the set of public addresses, and a daily CronJob enqueues the same job. | [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §4 |
| backend3 mounts the production uploads volume read-write from its first deploy, while the old site still serves the file of that name. | [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §3; [cutover.md](../cutover.md) §2 |
| Until the cut-over import, production's database holds no post and no page. | `AGENTS.md`, "The pre-import invariant" |
| backend3 writes nothing into the served tree before the freeze. | [cutover.md](../cutover.md) §2 |
| The import writes one activity entry with the action `import` for each table that it writes, all with its run's commit. | [data-migration.md](../data-migration.md) §5.4 |

So the daily job of ADR 0019 §4, run before the import, would replace the old site's sitemap with one that lists no post.

The maintainer answered on 2026-10-25 (research: DECISIONS R9 (D54)):

- **D54**, "Do you accept the ADR amending ADR 0019 §4? Under it, the sitemap worker refuses to write (it logs and succeeds) until an import activity entry exists, unless settings.sitemap.allow_without_import is set in dev, test and e2e.": "Accept". Its consequence: "The legacy file stays untouched until the window; the first post-import job writes the new sitemap."

## Decision

### 1. The worker writes nothing before the import

Until the import has written its activity entry, the `GenerateSitemap` job writes nothing. It logs that it waits for the import, and it succeeds, because waiting is the expected state until the cut-over and no failure. The first job after the import writes the sitemap.

### 2. Which entries count: how the answer is built

The answer asks for "an import activity entry" and does not say of which table. The worker asks for the entries of both tables that the sitemap lists, `posts` and `pages`, and waits while either is missing. The orphan sweep has the same check for each of its folders since the answer to D298, "Check per table", and the worker uses the sweep's code for it (`ImportGate` in `src/domain/orphan_sweep.rs`). A database that an importer without one of the two steps filled, as in an early rehearsal, therefore gets no sitemap rather than one that leaves out every page.

### 3. The setting

`settings.sitemap.allow_without_import` lets the worker write without the entries. It is `true` in the development, test and e2e configurations, where the import need not run. It is `false` in the production configuration, which staging runs too, and `false` where the key is missing. Every environment other than development, test and e2e refuses to start with `true`, so the setting cannot lift the guard in production by mistake.

### 4. What this amends

| Amended text | Change |
|---|---|
| ADR 0019 §4, "When it is written": "A background job regenerates it after every change that alters the set: a publish, an unpublish, a trash, a restore, a slug change or a visibility change. A daily CronJob task (ADR 0016) enqueues the same job as a backstop." | The job writes the file only once the import has written the posts and pages, or where the setting of section 3 allows it. Before that it logs and succeeds. |

Everything else in ADR 0019 §4 holds: what the file lists, its tags, where it lives, and that a change and the daily CronJob task enqueue the job.

## Consequences

- Positive: the old site's sitemap stays as it is until the window, whatever queues the job, and no step of the window has to replace the file by hand.
- Negative:
  - a database that no import filled gets no sitemap outside the local environments. That includes a staging that the `staging_seed` task filled ([ADR 0113](0113-a-staging-seed-task-with-four-guards-against-production.md)): there, only the log shows that the job ran;
  - nothing but the log tells an operator that a job waited, because it succeeds.
- Follow-up work:
  - in this ADR's PR: the worker with its guard and setting, the Status line of ADR 0019, both ADR indexes, `AGENTS.md` and [cutover.md](../cutover.md) §2;
  - in a change of its own: what enqueues the job, after a content change and daily (ADR 0019 §4). Until then nothing runs the worker.

    Editorial note (2026-12-24, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6): that change is built. Every write that changes the file queues the job after its commit ([public-api.md](../public-api.md) §3 lists them), and the task `enqueue_sitemap` queues it for the daily CronJob, which is not made yet. The import queues nothing, so the first job after it is that of the first such write, of the daily task, or of an operator who runs the task.
- What must be true in code and tests:
  - without the entry of `posts`, or without that of `pages`, the job succeeds and leaves the file on the volume byte for byte as it was, and with both it writes the sitemap;
  - the setting is `true` in the three local configurations and nowhere else, is `false` when missing, and stops the start of every other environment;
  - both tables are among those that the import writes, so that the worker cannot wait for an entry that never comes.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No guard: ADR 0019 §4 as it stood | decision register D54 | Not chosen: "Accept". The first daily run before the import would replace the old site's sitemap with one that lists no post. |
| Any `import` entry lifts the guard, as it does for the `create_account` task | the wording of D54; research: DECISIONS R65 (D298) | On a database that an importer without the pages' step filled, the file would silently list no page. D298 chose the check per table for the same reason. |
| The setting without a refusal at the start | the wording of D54, which names the three environments | A `true` in the production configuration would lift the guard without a word. |

## References

- research: DECISIONS R9 (D54), the answer of 2026-10-25; research: DECISIONS R65 (D298), the answer of 2026-12-19 on the orphan sweep
- Amends: [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §4
- Related: [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §3 (the volume and who may write on it); [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3, §4 (jobs and CronJobs); [ADR 0113](0113-a-staging-seed-task-with-four-guards-against-production.md) (the staging seed); [cutover.md](../cutover.md) §2; [data-migration.md](../data-migration.md) §5.4; [parity.md](../parity.md) SITE-01, CLI-01
