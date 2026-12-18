# 0075. Loco's job queue table set up after the migrations

- Status: Amended by [0076](0076-a-bounded-lock-wait-for-the-job-queue-s-set-up-after-the-mig.md) (2026-12-11)
- Decision questions: none: records the maintainer's answer of 2026-12-10 to item D236 of the third decision register (research: DECISIONS R54 (D236)), on how backend3's job queue table comes back after a database has been recreated and migrated. It amends [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3.

## Context

| Fact | Source |
|---|---|
| Loco's Postgres queue keeps its jobs in `pg_loco_queue`, in the application database. Loco creates and owns the table; backend3's migrations do not create it, and the schema snapshot leaves it out. | [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3, [ADR 0009](0009-clean-domain-schema-with-preserved-integer-ids.md) |
| Loco 1.4.0 creates the table in one place only, the queue's set-up `initialize_database`. A starting process runs it, in every start mode: `create_app` calls `bgworker::converge`, which calls `Queue::setup`, and then empties the queue when `queue.dangerously_flush` is on. | loco-rs@1.4.0:src/bgworker/pg.rs, src/bgworker/mod.rs, src/boot.rs |
| `db migrate` builds the same context, the queue included, but only applies the migrations (`run_db`, `MigratorTrait::up`), without the set-up. | loco-rs@1.4.0:src/cli.rs, src/boot.rs, src/db/migrate.rs |
| The set-up is idempotent and safe beside a start: it runs in one transaction under an advisory lock, creates the table or adds what later Loco releases added to an older one (the priority column, the primary key, the attempts and unique-key columns, three indexes), and never touches the jobs. | loco-rs@1.4.0:src/bgworker/pg.rs, `initialize_database` and its tests |
| Loco makes it public: `bgworker::create_queue_provider` builds, from a configuration, the queue that a start of it builds (only in `BackgroundQueue` mode, with the `queue` section's pool settings), and `Queue::setup` runs its set-up. | loco-rs@1.4.0:src/bgworker/mod.rs; `.claude/skills/loco/api-index.md` |
| Loco's CLI has no hook after a command: `cli::main` builds its context, runs the command and returns, and `Hooks` has no method for the `db` commands. | loco-rs@1.4.0:src/cli.rs, src/app.rs |
| `/_readiness` pings the queue with a read of `pg_loco_queue`, and the housekeeping CronJobs' `jobs` commands work on it. Without the table, every backend3 pod is unready and those commands fail. | loco-rs@1.4.0:src/bgworker/sql.rs, `ping`; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4 |
| The nightly rehearsal drops and recreates staging's database, then runs the migrations, while backend3 runs; production's migrate Job runs `backend3-cli db migrate` before every sync. | [cutover.md](../cutover.md) §5.2 step 2; website_k8s@71806f9:verseghy-website/backend3/job-db-migrate.yaml |

So a database that is recreated and migrated has no queue table until a backend3 process starts on it.

The maintainer answered on 2026-12-10. **D236**, "After the nightly rehearsal recreates staging's database, how should backend3 get its job queue table back?": "A backend3 change; drop the restart step" (research: DECISIONS R54 (D236)). The option said that a small backend3 change makes the migration step create the queue table, so that the rehearsal needs no restart step, no rights to patch backend3 and no extra client image; the other option kept the restart.

## Decision

### 1. `db migrate` sets the table up

After Loco has run `db migrate` without an error, `backend3-cli` sets up the job queue's table as a start does (`src/bin/main.rs`, `workers::queue_table`):

- **Loco's own set-up, never a copy.** It loads the configuration of the same environment through `App::load_config`, with every check of an entry point, builds the queue with `bgworker::create_queue_provider` and runs `Queue::setup`, the call that a start makes. backend3 holds no DDL of the table and no migration for it, so a Loco upgrade that changes the table changes it for both, and there is never a second schema.
- **The configuration decides, as for a start.** A configuration that runs no queue (`workers.mode` other than `BackgroundQueue`: test and e2e) gets nothing, as a start of it would. The table goes into the database of `queue.uri`, which is the application's own (ADR 0016 §3).
- **It never empties the queue.** It is not `bgworker::converge`: `queue.dangerously_flush` stays a start's choice, and production refuses the flag anyway (ADR 0024 §4, layer 3, as [ADR 0051](0051-pghostaddr-counted-as-a-database-target-beside-every-uri.md) extends it to the queue's flag: `app::enforce_database_guard`).
- **Only after a `db migrate` that succeeded.** The command is read from the raw arguments by the parser of the CLI pre-check (`domain::cli_guard::db_migrate`), with the environment as Loco resolves it: the `-e` value, otherwise the ambient one. clap takes `-e` once at each subcommand level and keeps the deepest, which is the last in the arguments, so the last value is the one read. The set-up runs once `cli::main` has returned without an error, so clap has taken the arguments as `db migrate` and the migrations are applied. A `db migrate` that Loco refused or that failed sets nothing up.
- **Its line in the log** is "set up the job queue's table pg_loco_queue, as a start does"; a configuration without a queue logs that there is no table to set up.

Only `db migrate`. Loco's `db reset` and `db seed --reset` apply the migrations too, but production refuses both before anything runs (ADR 0024 §4, [ADR 0040](0040-local-seed-account-and-every-db-seed-refused-in-production.md)), and backend3 starts a database over by recreating it and running `db migrate` (`AGENTS.md`, "Commands"), never with them: in loco-rs 1.4.0 they drop the tables and types but not the functions that backend3's migrations create, so they fail on a backend3 database when the migrations run again.

### 2. Idempotent, and safe beside a start

A second `db migrate` applies no migration and finds the table complete: the set-up changes nothing and keeps every job. A start after `db migrate` runs the same set-up and finds nothing to add, and Loco's advisory lock makes a start and a `db migrate` at the same moment wait for each other. Like a start's, the set-up briefly takes an `ACCESS EXCLUSIVE` lock on the table, so it waits for a running `pg_dump` (config/production.yaml, `queue`).

### 3. A set-up that fails

The migrations stay applied, and the command exits with status 1 and an error that says so, gives Loco's cause, and says to run `db migrate` again once the cause is fixed: with nothing pending, it applies no migration and only sets the table up. A start sets it up as well. Loco's set-up runs in one transaction, so a failed one leaves the table as it was. Production's migrate Job retries a failed run (its `backoffLimit`), which is safe for the same reason.

### 4. Deployment

Production's migrate Job runs `backend3-cli db migrate` as before and needs no change. The nightly rehearsal migrates the recreated database with the same command (cutover.md §5.2 step 2), so the table is there before the import runs, and the backend3 pods that run meanwhile become ready again at their next readiness check, without a restart.

### 5. What this amends

| Amended text of ADR 0016 | Change |
|---|---|
| §3: "The `pg_loco_queue` table lives in the application database. Loco creates and owns it; Sea-ORM migrations do not touch it." | Still holds: Loco's code creates the table and no migration touches it. Besides a starting process, `db migrate` now runs Loco's set-up right after the migrations (section 1), so a migrated database has the table before any start. |

Everything else in ADR 0016 holds, as ADR 0057 amends it. The read-only start of [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) keeps its queue without the set-up (`workers::read_only_queue`); `db migrate` against a read-only database fails at its first migration statement, as before, and then sets nothing up.

## Consequences

- Positive:
  - A recreated and migrated database has its queue table without a start of backend3, so running pods recover by themselves, and the rehearsal needs no rights on the cluster and no extra image (D236).
  - The table has one definition, Loco's, whatever the Loco version.
- Negative:
  - `db migrate` loads the configuration a second time and opens the queue's pool once more after Loco's run, because Loco's CLI has no hook after a command: a moment and one or two connections.
  - The binary reads the command from the raw arguments with the pre-check's knowledge of Loco's CLI grammar. The `domain::cli_guard` tests and `tests/cli/queue_table.rs`, which the full test suite of a Loco bump runs (ADR 0024 §3), pin the `db migrate` and `-e` grammar, clap's choice among several `-e` values included. The set-up also waits for Loco's own successful run.
  - `db migrate` fails, after applying the migrations, where Loco's set-up fails (for example on an older table whose job ids are not unique); a start fails on the same table.
- Follow-up work:
  - website_k8s: the nightly rehearsal drops its restart step, the ServiceAccount allowed to patch staging's backend3 Deployment and the hand-pinned `oc` image (D236).
- What must be true in code and tests:
  - on an empty database, `db migrate` (as production's migrate Job runs it) applies the migrations and sets the table up, a job is then enqueued and run by Loco's worker loop with no start in between, a second `db migrate` changes neither the table nor its jobs, and a start on that table still sets it up and is ready (`tests/cli/queue_table.rs`);
  - a configuration without a queue sets nothing up, the `-e` option selects the configuration (the deepest one when there are several, as clap keeps it), a command other than `db migrate` sets nothing up, a set-up that fails exits 1 with the migrations applied and the table unchanged, and a `db migrate` that Loco failed sets nothing up (`tests/cli/queue_table.rs`);
  - the set-up never empties the queue, `queue.dangerously_flush` included, and a start finds nothing to add to the table it made (`tests/workers/queue_table.rs`);
  - the parser finds `db migrate` and its environment in every spelling, and nothing else (`domain::cli_guard`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Restart backend3 after the migration, so its start sets the table up | research: DECISIONS R54 (D236) | Not chosen: "A backend3 change; drop the restart step". The job would need a ServiceAccount allowed to patch the Deployment and a client image pinned by hand. |
| A Sea-ORM migration with the table's DDL | this ADR | A copy of Loco's schema that a Loco upgrade would leave behind, two definitions of one table, and a table that ADR 0009 keeps out of the migrations. |
| A migration that calls Loco's set-up | this ADR | A migration runs on the migration connection, not on the configuration's queue, and runs once per database, so it would not follow the configuration as a start does; the migration crate would also need Loco's queue. |
| A migrator that wraps `MigratorTrait::up` and runs the set-up | this ADR | It sees only the migration connection, not the configuration, so it would set up a queue for configurations that run none, and it relies on overriding a provided method of sea-orm-migration. |
| A task that the Jobs run after `db migrate` | research: DECISIONS R54 (D236) | Every Job that migrates would need a second command; making `db migrate` do it leaves production's migrate Job unchanged. |

## References

- research: DECISIONS R54 (D236)
- loco-rs@1.4.0:src/bgworker/pg.rs (`initialize_database`), src/bgworker/mod.rs (`converge`, `create_queue_provider`, `Queue::setup`), src/bgworker/sql.rs (`ping`), src/boot.rs (`create_app`, `run_db`), src/cli.rs (`main`), src/db/migrate.rs
- Amends: [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3
- Related: [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md), [ADR 0009](0009-clean-domain-schema-with-preserved-integer-ids.md), [ADR 0024](0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) §3, §4, [ADR 0040](0040-local-seed-account-and-every-db-seed-refused-in-production.md), [ADR 0051](0051-pghostaddr-counted-as-a-database-target-beside-every-uri.md); [cutover.md](../cutover.md) §5.2
