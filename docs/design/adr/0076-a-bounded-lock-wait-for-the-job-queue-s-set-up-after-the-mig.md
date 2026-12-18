# 0076. A bounded lock wait for the job queue's set-up after the migrations

- Status: Accepted (2026-12-11)
- Decision questions: none: records the maintainer's answers of 2026-12-11 to items D251 and D252 of the third decision register (research: DECISIONS R55 (D251, D252)), on how long the set-up of the job queue's table that `db migrate` runs since [ADR 0075](0075-loco-s-job-queue-table-set-up-after-the-migrations.md) may wait for a lock, and so hold up the readers of the table. D251: "Yes, accept ADR 0076". D252, on a start's set-up (section 4): "Leave a start's set-up as Loco's". It amends ADR 0075 §2 and §3.

## Context

| Fact | Source |
|---|---|
| Loco's set-up of its Postgres queue runs in one transaction under an advisory lock and, every time, runs `ALTER TABLE pg_loco_queue ADD COLUMN IF NOT EXISTS ...` and `CREATE INDEX IF NOT EXISTS ...`. The `ALTER TABLE` takes an `ACCESS EXCLUSIVE` lock on the table even when the column is there and nothing changes. Loco sets no `lock_timeout` for it. | loco-rs@1.4.0:src/bgworker/pg.rs, `initialize_database` |
| PostgreSQL grants a lock request only when it conflicts neither with the locks held nor with the requests that wait before it. So while an `ACCESS EXCLUSIVE` request waits, every later request on the table waits behind it, the `ACCESS SHARE` of a plain `SELECT` included. `lock_timeout` ends a statement that waits longer than it for any lock, an advisory lock included, with SQLSTATE `55P03` (`lock_not_available`). | PostgreSQL 18 documentation, §13.3.1 "Table-Level Locks", §19.11.1 `lock_timeout`, Appendix A |
| Since ADR 0075, `db migrate` runs the set-up after the migrations, also when no migration is pending, and production's migrate Job runs `db migrate` before every sync. | ADR 0075 §1, §4 |
| `/_readiness` pings the database, the queue and the cache, and answers `503` when one fails; it is backend3's readiness probe. Loco pings the queue with `SELECT id from pg_loco_queue LIMIT 1`, with no time limit of its own, on the process's queue pool, which its workers and its enqueues share. That pool is built from `queue.uri`, as the pool of every `jobs` command is. | [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) ("Health routes", "Probes"); loco-rs@1.4.0:src/controller/monitoring.rs (`readiness`), src/bgworker/sql.rs (`ping`), src/bgworker/pg.rs (`PgQueue`) |
| Loco builds the queue's pool from `queue.uri` and the pool's sizes, timeouts and logging switch (`connect`: the URI parsed into sqlx's connection options, statement logging turned off unless `enable_logging`, then the pool options with `min_connections`, `max_connections`, `idle_timeout` and `connect_timeout`); the `queue` section takes no other connection setting, and none for the sessions of the pool. libpq's `options` parameter in the URI, which sqlx reads as well, sets server settings in every session of the pool. | loco-rs@1.4.0:src/config/queue.rs, src/bgworker/pg.rs (`connect`); sqlx-postgres 0.9.1 src/options/parse.rs, src/options/doc.md |
| Production's migrate Job runs `db migrate` up to six times (`backoffLimit: 5`), with Kubernetes' waits of 10, 20, 40, 80 and 160 s between the tries, so the tries span about five minutes, within its `activeDeadlineSeconds` of 600. When the Job fails, the sync fails, and Argo CD's automatic sync (`automated: {}`, with no `retry`) does not try a commit whose sync failed again: an operator fixes the cause, then syncs the Application by hand or merges a new commit. Until then the running pods keep serving. | website_k8s@edc1cc4:verseghy-website/backend3/job-db-migrate.yaml, verseghy-website/applications/backend3.yaml |
| backend3's readiness probe fails a check that takes longer than its timeout of 3 s, and takes a pod out of its Service after three failed checks 10 s apart. | website_k8s@edc1cc4:verseghy-website/backend3/deployment.yaml |
| Measured on the local PostgreSQL 18 of `compose.yaml`, with another session holding a read of the table open for 20 s: the set-up's `ALTER TABLE` waited 19 s, until that read ended, and a read of the table that began meanwhile waited 18.6 s with it. With `lock_timeout` at 2 s in the set-up's session, the `ALTER TABLE` gave up after 2 s, and the same read waited 1.5 s. | this ADR; the tests below repeat it with Loco's own set-up |

So the time for which the set-up may hold up the readers of `pg_loco_queue`, readiness checks included, is the time for which it waits for its lock. A session that holds the table for long, such as an open transaction that read it or a `pg_dump` of the database, decides that time unless the set-up bounds it.

## Decision

### 1. The set-up that `db migrate` runs waits at most a bounded time for a lock

`backend3-cli` gives the queue that it builds for the set-up after `db migrate` (ADR 0075 §1) a URI with one more connection parameter: `options=-c lock_timeout=<n>ms` (`domain::queue_setup::with_lock_timeout`), appended after the parameters that `queue.uri` already has, so that it wins over a `lock_timeout` there. Loco builds the pool from that URI as before, and its own set-up runs on it unchanged; backend3 still holds no DDL of the table.

- **The bound** is `settings.job_queue.setup_lock_timeout_ms` of the command's own configuration (`workers::queue_table::set_up_as_configured`), 2000 in every committed configuration (`config/*.yaml`), checked at boot from 100 to 10000 (`domain::queue_setup::SetupLockTimeout`, `Settings::from_section`): 0 would mean no bound to PostgreSQL, and a bound above 10 s would hold the readers up for a good part of the readiness probe's window. 2000 ms is below the probe's 3 s timeout, so a readiness check that comes in while the set-up waits still answers in time, and far above the milliseconds for which the queue's own statements hold the table.
- **It bounds every lock of the set-up:** the table's `ACCESS EXCLUSIVE` lock, and the advisory lock while another process sets the table up, for example a start that itself waits for the table.
- **Only the set-up's own pool gets it.** `backend3-cli` opens that pool for the set-up and drops it right after. The pools of running processes, whose workers, enqueues and readiness ping share one pool, keep their settings, so the bound never ends a worker's statement.

### 2. A set-up that waited the bound in vain gives up, once

When PostgreSQL ends a statement of the set-up with `lock_not_available`, the set-up's transaction rolls back and the table is as it was (ADR 0075 §3). `workers::queue_table` turns that error into one that names the bound and its key, the locks the set-up takes, who may hold them (an open transaction that read or wrote the table, a `pg_dump`, the set-up of a starting process) and where to see them (`pg_locks`, `pg_stat_activity`), and says that it stopped waiting so that the readers do not wait behind it. `db migrate` then fails as ADR 0075 §3 says: it exits with status 1, the migrations stay applied, and its message says to run `db migrate` again once the cause is gone.

The set-up does not try again by itself. Every attempt holds the readers up for the bound once more, and production's migrate Job already tries again: up to six times over about five minutes, so a session that holds the table for less than that delays the sync and does not fail it. A session that holds the table for longer fails the Job, and with it the sync, which Argo CD's automatic sync does not try again: an operator syncs the Application by hand, or merges a new commit, once that session has ended (the Context's migrate Job row). The migrations stay applied meanwhile, the running pods keep serving, and a start or the next `db migrate` sets the table up as well.

### 3. The readiness ping gets no bound of its own

Loco's readiness ping runs on the process's queue pool, and Loco takes no setting for the sessions of that pool apart from what the URI carries. A `statement_timeout` or `lock_timeout` in `queue.uri` would reach every statement of every pool built from it: in a serving process the workers' dequeue, the update that records a job's outcome and the enqueues of the requests, and in the cron jobs the statements of the `jobs` commands, which would then fail where they wait or run longer than the bound. With the set-up's wait bounded, a ping waits behind it at most that long, and the probe's own timeout bounds the check on the kubelet's side in any case. So the ping stays as Loco makes it.

### 4. A start's set-up stays Loco's

A starting process runs Loco's set-up inside Loco's start (`create_app`, `bgworker::converge`) on the pool that its workers then keep, as ADR 0075 §2 says, and this ADR does not change it: a start waits for the table as before. Bounding it would need either the URI parameter on that shared pool, which section 3 rules out, or a replacement of the start's queue whose set-up runs on a pool of its own, as `workers::read_only_queue` replaces it on a read-only database; that would change every start, which would then fail and be restarted instead of waiting. The maintainer chose to keep a start's set-up as Loco's (D252, 2026-12-11).

### 5. What this amends

| Amended text of ADR 0075 | Change |
|---|---|
| §2: "Like a start's, the set-up briefly takes an `ACCESS EXCLUSIVE` lock on the table, so it waits for a running `pg_dump` (config/production.yaml, `queue`)." | The set-up of `db migrate` waits at most `settings.job_queue.setup_lock_timeout_ms` for that lock and for its advisory lock, and then gives up (sections 1 and 2). A start's set-up still waits (section 4). |
| §3: "A set-up that fails" | Also covers a set-up that gave up on a lock: the same exit status, the same message, the table as it was. Its error names the lock, the bound and the likely holders (section 2). |
| "What must be true in code and tests" | Gains the items below. |

Everything else in ADR 0075 holds.

## Consequences

- Positive:
  - The readers of `pg_loco_queue`, readiness checks included, wait behind the set-up of `db migrate` for at most 2 s, whatever holds the table, so a `db migrate` with nothing to apply never takes the running pods out of their Service.
  - A `db migrate` that cannot get the table fails within seconds with a message that names the cause, instead of waiting for as long as the other session runs.
  - The set-up stays Loco's own, on a pool that Loco builds.
- Negative:
  - While another session holds the table for longer than the bound, `db migrate` fails. The migrate Job's six tries ride out a session that holds it for up to about five minutes. A session that holds it for longer fails the sync, and Argo CD does not try that sync again: an operator syncs by hand, or merges a new commit, once the session has ended (section 2). The migrations stay applied, and the running pods keep serving. Without the bound, the Job's one try would have waited for such a session within its `activeDeadlineSeconds` of 600, with the readers waiting behind it, so a session that holds the table for between about five and ten minutes now fails a sync that would have gone through late.
  - The bound travels in the URI of the set-up's pool, through libpq's `options` parameter as sqlx reads it. A Loco or sqlx release that builds the pool otherwise would drop it without an error; `tests/workers/queue_table.rs` and `tests/cli/queue_table.rs`, which a Loco or sqlx bump runs (ADR 0024 §3), fail then, because the set-up no longer gives up.
  - A start's set-up still waits without a bound (section 4).
- Follow-up work:
  - A decision on bounding a start's set-up as well (section 4).
- What must be true in code and tests:
  - while another session holds a read of `pg_loco_queue`, the set-up gives up once it has waited its bound for the table, with the error of section 2; the table and its jobs are as they were; a read of the table that comes in while the set-up waits gets the table as soon as the set-up gives up, while that session still holds it, so it waits no longer than the bound and the moment that its answer takes; and the next set-up after that session ends goes through and changes nothing (`tests/workers/queue_table.rs`);
  - a set-up that waits for another process's set-up, which itself waits for the table, gives up once it has waited its bound for the advisory lock, and the other set-up ends once the table is free (`tests/workers/queue_table.rs`);
  - `db migrate`, as production's migrate Job runs it, with nothing to apply and a session holding a read of the table, gives up after its bound and exits 1 with the error of section 2 and ADR 0075 §3's message, keeps every migration applied and the table as it was, while a running server's `/_readiness`, which comes in while the set-up waits and waits behind it, answers 200 within the bound and the moment that its answer takes; once the session ends, the next `db migrate` applies nothing and sets the table up (`tests/cli/queue_table.rs`);
  - the bound is read from `settings.job_queue.setup_lock_timeout_ms` of the command's own configuration, so that a bound that no committed configuration has is the one the set-up waits and names, refused outside 100 to 10000, written as 2000 in every committed configuration, and added to the URI as the last parameter without changing anything else of it; a URI that is not a URL is refused without its text (`domain::queue_setup`, `settings`, `tests/boot/config_files.rs`, `tests/workers/queue_table.rs`);
  - the tests that watch `pg_locks` for a waiting set-up or reader race the operation they watch, so that one that ends before it is seen fails with a message that says so, and they compare the waits with the bound plus a slack for the answer that `TEST_TIME_LIMIT_FACTOR` stretches on a slow machine (`tests/support/time_limit.rs`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Try again inside the set-up, a few times with a pause | this ADR | Every attempt holds the readers up for the bound again, and the migrate Job already tries again, six times over about five minutes (section 2). |
| Skip the set-up when the table is already complete, without taking its lock | this ADR | It needs backend3's own picture of the complete table, a second schema of Loco's table that ADR 0075 §1 rules out, and a Loco upgrade would leave it behind. |
| `SET lock_timeout` in the set-up's transaction | this ADR | Loco opens and runs that transaction itself; backend3 has no statement in it. Only the session's settings, from the connection, reach it. |
| `lock_timeout` or `statement_timeout` in `queue.uri` of the configurations | this ADR | It would reach every statement of the queue's pool in the running processes, the workers' included (section 3). |
| A bound on the readiness ping only | this ADR | Loco runs the ping on the process's queue pool, which its workers share, with no setting of its own (section 3); and a ping that fails fast fails the probe all the same, while the set-up keeps waiting. |
| A pool of backend3's own for the set-up, which sets `lock_timeout` on each new connection itself (sqlx's `after_connect`, through the sqlx that Sea-ORM re-exports), passed to Loco's public `bgworker::pg::initialize_database` | loco-rs@1.4.0:src/bgworker/pg.rs (`initialize_database`, `connect`) | It would not depend on Loco's `connect` passing the URI's `options` on, the one fragile link of the chosen design (Negative). But it leaves out `create_queue_provider` and `Queue::setup`, which ADR 0075 §1 chose so that the configuration decides as it does for a start: backend3 would decide itself whether `workers.mode` and the `queue` section give a Postgres queue, and build that queue's pool itself, a second copy of Loco's `connect` with its sizes and timeouts, which a Loco upgrade would leave behind. It would also call the Postgres provider's own set-up function, where a start goes through `Queue::setup`. The tests that hold the table fail when the URI's parameter stops reaching the set-up (Negative), so the chosen design's one weak link is checked, while this one's copy would not be. |
| Bound a start's set-up too, through a queue of backend3's own at a start | this ADR | Changes every start, which would fail and be restarted instead of waiting (section 4); the maintainer kept a start's set-up as Loco's (D252). |

## References

- loco-rs@1.4.0:src/bgworker/pg.rs (`initialize_database`, `connect`, `PgQueue`), src/bgworker/mod.rs (`create_queue_provider`, `converge`), src/bgworker/sql.rs (`ping`), src/controller/monitoring.rs (`readiness`), src/config/queue.rs
- sqlx-postgres 0.9.1: src/options/parse.rs (`options`), src/options/doc.md
- PostgreSQL 18 documentation: §13.3.1 "Table-Level Locks", §19.11.1 "Statement Behavior" (`lock_timeout`), Appendix A "PostgreSQL Error Codes"
- website_k8s@edc1cc4:verseghy-website/backend3/deployment.yaml (the readiness probe), verseghy-website/backend3/job-db-migrate.yaml (the migrate Job's tries and what follows a failed sync), verseghy-website/applications/backend3.yaml (the automatic sync)
- Amends: [ADR 0075](0075-loco-s-job-queue-table-set-up-after-the-migrations.md) §2, §3 and its "What must be true in code and tests"
- Related: [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3, [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) ("Health routes", "Probes": what `/_readiness` checks), [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) (`workers::read_only_queue`)
