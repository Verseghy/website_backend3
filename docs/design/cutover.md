# Cut-over plan

This page outlines how backend3 takes over from backend1 (the Laravel/Backpack admin) and backend2 (the GraphQL public API). It covers what happens, in which order, what is checked, and how each step is undone.

The decision is recorded in [ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md), as amended by [ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md). The detailed operator runbook lives in the private `Verseghy/runbooks` repository: exact commands, credential handling, and backup and restore steps. This page is public, so it describes the target procedure only.

## 1. Summary

backend3 goes live in one evening:

- Editors stop saving in the old admin.
- The data is copied once into backend3's PostgreSQL database.
- The public site switches to backend3's REST API, and the new admin opens.

backend1 and its MySQL database stay up, read-only, as a reference view until the maintainer decides to retire them. backend2 and its Redis keep running, unchanged, on the frozen data, and retire together with them ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)). Nothing is retired automatically.

The public site stays up the whole time. During the freeze it shows the frozen MySQL content through backend2. After the promotion it reads backend3.

```mermaid
stateDiagram-v2
    direction LR
    state "Before - backend1 writes MySQL, backend2 reads it" as Before
    state "Window - old admin frozen, import, public site switched" as Window
    state "Flipped - new admin open, no content change yet" as Flipped
    state "Live - backend3 holds the newest content" as Live
    state "Retired - old stack decommissioned" as Retired
    Before --> Window : pre-flight passed
    Window --> Before : no-go and free rollback
    Window --> Flipped : go
    Flipped --> Before : free rollback
    Flipped --> Live : first content change
    Live --> Before : manual reverse move by the maintainer
    Live --> Retired : maintainer decision only
```

Throughout the plan, **at most one admin accepts writes at any moment**. Section 6 has the one exception, after a leak.

## 2. Components by phase

| Component | Before the window | In the window | Read-only parallel run |
|---|---|---|---|
| MySQL `verseghy` | read/write | `super_read_only = ON` | stays up, still read-only |
| backend1, old admin at `https://backend.microshift.verseghy-gimnazium.net/admin` | the admin | logins work, saves fail | reference view: read-only database, no write access to uploads |
| backend2 and its Redis | public API | serves the frozen data | running, unchanged: serves the frozen data to the website_frontend2 hub beta, old Angular bundles and the rollback path until decommissioning ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)) |
| PostgreSQL ([ADR 0002](adr/0002-postgresql-as-the-database.md)) | deployed, empty schema | import target | source of truth |
| backend3 at `https://backend3.microshift.verseghy-gimnazium.net` ([ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md)) | deployed, empty database, no accounts | import, then API and admin | `/admin`, `/api/admin`, `/api/v1` |
| `/storage/**` on `verseghy-gimnazium.net` and `backend.microshift.verseghy-gimnazium.net` ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md)) | separate media server, if the co-mount test passed; otherwise backend1 | fallback only: backend3 takes the volume after the freeze | separate media server, or backend3 in the fallback |
| website_frontend (Angular) | GraphQL build calling backend2 | REST build promoted | REST build calling `https://backend3.microshift.verseghy-gimnazium.net/api/v1` |
| website_frontend2 beta on the hub | calls backend2 | calls backend2, which serves the frozen data | unchanged, calling backend2; scaled down when backend2 retires (Q31) |
| The hub's monitoring of the edge and the public URLs ([ADR 0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md)) | running: the probes, the three edge scrapes, every alert and a working receiver (P18) | watched at the gate (G14) and in phase 8 | running |

**Media variants.** ADR 0015 chooses a separate unprivileged nginx for `/storage/**`, with backend3 co-mounting the uploads volume. That holds only if a co-mount test on a throwaway PVC passes. Otherwise backend3 serves `/storage/**` itself, at 1 replica with the `Recreate` strategy.

- With the separate media server, the `/storage` handover is a change of its own, made **before** the window. The same change removes backend1's `backend-storage` Route as an explicit runbook step, because Argo CD does not prune. The media server reads files only, so backend1 can keep uploading until the freeze.
- In the fallback, backend1 must release the volume before backend3 can mount it. That happens **in** the window, right after the freeze, and causes a `/storage` gap of about 1-2 minutes (research: gap-01 §3.2).

Either way, the old admin's pages still show images during the parallel run. Its image URLs go through the `/storage` path Routes, which point at the media server, or at backend3 in the fallback.

**backend3 writes nothing into the served tree before the freeze.** Until phase 2 takes away the old admin's write access, backend1 writes the uploads volume's served tree (`app/public` on the volume, which is backend3's `media.root`, `/data/app/public`; [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §3), and at most one admin writes at any moment ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) §7). With the separate media server, backend3 mounts the volume read-write from its first deploy, so the rule is kept by what backend3 does, not by its mount. Before the freeze it makes no write of any kind there:

- no entity image: a post's index or gallery image, an author's or a colleague's photo;
- none of the media library's writes ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §5): an upload, a replacement included, a new folder, a rename, a move, and the delete into the media trash and the restore from it;
- no sitemap: `sitemap.xml` at the root of the served tree, which backend3's `GenerateSitemap` worker writes ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §4). Every change of a published post or a visible page queues it ([public-api.md](public-api.md) §3), and so does the task `enqueue_sitemap`, which a daily CronJob is to run as `backend3-cli task enqueue_sitemap`; that CronJob is not made yet. Before the import the worker would replace the old site's file with one that lists no post, so until then it writes nothing ([ADR 0136](adr/0136-no-sitemap-before-the-import-of-the-posts-and-pages.md)). The import itself queues nothing. So the first change of a published post or a visible page after it writes the file, and that comes after the gate: a free rollback (section 9.1) still finds the old file. A daily run between the import and the gate would write it too early, so the CronJob's time must not fall into the window.

A rename or a move would do the most harm. Release 1 rewrites no link: it only lists the records that link to the file (posts, pages, menu items, notices, partner banners' links and events) before it acts, and refuses for a Diáktoll issue or a partner banner that uses it (ADR 0015 §5). Before the import backend3 holds none of these records, so it would list and refuse nothing, while the old site still serves the content that links the old path from MySQL, and the import would then carry those links over to a file that is no longer there.

Today the rule holds because production has no account before the cut-over import. Every entity image and every media-library write is an admin API request that needs a signed-in account with `manage media`, or with the edit permission of the entity whose image it stores ([ADR 0007](adr/0007-authorization-four-roles-enforced-on-every-operation.md), ADR 0015 §5). The pre-import invariant keeps production's `users`, and every other table that the import writes, empty until phase 4 (P9; `AGENTS.md`, "The pre-import invariant"; [ADR 0040](adr/0040-local-seed-account-and-every-db-seed-refused-in-production.md)): every `db seed` is refused there, the `create_account` task refuses there until the import has run, and its operator never passes `before_import:yes` in production. Nothing that runs without an account writes into the served tree before the freeze either: `orphan_sweep` lists no folder before the import, the sitemap's worker writes nothing until the activity log holds the `import` entries of the posts and of the pages ([ADR 0136](adr/0136-no-sitemap-before-the-import-of-the-posts-and-pages.md); research: DECISIONS R9 (D54)), and the import's extracted images and the pictures of the release-1 seed come in phase 4 (`seed_release1` refuses to run before the import, [ADR 0142](adr/0142-the-release-1-seed-as-the-last-step-of-the-import.md) §1). The `staging_seed` task, which fills an empty staging with made-up content and stores a picture for each post, never runs in production: four guards refuse it there, each by itself ([ADR 0113](adr/0113-a-staging-seed-task-with-four-guards-against-production.md) §2).

The window's checklist checks the condition that the rule rests on twice. The pre-flight checks P9 again, which includes that backend3's `users` and `activity_log` tables hold no row. Phase 4's import refuses a target in which a table that it writes holds a row ([data-migration.md](data-migration.md) §4.2). Every entity image and every media-library write needs a signed-in account, so a row of `users`, and an entity image also needs the row of its post, author or colleague, all of which are such tables. So a write made before the window stops the import instead of passing unseen, even one that left its file without an activity entry, as an upload whose request was dropped after its file was stored does. A change that would let anything write into the served tree before the freeze, such as a task that writes files or a production account made before the import, needs a guard of its own in the same change, as the pre-import invariant asks of every write before the import.

## 3. Roles

| Role | Who | Responsibilities |
|---|---|---|
| Window lead | the maintainer | runs the runbook, merges every `website_k8s` and `website_frontend` PR (decision R2; this project has no `website_backend2` PR, [ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)), runs every database step by hand, except those of the rotation in the window (section 11), enters the new passwords and keys of the rotation into 1Password (section 11), decides go/no-go, rollback, reverse move and decommissioning |
| On-call editor | one editor | checks content in the new admin, makes the first content change, tells the other editors |
| Agents | Claude Code sessions | build the importer and the smoke suite, open and hold PRs, report results. They run rehearsals only by triggering and reading the staging CronJob and its report. The dress rehearsal's database steps (the import run, the freeze and unfreeze, the reset, PostgreSQL read-only) are run by the maintainer by hand, because the committed guardrails (decision 37, [ADR 0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md)) keep agents' database commands to local databases. Agents never merge outside `website_backend3` and `Verseghy/runbooks`, and never decommission. |

## 4. Prerequisites

**Step zero: Retain first.** Before any `website_k8s` change that touches the `mysql` or `backend` Applications or the uploads PVC, the MySQL and uploads PVs are set to `reclaimPolicy: Retain`. This includes the media-server handover and backend3's co-mount. The PostgreSQL PV is set to `Retain` as soon as it is bound, before backend3's first production deploy (P9). Deleting an Argo CD Application deletes its PVC through the finalizer, and only `Retain` keeps the volume (research: SYNTHESIS §8 O25; decision 41). Check: `oc get pv -o custom-columns=NAME:.metadata.name,RECLAIM:.spec.persistentVolumeReclaimPolicy`.

The window is scheduled only when every row holds. Rows P1-P15 and P18 are checked again in the pre-flight on the day. There is no P5: [ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md) removed it, and the other rows keep their numbers so that references to them stay valid.

| # | Prerequisite | Why | How it is checked |
|---|---|---|---|
| P1 | Parity: every parity issue is closed by a merged PR that references it, or closed as a documented parity exception (Logs, Backups, newsletter; [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)) | the flip replaces backend1 completely; an ID is done when its closing PR is merged (decision 25a) | the GitHub Project board shows no open parity issue except PLT-31, PLT-32 and PLT-33, which happen in or after the window (ADR 0019 §2; PLT-33 stays open until decommissioning, [ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)), and every closed parity issue links a merged closing PR or the exception record |
| P2 | The import task is complete, and editors have signed the defect resolution list ([ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md)) | the window runs the import once and must not need hand fixes | the maintainer records the editors' sign-off in the private runbooks repository, with who signed and the date (ADR 0017); the public resolution-list PR carries only the date, no names; the list is merged after that record exists; the import's tests pass |
| P3 | Rehearsal exit criteria met (section 5.4) | proves the window on real data | rehearsal records |
| P4 | The Angular REST change is merged in `website_frontend` and built by PAC. Its Image Updater PR is open and held with `/hold`. | promotion becomes one merge | the PR points at the image built from the rehearsed `website_frontend` commit; no later frontend commit, or the newer image passed the same staging check. If staging uses a separate build configuration (open item 3), the production image is verified by G8-G11 before go. |
| P6 | The PVs of MySQL, the uploads volume and PostgreSQL still have `reclaimPolicy: Retain` (step zero) | re-check of step zero before anything is frozen | `oc get pv -o custom-columns=NAME:.metadata.name,RECLAIM:.spec.persistentVolumeReclaimPolicy` |
| P7 | Every dump for a rehearsal, and the final reference dump, uses `mysqldump --lock-all-tables` | the legacy tables are not transactional, so only a global read lock gives a consistent dump | the rehearsal and backup runbook commands |
| P8 | The backup runbook covers the PostgreSQL database and the new PVCs, and a PostgreSQL restore has been rehearsed on staging ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md)) | after the first content change PostgreSQL is the only current copy | runbook PR merged; restore drill recorded |
| P9 | backend3 runs in production against an empty, migrated database with no accounts. Its production Routes (`backend3`, `backend3-api-admin`, `backend3-api-v1`; ADR 0014) carry the ADR 0023 HAProxy connection and request-limit annotations from their first deploy. The annotations are verified against the MicroShift docs for the node's confirmed version. | proves the image, the routes, the router limits, the probes, the secrets and PostgreSQL under the cluster's default security policy before real data arrives | `/_ping` and `/_readiness` return 200; `/api/v1/openapi.json` is served; the annotations are present on the three Routes; an automatic Image Updater PR for backend3 has been seen; backend3's `users` and `activity_log` tables hold no row: no account exists that could have written into the uploads volume's served tree, and no `import` entry, such as the two that the sitemap's worker waits for (section 2) |
| P10 | The frontend pod can reach backend3's public host | the Angular site renders on the server and calls the API through the public router | an HTTP request from the frontend pod to `https://backend3.microshift.verseghy-gimnazium.net/_ping` returns 200 |
| P11 | The media variant is settled, and with the separate media server, `/storage/**` already runs on it | media must not depend on the window | on both hosts: images load, a missing file returns 404, a directory URL returns no listing, `Access-Control-Allow-Origin: *` is present, range requests work |
| P12 | The production hardening from ADR 0023 is live on backend3 | the admin is internet-reachable from day one (decision 35) | per-IP and per-account login throttling with lockout and backoff; `remote_ip` trusting only the router hop; capped public list sizes; `secure_headers` and the admin CSP present; the router annotations present on the three backend3 Routes. The tests of the repository show the parts that are code: the throttling in `tests/requests/auth_throttle.rs`; the client address in `tests/boot/config_files.rs` (`production_resolves_the_client_address_as_the_tests_do`), `tests/requests/request_log.rs` and `auth_throttle.rs` (`a_value_of_the_clients_own_neither_hides_nor_blames_an_address`); the list sizes in `tests/requests/public_sizes.rs`; the headers in `tests/requests/security_headers.rs`, `tests/boot/config_files.rs` (`production_sends_the_global_headers_that_the_tests_check`) and the unit tests of `src/controllers/admin_ui.rs`, while the admin E2E fails on a violation of the CSP. Only the deployment can show that it runs this configuration and that its Routes have the annotations |
| P13 | Every manifest change of the window and of its rollback is a pre-opened, held `website_k8s` PR | Argo CD syncs from Git and does not self-heal, so live edits would drift or be reverted | PR list in the runbook. The website_frontend2 hub beta is not in GitOps; its scale-down is a hand step of the decommissioning (section 10), not of the window. |
| P14 | The release-1 seed of ADR 0019 is ready: the three partner banners (images copied to the uploads volume), the site settings and one Diáktoll issue, from what the current Angular build hard-codes. No notice is seeded. The task `seed_release1` writes them from the reviewed files of `data/seed/release1/`: `backend3-cli task seed_release1 report:<the directory of the import's report>` ([data-migration.md](data-migration.md) §13 item 7). | the promoted build reads them from backend3 (Q29), and the site should look the same after the flip | the maintainer has reviewed the seed files; the seed runs in the nightly rehearsal (section 5.2) and passes when the task exits with 0 and the report directory holds `release1-seed.json`; the smoke suite (`smoke_public_api`, section 5.2), whose `banners`, `settings` and `diaktoll` checks hold the three answers to their schemas, and page checks on staging |
| P15 | Credential rotation is prepared and rehearsed on staging (section 11) | rotation is the first phase of the window | runbook inventory complete and confirmed (section 13, item 9); the maintainer has prepared in 1Password every new value that can be made beforehand (section 11) |
| P16 | The node's spare capacity covers the parallel run (backend1, MySQL, backend2 and its Redis, PostgreSQL, backend3, media server, frontend). backend2 and its Redis are counted as running, because they keep running until decommissioning ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)); their memory limits are 512 MiB of the 2 GiB already committed on the node ([ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md); research: SYNTHESIS §1.5.1). | the old stack keeps running beside the new one | node capacity read before scheduling (research: SYNTHESIS §8 O13). If it fails, the window is not scheduled and the maintainer decides how to add capacity. Scaling down or removing backend1, MySQL, backend2 or its Redis is never proposed as the remedy (decision 41, ADR 0026). |
| P17 | Editors know the date one week ahead (section 12) | they must not plan saves for that evening | message sent |
| P18 | The hub's monitoring of [ADR 0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) runs in production: the probes of the public URLs, the scrapes of backend3's, the media server's and PostgreSQL's metrics ports on the edge, every alert of its §4, and a working receiver: the webhook of a Discord channel of its own (ADR 0112 §5; research: DECISIONS R75 (D351), R84) | from go on, backend3 is the only writable admin; the maintainer made all of the monitoring a precondition of the go decision (research: DECISIONS R74 (D346)) | every probe target and each of the three edge scrape targets is up; every rule is loaded and no `critical` alert fires; an alert of the hub project, routed as ADR 0112 §5 says, has reached the Discord receiver (ADR 0112 §6) |

## 5. Rehearsals

### 5.1 Staging

Staging is a namespace on the LAN-only hub cluster (Q42). Only developers use it. It runs:

- PostgreSQL and backend3 with the same images as production;
- a throwaway MySQL loaded from the newest production dump;
- a copy of the uploads, for the media server, for the images the import extracts and for the import's check that every file its rows name exists ([data-migration.md](data-migration.md) V7);
- the media server;
- the Angular REST build, configured for the staging API (see open items);
- for the dress rehearsal, backend2 and, if it can run there, backend1.

**The copy of the uploads** is brought up to date after the dump is taken, or a file uploaded in between fails V7. The update only adds files. The old admin deletes the files of a deleted record, which the dump may still hold, and the copy keeps the extracted images of earlier nights ([data-migration.md](data-migration.md) §11.1) and the pictures of the release-1 seed, which is why a changed one needs a new file name (`data/seed/release1/README.md`).

**Data rules.** The dumps contain the 40 admin accounts with e-mail addresses and password hashes. Production data stays on staging. It is never committed, attached to an issue, pasted into a PR or used in CI. CI uses synthetic fixtures with the production-only shapes (Q25b). Only pass/fail results and aggregate counts leave staging.

### 5.2 Nightly rehearsal

A scheduled job on staging (a Kubernetes CronJob, as in [ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md)) runs every night:

1. Load the newest dump into the throwaway MySQL. The dump is taken with `--lock-all-tables`. The copy of the uploads must be at least as new as the dump (section 5.1), or the import fails on V7. How both reach staging is in the private runbook.
2. Drop and recreate staging's PostgreSQL database, then run the migrations with `backend3-cli db migrate`, which also sets up Loco's job queue table, so staging's running backend3 becomes ready again without a restart ([ADR 0075](adr/0075-loco-s-job-queue-table-set-up-after-the-migrations.md)).
3. Run the import task against the throwaway MySQL, first with `mode:dry-run` and then with `mode:apply`, each with a report directory of its own and otherwise the same arguments, and compare the two reports with `compare_import_reports` ([data-migration.md](data-migration.md) V12, §11.4): the step passes only when the task exits with 0, which it does for two equal reports alone. Then run the release-1 seed (P14) with the `apply` run's report directory: `backend3-cli task seed_release1 report:<that directory>`. The step passes only when the task exits with 0 and has written `release1-seed.json` there; the exit code alone does not tell, because a run that finds the task's lock held exits with 0 too. Then run the `content_normalize` dry run as phase 4 of the window runs it (section 6), with its check G15 (section 7).
4. Save both import reports, without their `.diff` files ([data-migration.md](data-migration.md) §11.3), the seed's among the second one's files, and the `content_normalize` report.
5. Run the smoke suite against staging's `/api/v1`: `smoke_public_api` (below). The step passes only when the task exits with 0, which it does only when every check passed.
6. Record the result.

The **import report** is machine-readable. It contains:

- per-table counts: source rows, imported rows and the expected delta, with every delta traced to a rule in the resolution list or the import rules (ADR 0017);
- the defects: every instance the import found and every entry or row it refused, all of them in the dry run, which goes on past each and exits non-zero at its end, while `apply` stops at the first ([ADR 0047](adr/0047-import-dry-runs-collect-every-defect-and-refusal.md)); beside it, the editors' sign-off sheet `signoff.md` ([data-migration.md](data-migration.md) §8.2);
- integrity results: every constraint created and every check at zero, among them V5 and V6, which compare every stored body with its source ([data-migration.md](data-migration.md) §10);
- the normalisation summary: rows changed per rule, and the images extracted to `/storage/uploads/posts/<id>/`;
- sequence checks: the next value of the identity sequence of every table whose ids MySQL issued is above `max(id)` and not below the legacy `AUTO_INCREMENT` ([data-migration.md](data-migration.md) V3);
- account counts: users, role assignments per role, direct grants and the dropped orphan role row ([data-migration.md](data-migration.md) V10);
- run time.

The release-1 seed's rows are not in it. `seed_release1` writes them after the import's report is complete, and that report must stay comparable with the dry run's, so the seed has a file of its own beside it, `release1-seed.json`: 3 partner banners, 1 site-settings record, 1 Diáktoll issue, 0 notices, the number of pictures and the SHA-256 of the seed file (P14).

The **smoke suite** is read-only: it sends GET requests only. It checks backend3 on its own, endpoint by endpoint, against the REST spec and the production-only shapes. It does not diff against backend2. That harness was rejected (Q25b).

It is the task `smoke_public_api` (`src/tasks/smoke_public_api/`, its rules in `src/domain/smoke/`):

```sh
backend3-cli task smoke_public_api \
  base_url:https://backend3.microshift.verseghy-gimnazium.net \
  media_base_url:https://backend.microshift.verseghy-gimnazium.net/storage \
  report:/tmp/smoke-1
```

| Argument | What it is |
|---|---|
| `base_url` | the server to check: `http` or `https`, a host and at most a port. It is the only address that the task asks. On staging, the address of backend3's Service inside the cluster will do. Over `https` the server must send a certificate for that host that a public authority signed, with every certificate in between; the task trusts the Mozilla roots alone, and this cannot be switched off. For a server with another certificate, give its `http` address inside the cluster. |
| `media_base_url` | the base that every address of a picture or a file must start with: the `MEDIA_PUBLIC_BASE_URL` that the server is meant to have. It is an argument, because a base read from the server's own answers would agree with a wrong setting. |
| `report` | a new or an empty directory outside `settings.media.root`. The run writes `summary.json` and `summary.md` into it. |

| Check | Passes when |
|---|---|
| `readiness` | `/_readiness` answers `200` |
| `contract` | `/api/v1/openapi.json` is the document of the binary that runs the task; for another version, the failure says both |
| `operations` | every operation of the document was asked for, and nothing that a visitor may ask for is unknown to the suite |
| `home_paging` | paging through the home list gives every published post exactly once, in order, to the end |
| `archive` | the months of the archive add up to the same posts, and each month lists as many as the index says |
| `posts` | every one of these posts answers `200` with an author, a date and an index image |
| `authors`, `labels` | the page and the full list of every author and label that a post names give exactly the posts that name them |
| `search` | a word of a post's title finds that post, a term that nothing holds finds nothing, and a term that is too long is refused |
| `site_pages` | the pages that the site's templates link to answer `200` ([public-api.md](public-api.md) §3) |
| `menu` | the menu has at most two levels, each item has the slug or the kind of link that its type asks for, and every page that it links to answers `200` |
| `canteen` | no week has two days of one date or a day of another week, and `/canteen/current` gives this week and the next |
| `events` | every month gives events of its own grid only |
| `colleagues`, `notices`, `banners`, `settings`, `diaktoll` | the answer keeps its schema; an empty list passes |
| `media_addresses` | every address of a picture or a file in every answer is that of one file below `media_base_url`, and every picture in an HTML body has the address of a file below `/storage/uploads/` |
| `html_bodies` | no body holds a script or an event attribute |
| `caching` | one answer of every operation has the CORS header, `Cache-Control`, a weak `ETag` and a `304` with an empty body for it |
| `errors` | an unknown record, a wrong parameter and an unknown address answer their documented error in the JSON envelope |

Every answer, also a refused one, is held to the schema that the document declares for it, by the check that asked for it.

- **What a run says.** It goes on after a failure, names every failed check at the end and exits with 1. A check that could not look at everything says `NOT RUN` with the reason and is never a pass, so a run against an empty database fails. A run that finds another one's lock asks nothing, prints a line that starts with `SKIPPED` and exits with 1 ([ADR 0143](adr/0143-a-skipped-smoke-run-fails.md)). The last line starts with `PASSED` or `FAILED`. The counts of a passed run, such as the posts of `home_paging`, can be compared with the import report, whose published-post count they repeat.
- **What it does not say.** The output and both files hold names of checks, counts, routes without their values, status codes and ids of posts, never a title, a name, a slug of the data, a searched word or an address with a value in it. A problem of the canteen or the events is given with a number: that of the week or the month, counted from the one that holds the oldest post.
- **What of it may leave staging.** The verdict, the outcome of each check and the counts, as section 5.1 allows. A line that says what is wrong can name single posts by their ids, or an item of the menu, a week or a month by its number. That is neither a result nor an aggregate count, so these lines stay with the run's report on staging or in the private runbooks ([public-api.md](public-api.md) §16.4).
- **What it asks of the server.** One request at a time over one connection, at most ten a second, a tenth of what the router lets one address ask for ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §7). A `503 server_busy` is tried again up to three times after the time that the server asks for, and every such try is counted in the output. For the counts of production's data in the documents (541 published posts since 2014, 1,179 canteen days, 293 events) a run sends about 1,900 requests and takes about four minutes, and its process needs some 70 MB of memory: measured on 2026-12-25 with invented rows of about these counts, with debug builds of the task and of a server on the same machine. Most of that time is the pause of a tenth of a second between two requests, and a slower server makes the run longer. A request may take 30 seconds and a run 30 minutes.
- **It counts as reads.** The task writes nothing to a database but takes its lock there. The server that it asks counts its requests all the same ([public-api.md](public-api.md) §15): every run adds at least one read to every published post and to every page that the templates or the menu link to. The nightly runs ask staging, whose database is new every night; on production, the run of G8 counts, and any later one that somebody starts by hand.
- **Where it runs.** Anywhere that reaches the server and a PostgreSQL for its lock: that database is only locked, never written, and may be read-only. It runs with `oc exec` in a backend3 pod as well as in a Job of its own.
- **Which weeks and months it asks for.** The weeks of the canteen and the months of the events from the one of the oldest published post to eight weeks and twelve months ahead. Days before the first post or further ahead are not looked at. The import's checks look at every row.
- **What it leaves to the import.** It never sees the legacy rows. That a media address is the one that backend2 gave, the served order of the menu and the wall times of the events are checked by the import, V15, V9 and V11, and that its file exists by V7 ([data-migration.md](data-migration.md) §10).
- **While somebody edits,** a post that is published between two requests can look like a difference between two lists. Nobody edits on staging, nor in the window before the go decision.

**After the go-live** the rehearsals end, and staging's real data goes: its database is recreated and migrated, and its uploads volume is emptied (research: DECISIONS R80 (D362); the steps are in the private runbook). An operator can then fill the empty database with invented content by hand, with the `staging_seed` task ([ADR 0113](adr/0113-a-staging-seed-task-with-four-guards-against-production.md); `AGENTS.md`, "The staging seed"). It has no use before that: a rehearsal that found its rows would be refused by the import until step 2 of the next night removed them.

### 5.3 Dress rehearsal

At least once before scheduling, the whole window (section 6) runs on staging with the old stack present. The maintainer runs its database steps by hand (section 3):

- the credential rotation;
- the freeze, then a restart of the frozen MySQL pod, which must come back still read-only;
- the final dump under the freeze;
- the import, the promotion and the go/no-go checks;
- a rollback before the first content change, including the unfreeze: `SELECT @@GLOBAL.read_only, @@GLOBAL.super_read_only;` returns `0 0`, and again after a MySQL restart; then a second run through to go;
- the reverse-move steps of section 9.2, including making PostgreSQL read-only and the list of `export_activity`;
- a timing for every phase.

### 5.4 Exit criteria

ADR 0003 section 2 decides the dress rehearsal and the same-day rehearsal. Only the number of nights in the first criterion is a proposal that waits for the maintainer (open item 7).

- The nightly rehearsal has passed every night for the last 7 nights (proposed number).
- At least one dress rehearsal has completed, and its timings fit the 1-3 h freeze budget.
- On the day of the window, a same-day rehearsal against that day's dump has passed.

## 6. The window

T0 is the moment of the freeze. The times follow research gap-02 §4.5, without its backend2 step at T+30, which [ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md) removed. The freeze budget is 1 to 3 hours, and everything after T+20 is reserve for checks.

```mermaid
flowchart TD
    PF["Phase 0 - pre-flight"] --> S{"Start?"}
    S -->|no| C["Cancelled, nothing changed"]
    S -->|yes| R["Phase 1 - rotate credentials"]
    R --> RC{"Old admin, public site and backend3 healthy?"}
    RC -->|no| RS["Restore previous values and stop"]
    RC -->|yes| F["Phase 2 - freeze the old admin"]
    F --> D["Phase 3 - final dump with lock-all-tables"]
    D --> I["Phase 4 - import, seed, content_normalize dry run, then PostgreSQL backup"]
    I --> U["Phase 5 - promote the Angular REST build"]
    U --> G{"Phase 6 - go or no-go"}
    G -->|no-go| RB["Free rollback, section 9.1"]
    G -->|go| A["Phase 7 - open the new admin"]
    A --> CL["Phase 8 - close the window"]
    CL --> PR["Read-only parallel run"]
```

| Phase | T | Step | Check | If the check fails |
|---|---|---|---|---|
| 0. Pre-flight | T-60 min | Read the same-day rehearsal result. Re-check P1-P15 and P18. Confirm that Tide merges and Argo CD syncs today. Record the rollback reference: the current frontend image tag. | all green | do not start; nothing has changed |
| 1. Rotation | T-30 min | Rotate the credentials (section 11) and restart their consumers, but not MySQL. | old admin login works; public site serves; backend3 `/_readiness` returns 200; each of the hub's three edge scrape targets is up again with the rotated token (P18; [ADR 0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §1) | restore the previous values and stop; no freeze is set yet |
| 2. Freeze | T0 | On MySQL: `SET PERSIST super_read_only = ON;`. Merge the held PR that mounts the uploads volume read-only in backend1 (or removes it in the fallback) and moves its sessions, cache, compiled views and logs to an `emptyDir`. In the fallback media variant, that PR also gives the volume and the two `/storage` Routes to backend3. Tell the editors. | `SELECT @@GLOBAL.super_read_only;` returns 1; old admin login still works; a test save in the old admin fails; the public site serves; `/storage` works on both hosts | revert the PR; unfreeze with `SET PERSIST super_read_only = OFF; SET PERSIST read_only = OFF;` and check that `SELECT @@GLOBAL.read_only, @@GLOBAL.super_read_only;` returns `0 0`; stop |
| 3. Final dump | T+1 min | `mysqldump --lock-all-tables` | gzip test passes; the dump ends with the `-- Dump completed` trailer | retry once, otherwise roll back |
| 4. Import | T+2 min | Run the import task in `apply` mode with `oc exec` in the running backend3 Deployment, with the explicit arguments of [data-migration.md](data-migration.md) §4.1. The source connection string reaches the task through `IMPORT_SOURCE_DATABASE_URL`, never as a command-line argument; the private runbook has the exact commands. The task reads the frozen MySQL with read-only access and writes the empty, migrated PostgreSQL. Then run the release-1 seed (P14) in the same Deployment, with the import's report directory: `backend3-cli task seed_release1 report:<that directory>`. It is done when it exits with 0 and `release1-seed.json` is in that directory. After any failure, mend what its message names and run the same command again: it goes on from whatever the failed run left, and writes nothing when the seed is already there ([data-migration.md](data-migration.md) §13 item 7). Then run `content_normalize` in the same Deployment ([editor.md](editor.md) §8.3) as a dry run, its default mode, which writes nothing to the database, with `report:` naming a new, empty directory outside `settings.media.root`; copy the report over the volume's mount on the server, not out of the pod ([editor.md](editor.md) §8.3, "The commands"), then remove that directory, so that no report stays behind (research: DECISIONS R71 (D337)). The run must select no row: every body that the import wrote verifies under the production key before the public flip (G15, notes below). Then take a PostgreSQL backup with the runbook tooling. The dress rehearsal uses the same mechanism. | G1-G7 and G15 in section 7 | no hand fixes: re-run from scratch once, otherwise roll back |
| 5. Public flip | T+10 min | Release the hold, approve and merge the frontend Image Updater PR; Argo CD syncs. | G8-G11 | revert the tag; roll back |
| 6. Gate | T+20 min | The maintainer decides go or no-go. | all of section 7 | free rollback, section 9.1 |
| 7. Admin opens | T+20 min | Editors are told the new admin is open. The on-call editor logs in at `https://backend3.microshift.verseghy-gimnazium.net/admin` and makes a small test content change, which marks the point of no return (section 8). | the change shows on the public site; the activity log records it | before that change: free rollback; after it: section 9.2 |
| 8. Close | T+20 min to the end | Watch backend3's logs, the public site and the hub's alerts (P18). Write the window report: timings, check results, aggregate counts. Announce the end of the window. | no HTTP 5xx responses and no ERROR lines in backend3's logs (`oc logs`) for 30 minutes (proposed threshold, open item 7) | fix forward |

The import runs inside the backend3 pod because that pod mounts the uploads volume in both media variants, and the import writes the extracted inline images there.

Notes:

- **Every manifest change goes through Git.** Argo CD runs with prune and self-heal off. A live `oc scale` or `oc edit` of a GitOps-managed object would be undone by the next sync, or would silently drift. The window lead may trigger an Argo CD sync instead of waiting for its poll.
- **Live actions that change no manifest.** These are the only steps outside Git: the MySQL `SET PERSIST` statements; in the rotation, the forced ExternalSecret refresh, the changes of the accounts and passwords in the databases, the renewal of the token for the edge's metrics and the rollout restarts; the import run, the release-1 seed and the `content_normalize` dry run; the PostgreSQL backup; in a rollback, the backend3 database reset; in a reverse move, the PostgreSQL read-only setting and the backend3 restart; after a leak, the exception of the next note.
- **What lifts the freeze.** A rollback or a reverse move (section 9), and one exception after a leak ([ADR 0134](adr/0134-the-cut-over-s-rotation-and-the-freeze-after-a-leak.md) §4). MySQL refuses to change a password while it is frozen. If a MySQL password leaks after the freeze, in the window or in the parallel run, the freeze may be lifted for less than a second to replace it, only for that and only with the maintainer present: "Yes, for a leak only, with you present" (the maintainer's answer of 2026-12-23; research: DECISIONS R87 (D382)). In that moment the old admin could save something, so afterwards it is checked that the freeze is back and that nothing was written meanwhile. The steps are in the private rotation guide (section 11).
- **The import reads the frozen production MySQL directly.** It never writes to MySQL. The final dump is the reference copy of the same frozen state.
- **The import's only files** are the inline images it extracts to `/storage/uploads/posts/<id>/` (ADR 0017). They are new files and never overwrite existing ones. The release-1 seed adds its three pictures in `uploads/partnerbannerek/` in the same way ([ADR 0142](adr/0142-the-release-1-seed-as-the-last-step-of-the-import.md) §4). After a rollback all of them stay on the volume, unused and harmless, and the next window's runs take a file with the same content as it is.
- **The import's report is compared outside the pod (G3).** In phase 4, once the release-1 seed has written `release1-seed.json` into the import's report directory, the directory is copied to where the rehearsal's `apply` report is kept privately, in the way that [editor.md](editor.md) §8.3 ("The commands") gives for the `content_normalize` report, with four of its files but without its two `.diff` files, which nobody copies out of the pod ([data-migration.md](data-migration.md) §11.3), and only then removed: the seed refuses to run without the import's report, and G2 reads the seed's file in the copy. `compare_import_reports` then runs there on the two directories: it needs both on one file system, and a backend3 database for its task lock alone, which can be a local one.
- **No hand edits to imported data.** A data problem is a no-go. It gets fixed in the importer or the resolution list and rehearsed again.
- **Every body verifies before the flip.** The importer stores each body with its tag under the production key ([ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) §6, [editor.md](editor.md) §9), so right after the import `content_normalize` selects no row (V13, [data-migration.md](data-migration.md) §10). The dry run of phase 4 checks this before the backup and before phase 5 sends public traffic (G15). A body that does not verify would be sanitised again on each public read of its post or page unless the cache holds its copy, under the two permits that the editors' saves use, and a copy over 32 KiB is never cached ([ADR 0108](adr/0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md) §1, §2), so a burst of reads could make reads and saves answer `503 server_busy`. The run changes no body. A row that it selects is a fault of the importer or of the key's configuration, which is fixed in the importer or the configuration and rehearsed again, never by re-tagging or rewriting imported bodies in the window (the note above): G15 fails, and phase 4 runs again from scratch once, otherwise the window rolls back. The import itself has compared every stored body with its source by then (V5 and V6, [data-migration.md](data-migration.md) §10).

## 7. Go/no-go checks

All checks must pass. Any failure means no-go.

| # | Area | Check | Pass criterion |
|---|---|---|---|
| G1 | Import | Exit status and report | exit 0; report saved |
| G2 | Import | Per-table counts | imported = source plus or minus the expected delta, and every delta is traced to a rule; `release1-seed.json` is beside the import's report and its `rows` are 3 `banners`, 1 `site_settings`, 1 `diaktoll_issues` and 0 `notices` (the seed task writes it only after its commit, and only when the tables hold exactly these rows) |
| G3 | Import | Report against the same-day rehearsal: `compare_import_reports a:<the rehearsal's apply report> b:<the final import's report>` ([data-migration.md](data-migration.md) §11.4), with the same `resolutions` and `storage_root` paths in both runs; run outside the pod, where both directories are (the notes of section 6) | identical (exit 0), except rows written after the rehearsal's dump; those rows are listed: the task then exits with 1, names every row that differs and ends with a line that starts with `DIFFERENT` (any other failure, a skipped run included, has compared nothing), and G3 passes only once a person has checked each of them against what was edited after that dump. A changed account shows only as a difference of `accounts.digest`, without its id |
| G4 | Import | Integrity | all constraints created; all integrity checks at 0 |
| G5 | Import | Sequences | the next value of the identity sequence of every table whose ids MySQL issued is above `max(id)` and not below the legacy `AUTO_INCREMENT` ([data-migration.md](data-migration.md) V3) |
| G6 | Import | Accounts | imported users = source `users` rows (40 in the 2026-10-23 dump); imported role assignments = source `model_has_roles` rows minus the dropped orphan assignment (43 of 44 in that dump), with per-role counts equal to the source's minus the orphan; imported direct grants = source `model_has_permissions` rows (4 in that dump); every per-role delta is traced to a rule in the report ([data-migration.md](data-migration.md) V10) |
| G7 | Backup | PostgreSQL backup after the import | completes and passes the runbook's validation |
| G8 | API | `/_readiness` and the smoke suite against production `/api/v1`: `smoke_public_api` with production's public addresses as `base_url` and `media_base_url` (section 5.2) | 200; every smoke test passes: the task exits with 0 and its last line starts with `PASSED` (a skipped run fails) |
| G9 | Public site | Every page in the list below renders from backend3 | content visible in a browser; no "Ismeretlen hiba történt!" message; the server-side response is 200. For `/posts/:id` and the preview link, the server-rendered HTML contains the title and body. Other pages render their content in the browser, as today; `/misc/diaktoll` is not server-rendered. |
| G10 | Public site | Media | images load on both hosts; the Diáktoll PDF opens |
| G11 | Public site | Preview | a draft's preview link with its token renders the draft |
| G12 | Admin | The maintainer and the on-call editor log in | existing passwords work; each sees the menus their role allows |
| G13 | Rollback | Readiness | the revert PRs are open; backend2 is still running |
| G14 | Monitoring | The hub's monitoring of P18 ([ADR 0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §6), a precondition of the go decision (research: DECISIONS R74 (D346)) | every probe target and each of the three edge scrape targets is up; every rule is loaded and no `critical` alert fires; the receiver passed P18 in the pre-flight |
| G15 | Import | The `content_normalize` dry run after the import and the seed, before the backup and the public flip (phase 4; [editor.md](editor.md) §8.3; [ADR 0108](adr/0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md) §2) | exit 0; its `summary.json` has `complete: true` and counts 0 `retag`, 0 `rewrite`, 0 `refused` and 0 `skipped` for both posts and pages, so it selected no row and every body verifies under the production key at the fixed point ([data-migration.md](data-migration.md) V13) |

Public page list for G9:

| Page | Path | What must show |
|---|---|---|
| Home | `/` | newest posts and the featured carousel; paging with "Több betöltése" reaches every published post (the count equals the report's published-post count, back-dated posts included) |
| Post | `/posts/:id` | title, body, gallery, author link, labels |
| YouTube embed | `/posts/:id` of an imported post with a YouTube embed | the video plays in a browser, with no error 153. YouTube blocks playback without the HTTP Referer, which the stored `referrerpolicy` sends, so the check plays the embed on the post page; an embed URL opened on its own sends no Referer ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D137) |
| Archive | `/archive` | months; one month opened lists its posts |
| Canteen | `/canteen` | this week and next week |
| Events | `/events` | open a month that holds imported events; start and end times equal the old admin's values |
| Information | `/information/:slug` | the page; the sidebar menu order equals today's served order ([data-migration.md](data-migration.md) §6.11), with the 5 unpositioned items first in their sections |
| Page | `/pages/:slug` | the page; the slugs hard-coded in the Angular templates resolve |
| Search | `/search/term/:term`, `/search/label/:id`, `/search/author/:id` | results |
| Colleagues | `/misc/colleagues` | the grouped list |
| Diáktoll | `/misc/diaktoll` | the PDF viewer loads the issue |
| Release-1 additions | site-wide | partner banners, footer contact details and the Diáktoll issue look as before the flip |

## 8. Point of no return

The point of no return is the **first write through the admin API**, apart from the exceptions below. This includes every create, update or delete of an admin-editable entity, and every media-library upload, rename, move and delete.

These do not count: logins and logouts with their bookkeeping (throttle counters, `token_version`, last-login time), bcrypt-to-Argon2id rehashes ([ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md)), and changes to one's own account (password change, TOTP enrolment). Public read counters are not admin writes and do not count either. A rollback loses all of these. Losing logins and rehashes costs nothing, because MySQL still holds the old password hashes. Account changes made before the first content change, such as a new password or TOTP enrolment, are lost too. Editors are told this.

## 9. Rollback

### 9.1 Before the first content change: free

The order keeps one writable admin at a time. backend3 closes before the old admin unfreezes.

| Step | Action | Result |
|---|---|---|
| 1 | Merge the PR that restores the recorded frontend tag; Argo CD syncs. backend2 and its Redis kept running, so nothing has to be scaled up ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)). | the public site reads backend2 |
| 2 | Reset backend3's database to the empty, migrated schema. This is done by hand by the maintainer, because the agent guardrails refuse database-destroying commands outside localhost. | the new admin has no accounts and cannot be used |
| 3 | Revert the freeze PR: backend1 gets its write access to the uploads volume back, and in the fallback the volume and the `/storage` Routes return to it. | uploads work in the old admin |
| 4 | `SET PERSIST super_read_only = OFF; SET PERSIST read_only = OFF;` Setting only `super_read_only` to OFF would leave `read_only` ON. | `SELECT @@GLOBAL.read_only, @@GLOBAL.super_read_only;` returns `0 0`; the old admin saves again |
| 5 | Tell the editors. Write the report. Fix the cause in the importer, backend3 or the frontend, rehearse it and reschedule. | — |

This takes minutes and loses no content. Rotated credentials stay rotated.

### 9.2 After the first content change: fix forward

PostgreSQL now holds changes that MySQL does not. The default is to **fix forward**: backend3 fixes go through normal PRs and the normal image promotion.

The maintainer alone may order a **reverse move**. It is manual by design. No reverse-sync code exists. One task lists what has to be redone, `export_activity`, and it only reads.

Before step 1, everyone who will re-enter changes signs in to the new admin, and stays signed in: on a read-only database nobody can sign in (below), and step 5 reads the records there.

1. Make backend3's database read-only with `ALTER DATABASE <db> SET default_transaction_read_only = on`, then restart backend3 so every connection picks up the setting. backend3 boots and stays ready against a read-only database (ADR 0003). The mechanism is rehearsed in the dress rehearsal.
2. Check that backend2 still answers on `/graphql`. G13 checked it only in the window, and backend2 may have run unattended for months since. Until it answers, the tag is not restored. Then restore the recorded frontend tag. backend2 and its Redis kept running, so the public site reads backend2 again ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)).
3. List the content changes made since go-live from the activity log ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md)), and the media operations (`media_upload`, `media_rename`, `media_move`, `media_delete`), with the task below, in the backend3 pod. Undo renames and moves on the volume, and restore deleted files from the media trash, before re-entering content.
4. Restore backend1's write access to the uploads volume, then unfreeze MySQL with `SET PERSIST super_read_only = OFF; SET PERSIST read_only = OFF;` and check that `SELECT @@GLOBAL.read_only, @@GLOBAL.super_read_only;` returns `0 0`.
5. Re-enter the listed changes by hand in the old admin, in the order of the task's `summary.md`. Files uploaded through the new media library stay on the same volume under the same paths, so re-entered content can link to them.

This path exists because the read-only parallel run keeps backend1, MySQL and backend2 alive.

**The list of step 3** (`src/tasks/export_activity.rs`):

```sh
backend3-cli task export_activity since:<the instant of the go-live, such as 2027-01-15T21:30:00+01:00> \
  report:<a new or empty directory, outside the served tree>
```

- `since` is an RFC 3339 instant with its offset from UTC, `+01:00` in winter and `+02:00` in summer time, or `Z`. An entry of exactly that instant is listed. The task refuses a time without an offset, an instant in the future, and one before the first entry of the log, because the log then does not go back that far.
- `report` is a private directory that outlives the pod, never below `settings.media.root`. The report names accounts by id and files by path: copy it over the volume's mount on the server, not out of the pod, whose image has no `tar` for `oc cp`, and remove it from the volume afterwards.
- `summary.md` is the list to work through: the media operations, the newest first, as they are undone, and then each kind of record after those that it points at. Every record has its entries, and one line that says what to do about them all together, such as "Set `published`, `title` as `<address in the new admin>` shows it now". A record that came from the old admin has the same id there. The notes of the kinds name the exceptions: the old admin still has every label and canteen day that the import merged or left out as a duplicate, and does not have an author that the import added (D8, D6 and D2 of [data-migration.md](data-migration.md) §8.1).
- The old admin has no hidden pages, so whatever is entered there is public at once. The list says so at every page: a page that is hidden in backend3 is not entered, and one that was hidden since is deleted there.
- `changes.jsonl` has one line of JSON for each entry, by time: resource, id, action, account, the time in UTC and in Budapest, the names of the changed fields, both paths of a media operation, both parents of a moved menu item. Its last line has the numbers.
- Neither file names a title or another content of a record: a title can be that of a draft or of a record that was deleted for good. The import's reports keep the same rule. The entries of the importer and of the system, and those about sign-in and accounts, are counted and not listed.
- The exit code 0 with the line `listed <number> entries` means a complete report. A run that fails leaves no file. A run that finds another one at work says so, writes nothing and exits with 0 too ([ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4), so look at the directory: it is complete when it has a `summary.md`.
- On a database that still takes writes the task runs too, for the dress rehearsal, and the summary says that a later change is missing from it. The task can tell this only of a new session. A backend3 that was not restarted in step 1 may go on writing all the same, so the list is complete only after that restart.

**What backend3 does on a read-only database** (`tests/boot/read_only_database.rs`):

- Every route of `/api/v1` answers as before. A refused flush of the read counts is one warning, and the counts wait in memory for the next one, as long as the process runs.
- The queue's worker says once that it waits, and asks again after 5 seconds and then ever more rarely, up to once a minute. A process that was started before step 1 still has Loco's own loop, which writes 12 error lines a minute, so step 1's restart ends that too.
- Nobody can sign in: the answer is the same general `500` for a right and a wrong password, with two error lines for each try. A try that backend3 cannot count gets no other answer, or passwords could be guessed while nothing is counted ([ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md) §4, [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3). A session that was opened before goes on, for reading, until its absolute limit of 12 hours or 2 hours without use. Whoever needs longer has to sign in again, which works only while the database takes writes.

**To take writes again**, after a rehearsal or when the reverse move is called off, the statement needs a transaction that may write, because a session of this database starts read-only: `BEGIN READ WRITE; ALTER DATABASE <db> RESET default_transaction_read_only; COMMIT;`. backend3 goes on by itself, but a session keeps the setting with which it began, and a pool may keep one for 30 minutes, so a restart is the quick way.

## 10. Read-only parallel run

| Item | State during the run |
|---|---|
| MySQL | running; `super_read_only = ON`, persisted with `SET PERSIST`, so a restart (including one caused by an image update) keeps it read-only; lifted only by a rollback or a reverse move (section 9), or for the exception of section 6 |
| backend1 | running at its old URL; database read-only; no write access to the uploads volume; its sessions, cache, compiled views and logs on an `emptyDir` |
| backend2 and its Redis | running, unchanged, reading the frozen MySQL; they serve the frozen data to the website_frontend2 hub beta, to browsers still on the old Angular bundle and to the rollback path, until they retire with backend1 and MySQL at decommissioning ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)) |
| website_frontend2 hub beta | running, calling backend2; scaled down when backend2 retires (Q31) |
| Backups | the backup runbook covers PostgreSQL, the uploads volume and MySQL (ADR 0023) |
| backend3 | the only writable admin and the public API |

**What editors can do in the old admin:** log in without "remember me", browse and open every record, and compare it with the new admin. Saves and uploads fail.

**What never happens automatically:** no timer, CronJob, TTL, scheduled PR or agent scales down or deletes backend1, MySQL, backend2, its Redis, their PVCs or their Argo CD Applications. The committed guardrails deny `oc delete pvc`, `oc delete pv` and `oc delete application` ([ADR 0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md)). Agents do not propose decommissioning on their own initiative.

**When the maintainer decides to decommission.** backend1, MySQL, backend2 and backend2's Redis retire together, in one decommissioning ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)). This outline is for reference and is not part of the window. The private runbook has the steps.

1. Confirm that every PV involved has `reclaimPolicy: Retain`.
2. Take and verify a final MySQL dump and an uploads snapshot.
3. Move `backend-pv-claim` (used by backend3 and the media server, ADR 0015) and the ServiceAccount and RoleBinding that the `static` Deployment also uses out of the backend Application, without a cascading delete.
4. Scale the website_frontend2 hub beta Deployment to 0 by hand on the hub, because it calls backend2 (Q31). Argo CD does not manage it, and its CD workflow only restarts the Deployment, which keeps it at 0 replicas.
5. Remove each retiring Application's manifest through a `website_k8s` PR, one at a time, consumers first: backend2 and its Redis, then backend1, and MySQL last. backend2 serves until its own removal, and both backends read MySQL, so MySQL goes only after they are gone. The app-of-apps Application does not prune, so the maintainer then deletes the Application object by hand; agents are denied this (ADR 0024). The finalizer deletes the resources the Application still owns, PVCs included. With `Retain`, the PVs survive. Deleting a PV is a separate, explicit decision. The PR that removes backend2's and its Redis's manifests closes PLT-33 ([parity.md](parity.md)).
6. Remove the retired apps' ExternalSecret keys, Image Updater entries, PAC repositories, branch-protection entries and catalog entries.

## 11. Credential rotation

| Aspect | Design |
|---|---|
| Scope | The cut-over includes a full rotation of every credential the website's workloads use, which means the nine of the next row ([ADR 0134](adr/0134-the-cut-over-s-rotation-and-the-freeze-after-a-leak.md) §1): database account passwords, application keys, and backend3's production keys (JWT secret, TOTP encryption key, content MAC key, database password). The content MAC key is set before the import in phase 4, so the import tags every body with the production key ([ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) §6). backend3's production values are new and differ from every value used on staging or in rehearsals. |
| Inventory | Nine credentials, which the maintainer confirmed as the complete list on 2026-12-23: "Yes, these nine" (research: DECISIONS R87 (D378)). They are MySQL's root password and backend2's MySQL password; the old admin's application key; PostgreSQL's administrator password and backend3's PostgreSQL password; backend3's JWT secret, TOTP encryption key and content MAC key; and the hub's token for the edge's metrics ([ADR 0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §1). The full inventory and the steps with their commands are in the private rotation guide, `verseghy-microshift/rotation.md` in `Verseghy/runbooks`. The guide also lists the credentials that the window leaves alone, each with its reason. |
| Where the values live | 1Password, delivered by the shared `backend-secrets` ExternalSecret. backend3's keys go into the same ExternalSecret ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md)). |
| Who enters them | The maintainer, in the 1Password app: "You, in the 1Password app" (research: DECISIONS R87 (D379)). The new values are prepared there some days before the window and put in force in phase 1, and so is the connection string with which the import reads MySQL ([data-migration.md](data-migration.md) §3.3; research: DECISIONS R87 (D384 (a))). One value cannot be prepared: the edge makes the new token for its metrics itself in phase 1, and the maintainer then copies it into 1Password. No Claude session ever makes, sees or enters a value. |
| Who runs the rest | The steps after 1Password show no value: the refresh, the change in the databases, the restarts and the checks. In the window, a Claude session can run them, with the maintainer's approval of each command: "You will rotate them", the maintainer's answer of 2026-10-25 (research: DECISIONS R9 (D60)), means these steps since the answer in the row above ([ADR 0134](adr/0134-the-cut-over-s-rotation-and-the-freeze-after-a-leak.md) §2). |
| When | Phase 1 of the window, before the freeze. A failure there is cheap: nothing is frozen and the window can stop. Once set, the freeze is lifted only by a rollback or a reverse move (section 9), or for the exception of section 6. |
| How | new values in 1Password, then a forced ExternalSecret refresh (the regular refresh interval is 24 h), then the change on the database side, then a restart of each consumer but MySQL and a check of each one. The token for the edge's metrics goes the other way, from the edge into 1Password and from there to the hub, and needs no restart |
| MySQL is not restarted | MySQL takes its new passwords without a restart, so the public site does not pause. Its old root password then works only inside MySQL's own pod, until MySQL is switched off: "Yes, no restart" (research: DECISIONS R87 (D381)). |
| The edge's own 1Password token | The token with which the edge reads 1Password is not replaced in the window but "On a quiet day after the go-live" (research: DECISIONS R87 (D380)). The other new values reach the edge only through it, and on that day a mistake stops nothing, because the running site needs no new value then. |
| Rollback | a cut-over rollback does not undo the rotation |
| Rescheduled window | after a no-go, the rescheduled window does not rotate again the credentials that phase 1 already rotated |

## 12. Communication

| When | Audience | Message |
|---|---|---|
| T-7 days | editors | Date and time of the window. The new admin's address is `https://backend3.microshift.verseghy-gimnazium.net/admin`. Login e-mail and password stay the same. TOTP is available but optional. The old admin becomes read-only at the start of the window and stays readable as a reference. |
| Day of the window | editors | Reminder: no saves from the start time. |
| T0 | editors | The freeze has started. |
| Go | editors | The new admin is open. The old admin is a read-only reference. A password change or TOTP enrolment made before the first content change is lost if the window rolls back. |
| No-go | editors | The old admin accepts saves again. A new date follows. |
| Any time | public visitors | none needed; the site stays up |

Messages to editors are in Hungarian, like the admin UI ([ADR 0021](adr/0021-hungarian-only-admin-ui.md)). They go through the editors' usual channel.

## 13. Open items

| # | Item | How it will be settled |
|---|---|---|
| 1 | Whether two pods can mount the uploads volume at once. This decides the media variant, and whether backend1 keeps a read-only media mount or none. (research: SYNTHESIS §8 O15) | the co-mount test on a throwaway PVC from ADR 0015, never on the production claim |
| 2 | Spare capacity on the production node for the parallel run (research: SYNTHESIS §8 O13) | read the node's capacity before scheduling (P16) |
| 3 | How the Angular REST build reaches staging's API, since the API base URL is compiled into the bundle | settled in the website_frontend REST PR: a staging build configuration or a runtime setting. The production image is verified in production during the window (G8-G11) before the go decision. |
| 4 | Whether backend1 can run on staging, to rehearse the reference view and its read-only media mount | settled when staging is built; otherwise the backend1 manifest change is reviewed and verified in the window (phase 2 checks) |
| 5 | Browsers with the old Angular service worker keep the old bundle until they reload, and that bundle calls backend2 | backend2 keeps running until decommissioning ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)), so such a visitor sees the frozen data, not errors. Staging has no visitors, so the dress rehearsal cannot measure this. During the parallel run, backend2's `query_req_count` counter on its in-cluster `/metrics` ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §7) shows how long old bundles and the hub beta keep calling it, as an input to the maintainer's decision to decommission. |
| 6 | Settled: how the release-1 seed of ADR 0019 runs (P14; [data-migration.md](data-migration.md) §13 item 7). `import_mysql` does not write those tables. Entering the content in the new admin before promotion is not an option: it would cross the point of no return (section 8) and break the no-hand-edits rule. | The task `seed_release1` ([ADR 0142](adr/0142-the-release-1-seed-as-the-last-step-of-the-import.md)) writes it from the seed files of `data/seed/release1/`, which hold the public content that the current Angular build hard-codes. It runs right after the import in phase 4 and nightly with the rehearsal (section 5.2). An agent prepares the files from a pinned commit of website_frontend and the maintainer reviews them (research: DECISIONS R9 (D17)). |
| 7 | The proposed numbers: 7 passing nights (section 5.4) and the 30-minute error-free watch in phase 8 | the maintainer confirms or changes them |
| 8 | Whether `SET PERSIST super_read_only` survives a restart of the MySQL image in use, whether `--lock-all-tables` dumps run cleanly under it, and whether the unfreeze (`super_read_only` and `read_only` both OFF) persists across a restart | the dress rehearsal (section 5.3) |
| 9 | The rotation inventory | Settled: the maintainer confirmed its nine credentials on 2026-12-23 (section 11; research: DECISIONS R87 (D378)). |
| 10 | The date of the window and the on-call editor | the maintainer, after the exit criteria are met |

## 14. References

- [ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) as amended by [ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md) and by ADR 0112, and ADRs 0002, 0006, 0007, 0011, 0014, 0015, 0016, 0017, 0019, 0021, 0023, 0024, 0040; [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md) (the G9 playback check); [ADR 0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) (the monitoring of P18, G14 and the phase 1 check, which amends ADR 0003 §4 and §6); [ADR 0108](adr/0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md) (why every body verifies before the flip, G15); [ADR 0142](adr/0142-the-release-1-seed-as-the-last-step-of-the-import.md) (the release-1 seed, P14)
- [data-migration.md](data-migration.md) §3.3, §4.1, §6.11, §7.3, §11.3, §13; checks V3, V5, V6, V10 and V13; [editor.md](editor.md) §8.3, §9
- research: SYNTHESIS §1.1, §1.4, §1.5.1, §1.8.4, §1.8.5, §1.10, §1.11, §1.16.7
- research: SYNTHESIS §4.11.1, §4.11.3, §4.12.3, §4.12.7, §4.12.8
- research: SYNTHESIS §5.5.3, §5.13, §5.17.1, §5.17.3, §5.17.5; §8 (O13, O15, O16, O18, O25)
- research: gap-01 §3.2; gap-02 §1.3, §4.2, §4.5; gap-07 §4; frontend-contract §3, §7; side-projects-iam §1.6
- research: QUESTIONS Q2, Q17, Q25, Q29, Q31, Q32, Q33, Q41, Q42; decisions of 2026-10-24 (2, 17, 20, 25a, 31, 35, 37, 41, R2), of 2026-10-25 (R6, R7, R9 (D10, D17, D54, D60)), of 2026-11-01 (R28, item D137), of 2026-12-21 (R71 (D337), R74 (D346 to D350), R75 (D351)) and of 2026-12-23 (R84, R87 (D378 to D382, D384))
- website_frontend@f74c765:apps/frontend/src/environments/environment.prod.ts, apps/frontend/ngsw-config.json
- website_k8s@34b8b55:verseghy-website/frontend/kustomization.yaml, verseghy-website/backend/serviceaccount.yaml, verseghy-website/image-updater/imageupdater.yaml
- MySQL 8.4 Reference Manual: [`read_only`](https://dev.mysql.com/doc/refman/8.4/en/server-system-variables.html#sysvar_read_only), [`super_read_only`](https://dev.mysql.com/doc/refman/8.4/en/server-system-variables.html#sysvar_super_read_only), [persisted system variables](https://dev.mysql.com/doc/refman/8.4/en/persisted-system-variables.html), [mysqldump `--lock-all-tables`](https://dev.mysql.com/doc/refman/8.4/en/mysqldump.html#option_mysqldump_lock-all-tables)
- PostgreSQL 16 documentation: [`default_transaction_read_only`](https://www.postgresql.org/docs/16/runtime-config-client.html#GUC-DEFAULT-TRANSACTION-READ-ONLY), [`ALTER DATABASE ... SET`](https://www.postgresql.org/docs/16/sql-alterdatabase.html)
