# 0113. A staging seed task, with four guards against production

- Status: Accepted (2026-12-22; research: DECISIONS R80)
- Decision questions: none: records the maintainer's answer of 2026-12-22 to item D363 of the third decision register (research: DECISIONS R80), whether staging stays empty after the go-live step or something fills it with made-up content: "Build a seed for staging". [ADR 0040](0040-local-seed-account-and-every-db-seed-refused-in-production.md) §5 asks for that answer before a seed may reach staging, so this ADR amends ADR 0040. Its sections 3 to 5 stay as they are: `db seed` is refused wherever it was, and the seed account reaches no database but a local one. This ADR also amends the sentence "No hostname is hard-coded in Rust or TypeScript" of [ADR 0014](0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), "Configuration and the Angular switch", for one constant (§3).

## Context

Before the go-live, staging's database holds the nightly rehearsal's import of real data ([cutover.md](../cutover.md) §5.2). The go-live step then empties it: the real data goes, and what is left is a migrated database without content and an empty uploads volume. An empty staging shows an empty admin and an empty website, so nobody can click through a change there before it reaches production.

| Fact | Value | Source |
|---|---|---|
| Why `db seed` cannot do it | It creates an account whose password this repository publishes, so `backend3-cli` refuses it in production's environment, and `Hooks::seed` refuses every environment that is not local. | ADR 0040 §2 to §5 |
| What staging runs | Production's image and production's configuration file, `LOCO_ENV=production`; only its environment variables and its volumes differ. | [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md), `config/production.yaml` |
| What a row in production would do before the cut-over | The import refuses a target in which any of its tables holds a row, so the window would stop. | [data-migration.md](../data-migration.md) §4.2; `AGENTS.md`, "The pre-import invariant" |
| What a file in the served tree would do before the freeze | The old site still serves that tree, and backend3 may not write into it. A task that writes files needs a guard of its own. | cutover.md §2 |
| What made-up content would do in production after the cut-over | It would be on the school's website, which reads this database through `/api/v1`. | [ADR 0014](0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) |

So the task that D363 asks for is the kind of code that ADR 0040 keeps away from production, and it runs from the same image, through the same command line, with the same configuration file. The question that this ADR answers is not what staging is filled with. It is why the task cannot fill production.

## Decision

### 1. A task of its own

`backend3-cli task staging_seed confirm:<host name>` fills an empty staging database with invented content. An operator runs it by hand in staging's backend3 pod, after the go-live step, and nothing else runs it: no CronJob, no worker, no deployment hook. Its name says staging, so that nobody takes it for `db seed` or for the release-1 seed of the window ([ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5).

ADR 0040's sentence that nothing production needs can be built on `db seed` stays true. This task is not built on `db seed` either, and production does not need it.

### 2. Four guards, each of which refuses alone

A run writes only when all four let it. No guard reads the answer of another, and each has a test in which the other three are open. The form of the arguments comes before all of them, in production too: a run without `confirm`, with `confirm` twice or with an argument that the task does not take is refused at once. Then the guards are checked in this order.

| | Guard | Refuses when | Where |
|---|---|---|---|
| 1 | The switch | `settings.staging_seed.enabled` is not `true`. It is `false` in every committed configuration. `config/production.yaml` reads `STAGING_SEED_ENABLED` with the default `false`, and only staging's manifests set it. A value that is no boolean stops every command. | `src/settings.rs`, `Clearance::check` |
| 2 | The addresses | the host of any configured address holds production's name, or cannot be told from production's: backend3's own address (`HOST`), the admin origin, the public website (`PUBLIC_SITE_URL`) and the media base URL (`MEDIA_PUBLIC_BASE_URL`). It does not look at the switch. | `src/domain/staging_seed.rs`, `staging_host` |
| 3 | The confirmation | the argument `confirm` is missing or is not the host name of backend3's own address. The refusal does not print the right one. | `SeedOptions::from_arguments` for a missing one, `Clearance::check` for its value |
| 4 | The empty database | any table that the import writes, or that holds release-1 content (`notices`, `banners`, `diaktoll_issues`, `site_settings`), holds a row or does not exist. | `src/tasks/staging_seed.rs`, `refuse_non_empty` |

The first three need no database, so they come before the task lock and before any query. `Clearance::check` is the only way to make a `Clearance`, and the function that writes takes one, so no other caller can leave the three out.

Guard 4 runs in the transaction that writes. It first takes `SHARE ROW EXCLUSIVE` locks on all of those tables, waiting at most ten seconds, then looks for a row. Nobody else can write into them until the transaction ends, and under `READ COMMITTED` the check sees a row that another session committed while the lock waited. The import checks its target in the same way, with one difference: the import skips a table that does not exist, and this guard refuses.

**What happens when one guard fails alone:**

| The guard that fails | How | What still refuses in production |
|---|---|---|
| 1, the switch | Staging's variable is copied into production's manifests, or a later change turns the default on. | 2, because production's addresses are its own. 3, unless the operator types production's host name. After the import, 4. |
| 2, the addresses | Production moves to a name that does not hold the constant of §3, and nobody changes the constant. | 1, because production's manifests do not set the switch. 3, unless the operator types the new host name. After the import, 4. |
| 4, the empty database | Production is empty, as it is until the cut-over import. This is its normal state, not a fault. | 1, 2, and 3 unless the operator types production's host name. |
| 3, the confirmation | The operator is in production's pod, thinks that it is staging's, looks `HOST` up there and types it. | 1 and 2. After the import, 4. |

So when one guard fails, at least two others still refuse, before the import and after it. A run on production by mistake needs a change of its manifests, a change of its addresses or of this code, and the wrong host name typed by hand; and after the import an empty database besides, which production then never has.

**What the guards do not cover.** They stop a mistake, not an intent. A person with a shell in production's pod can set the variables of guards 1 and 2 for one command, and the same person can read production's `DATABASE_URL` there and write whatever they like without this task. After the import, guard 4 refuses even that run.

Staging's own pod with production's `DATABASE_URL` passes the first three guards, because nothing public tells one database address from another, and this repository names no internal one. After the import, guard 4 refuses it. Before the import the import itself would then find the rows and refuse, so the mistake would cost the recreation of an empty database, and no content of the school's. What prevents it altogether is that staging's manifests never get a credential of production's database. In the same way, a new DNS name that leads to production and does not hold its name passes guard 2, and guard 1 holds.

### 3. One host name in the code

Guard 2 compares with a constant, `PRODUCTION_NAME` in `src/domain/staging_seed.rs`: the school's domain without its ending. The repository states production's public names in many places, so the constant tells nobody anything new. Staging's name stays out of this repository, so the task compares with production's name and never with staging's.

ADR 0014 keeps host names out of the code, and code that needs one gets it as an argument. That rule exists so that a deployment decides its own addresses. A refusal needs the opposite: a name that came from the configuration would be wrong in exactly the case that the guard is for, a wrong configuration. The constant is only compared with. Nothing builds an address from it.

The host is read with the `url` crate, as a browser reads it, so capitals, a trailing dot, a port, a user name, percent-encoding and full-width letters all come out as the one name; a property test covers their combinations. The name counts anywhere in the host, so every subdomain and every ending is covered, and so is a name that merely contains it. A text that is no `http` or `https` URL is refused, and so is an IP address other than the loopback one, because neither can be told from production's. Refusing a staging by mistake costs a rename. Passing production by mistake costs the live site.

### 4. One transaction, or nothing

The task writes everything in one transaction, under its task lock (ADR 0016 §4). Before the first record it prints which backend3 and which database it is in, what it is about to write and that it creates no account; after the commit it prints what it wrote and what comes next. A refusal prints what to fix and that nothing was written.

A run that fails half way is rolled back, and the pictures that it had stored are removed by the function that removes an editor's replaced image.

A second run is refused by guard 4, because the first run's content is there. To start again, staging's database is recreated and migrated, and its uploads volume is emptied.

**Files can stay behind in four cases**, and no row names them:

- a killed process;
- a commit whose answer was lost and that never took effect. If it did take effect, the rows are there and need their pictures, so the run keeps the files;
- a picture whose file was in place when the flush (`fsync`) of its folder failed. The upload then fails without giving the run the path, so the run cannot remove that file. The error names it;
- a database that is recreated for another run without emptying the uploads. The pictures of the run before stay, one for each post, and every repeat adds as many. The `orphan_sweep` task does not take them, because it lists a folder only after the import has written the folder's tables.

They are harmless, and the next emptying of staging's uploads takes them.

### 5. The content, and who wrote it

The content is invented, in Hungarian, and says that it is: posts (published, featured and drafts), information pages, authors, labels, colleagues under every heading, a menu with a submenu, notices of every priority and the canteen's week, Monday to Friday, of the day of the run. No name could be a person's, no text comes from the live site or from the legacy database, and every link leads to `example.org`. `src/domain/staging_seed/content.rs` holds all of it, with tests for these rules.

- **Through the same rules as an editor's save.** Every record goes through its input check and its model, and every body through the content write service, so it is sanitised and carries its integrity tag ([ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5, §6). A post and a page are saved twice, as in the admin: created as a draft or hidden, then edited with the body and published.
- **The actor is the system.** Every revision and every activity entry of a run names `Actor::System`, „Rendszer” in the log, and `created_by` is NULL ([ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2). No person made the content, and no account exists yet that could be named.
- **Pictures are generated.** Every post needs an index image. The task draws one, stripes in the post's colour, and stores it as an upload is stored, with the allow-list, the pixel budget, the optimiser and the free-space reserve. Authors and colleagues have no photo.
- **No scheduled post.** `posts.publish_at` is reserved and nothing may write it ([ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §1.6).
- **Not every kind of record.** Events, partner banners, Diáktoll issues, the site settings and the media library are not filled. Their screens are empty on staging until someone enters test content there, which is no fault. Guard 4 still requires the tables of the first four to be empty.
- **No account, and no password.** The operator creates the first account afterwards with the `create_account` task and `before_import:yes` (`AGENTS.md`, "The first account"). It has to be afterwards, because guard 4 refuses a database with an account.

### 6. Before the go-live

Until the go-live, staging belongs to the nightly rehearsal, which drops and recreates staging's database itself before every import (cutover.md §5.2). A run of this task in that time is refused while the last rehearsal's data is there. On a database that was just recreated it would run, and the rehearsal's import would then refuse its rows. The next night's rehearsal would recreate the database and be whole again. So the task cannot damage a rehearsal for longer than one night, but it has no use before the go-live either, and staging's switch is turned on only with or after that step.

## Consequences

**Positive**

- Staging can be clicked through right after the go-live step, on content that nobody has to clean of personal data.
- The content passes the same code as an editor's, so a rule that changes and breaks it fails a unit test and not the operator's run.
- `db seed` and its refusals do not change, so public-safety rule 1 needs no new exception: the task publishes no password and no key.

**Negative**

- The production image holds code that writes made-up content. The four guards are what makes that acceptable, and a change to any of them needs the care of a change to this ADR.
- The code holds production's name. A move of the school to another domain has to change it, and until then guards 1 and 3 hold the task alone, and guard 4 after the import (§2).
- The invented content is one more thing to keep up to date. A new kind of record is missing on staging until someone adds it here.
- Staging's operator types a host name that the task will not tell them.

**Follow-up work**

- `website_k8s`: staging's manifests set `STAGING_SEED_ENABLED=true`, with or after the go-live step, and production's never do. A change there needs the maintainer's approval.
- The private runbook: a line after the go-live step's emptying of staging, to run `staging_seed` and then `create_account`, in that order.

**What must be true in code and tests**

- Each guard refuses alone, with the other three open, and leaves no row and no file (`tests/tasks/staging_seed.rs`); the binary refuses with production's configuration, with and without the switch, and with each of production's addresses beside a staging's (`tests/cli/staging_seed.rs`).
- Production's name is refused in every spelling that a browser takes there, in each of the four settings, and a host is refused for its name exactly when it holds production's, by two property tests (`src/domain/staging_seed.rs`).
- Every table of the migrated schema is on the list of guard 4 or on a list of exceptions with a reason, so a migration that adds a content table has to decide.
- The switch is off in every committed configuration (`tests/boot/config_files.rs`).
- A run that fails at its last post leaves an empty database and an empty volume; a second run is refused.
- The sanitiser changes no body of the content, and every record passes the checks of an editor's save.
- The admin API answers the fields of every record as `content.rs` states them, and the public API shows the published ones and no other (`tests/tasks/staging_seed.rs`).

## Alternatives considered

- **Leave staging empty.** This was the recommendation of D363, because it has nothing to keep up to date and no risk. The maintainer chose the seed, so that staging can be used at once.
- **Let `db seed` run on staging.** Rejected: it creates an account with a published password, and staging runs production's environment, so the refusal would have to tell the two apart. ADR 0040 §3 to §5 stay whole this way.
- **An environment of its own for staging, `LOCO_ENV=staging`.** Rejected: staging would no longer test the configuration file that production runs, which is what staging is for.
- **Only the switch.** Rejected: one copied line of a manifest would then be all that keeps made-up content off the school's website.
- **The database's address as a guard.** Rejected: production's is internal, and this repository states no internal address. The emptiness of the tables says more about a database than its name does.
- **A question on the terminal instead of an argument.** Rejected: `oc exec` without a terminal cannot answer it, and "yes" is typed without reading. The host name has to be looked up.
- **A dump of real content without the personal data.** Rejected: the bodies themselves name people, and staging is emptied precisely to hold none of them.
- **Content from the admin's API, by a script.** Rejected: it needs an account first and leaves half of the content when it fails.

## References

- [ADR 0040](0040-local-seed-account-and-every-db-seed-refused-in-production.md) §3 to §5, [ADR 0014](0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4, [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2
- third decision register D363 (the question, its context and the options)
- [cutover.md](../cutover.md) §2 and §5.2, [data-migration.md](../data-migration.md) §4.2
- The WHATWG URL Standard, "Host parsing": https://url.spec.whatwg.org/#host-parsing
- PostgreSQL 18, "Explicit Locking", table-level lock modes: https://www.postgresql.org/docs/18/explicit-locking.html
