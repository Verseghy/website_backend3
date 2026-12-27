---
name: backend3
description: Use when adding a feature to website_backend3 — a vertical slice, a new admin-editable entity (soft delete, revisions, activity log), a public /api/v1 endpoint with its test fixtures, a step of the legacy MySQL importer, a Rust dependency, a Loco task, code that needs the current time, an activity-log entry, a queue worker, an admin API route with its requirement, an admin list endpoint and its list screen (paging, sorting, filtering, searching), an admin create or update (the write contract: request DTOs, field errors, conflicts), an entity's trash (delete, restore and permanent delete, the purge), or an entity's history (the revisions and activity routes, the „Előzmények” panel). Gives backend3's own recipes on top of the vendored Loco skill, with the ADRs and file paths each step follows.
---

# backend3 recipes

These recipes are backend3's way of doing its fourteen repeated tasks. They sit on
top of the vendored Loco skill (`.claude/skills/loco/`, which says how Loco
works) and under the project rules in `CLAUDE.md` (which win where the two
disagree). The ADRs in `docs/design/adr/` are the source of truth: each step
names the ADR that decides it, and when a step and its ADR disagree, the ADR
wins and this file is fixed in the same PR.

Before any recipe:

- Find the parity IDs the work finishes in `docs/design/parity.md` and their
  issue numbers on the "website_backend3 parity" board (ADR 0019 section 1).
- Read the ADRs the work touches. The overview `docs/design/README.md` maps
  features to ADRs.
- Start the local database: `podman-compose up -d postgres`, which creates
  backend3_test, backend3_development and backend3_e2e, then run
  `cargo loco db migrate` (never `db create`: loco-rs 1.4.0 connects to the
  configured database before it runs any subcommand, so it fails on a missing
  database).

---

## 1. Add a vertical slice

A slice carries one feature end to end in one PR (ADR 0012 section 1). ADR 0025
adds six classes of slices that carry part of a feature (library and shared
infrastructure, server-first pairs, public endpoints, importer steps, editor and
paste libraries, test-only); the slice plan names each slice's class and the
slice it feeds. A slice that needs a new crate adds it with recipe 5.

1. **Branch** from `master` (a PR may build on at most one other open PR) and
   open the PR as a **draft** right away.
2. **Schema**: a migration in `migration/src/` (`cargo loco generate migration`
   or `generate model`), following ADR 0009 (naming, `bigint` identity ids,
   `timestamptz`, `CHECK`s, an index on every foreign key) and ADR 0010 for
   instants. `db migrate` runs it in a transaction of its own and gives each
   of its lock requests at most `settings.migrations.lock_timeout_ms`, then
   rolls it back (ADR 0079), so do not turn that transaction off with
   `use_transaction` until a decision on online schema changes allows it
   (ADR 0079 §5; `tests/workers/migration_locks.rs` is the test to change
   then). SQL that takes a date, hour, month or year from a
   `timestamptz`, in a migration or a model, names the school's zone (ADR
   0010 points 4 and 10): `(date AT TIME ZONE 'Europe/Budapest')::date`, or
   `date_trunc('month', starts_at, 'Europe/Budapest')`, or a zone bound as a
   parameter from `budapest::ZONE_NAME`. The SQL date lint,
   `tests/architecture/sql_dates.rs`, fails on a cast to `date` (`::date`,
   `CAST(... AS date)`, `date(x)`), a `date_trunc(` or a `current_date` that
   names no zone or another zone, such as `'UTC'`, in a string literal or
   `.sql` file under `src/` or `migration/`. Its module documentation lists
   what it cannot see and what stays a review rule (the hour, `extract`,
   `to_char`). If the entity is admin-editable, it joins the
   safety net in this PR: recipe 2. Every other new table, with audit columns
   or without, gets its line in `OTHER_TABLES` (recipe 2 step 10). The slice adds only its own tables to
   `App::truncate` in `src/app.rs`, never `users`, `activity_log` or
   `revisions` (the `AGENTS.md` commands say why and how to start a
   development database over). Every migration updates the schema snapshot
   in the same PR (ADR 0009): `tests/schema/snapshot.rs` reads the migrated
   schema from `pg_catalog` and fails until
   `tests/schema/snapshots/schema.snap` matches. Read the `.snap.new` it
   writes (each object is one line that starts with
   its kind and name), accept it with `cargo insta review`, and commit it.
   The snapshot shows only what the module doc of `tests/schema/catalog.rs`
   lists. Before it compares, the test runs the guard of
   `tests/schema/guard.rs`, which fails on anything else in the schema (a
   view, a sequence, a grant, a policy, a view's storage parameter, a comment
   on an index, a disabled foreign-key trigger, ...; a table's storage
   parameters are on its table line), within the limits that its
   module documentation lists, and names each object and the rule that found
   it. A migration
   that needs such an object, in the same PR: extends that reader to show it,
   narrows the guard rule so it no longer reports it, changes the guard case
   in `tests/schema/guard_cases.rs` that expected it, and updates the
   snapshot. A new extension goes into the guard's `EXTENSIONS` with every
   object it owns. Every new table also goes on exactly one list of what
   the legacy import does with it, or
   `tests/tasks/import_mysql_target.rs` fails: a table that the import
   writes is already on `IMPORT_TARGET_TABLES`
   (`src/domain/import_mysql/target.rs`) under its name in the insert order
   of `data-migration.md` section 4.3, so the migration uses exactly that
   name; any other table (a release-1 table of ADR 0019 §5, for example)
   joins `NEVER_WRITTEN` in that test with the reason. The empty-target
   guard of the import skips a listed table that the schema lacks, so a
   table created under another name would otherwise escape it.
3. **Entities**: `cargo loco db migrate`, then `cargo loco db entities`. Never
   edit `src/models/_entities/`; `src/models/mod.rs` allows `missing_docs` for
   it, so the generated code needs no doc comments. The entities derive no
   serde (`[package.metadata.db.entity]` in `Cargo.toml`): responses and
   request bodies are DTOs (ADR 0005), and fixtures and seeds are built
   through the models, because Loco's YAML `db::seed` needs serde on the
   entity. Both `db entities` and `generate model` shell out to
   `sea-orm-cli`, which is not part of the build: install the version that
   matches the locked `sea-orm` once, with
   `cargo install sea-orm-cli@2.0.4 --locked` (the `AGENTS.md` commands). The
   first run for a table also writes `src/models/<name>.rs`, whose generated
   `before_save` reads the system time: change it as recipe 7 step 5 says.
   The `users` model's `before_save` only gives a new account its `pid` and
   never stamps `updated_at`, because account events leave it alone (ADR 0011
   §4). An event that ends the account's sessions (ADR 0006 §2: logout,
   password change and reset, deactivation and soft delete, two-factor
   changes) moves `token_version` only through
   `users::ActiveModel::revoke_sessions`: one `UPDATE` that increments it in
   PostgreSQL and writes the event's other changed (set) columns with it.
   Never set `token_version` yourself; a read-then-write loses a concurrent
   increment and can leave a revoked session valid.
4. **Pure logic** (validation rules, orderings, conversions) goes in
   `src/domain/<name>.rs` with unit tests and at least one proptest property
   per function with a non-trivial input space (ADR 0008 rule 1).
   `tests/architecture.rs` fails on I/O, `async fn` or crate imports there.
5. **Model**: finders on `impl Model`, transitions on `impl ActiveModel`,
   `Validatable` and `before_save` in `src/models/<name>.rs`. Write methods
   take the connection or transaction and the actor explicitly (ADR 0008 rules
   2-4, ADR 0011 section 2).
6. **DTOs**: request, response and error types in `src/dtos/admin/` with
   `serde` and `ts_rs::TS` exported to `admin/src/bindings/`, and in
   `src/dtos/v1/` with `utoipa` for public types (ADR 0005 sections 1-3; every
   `i64` field carries `#[ts(type = "number")]`). serde's derived
   `Deserialize` also reads a struct from a JSON array of its field values in
   order. A request DTO that must be a JSON object implements `Deserialize`
   with a visitor that has only `visit_map` and hands the map to the derived
   fields (`deny_unknown_fields`) through
   `serde::de::value::MapAccessDeserializer`, as
   `dtos::admin::auth::LoginRequest` does; a new request DTO calls
   `dtos::admin::write::deserialize_object`, which is that visitor for any
   derived field struct (recipe 12). Never read a `serde_json::Map` or
   `Value` first: that builds the whole body in memory before any member is
   checked, and keeps the last of two members with the same name. A calendar
   day (`posts.date`, a canteen day) is a `dtos::shared::CalendarDate` and an
   event's start or end an `EventWallTime`, in both APIs (ADR 0005 §3): build
   one from the stored instant with `CalendarDate::from_midnight` or
   `EventWallTime::from_instant`, whose error is a defect in the stored data
   (a server error). Turn a received wall time into an instant with
   `to_instant`, whose error (a spring-gap time, `NonexistentWallTime`) is a
   validation error on the field (ADR 0010 point 6). An admin write of a day
   passes `CalendarDate::date` to `domain::input::stored_day` (recipe 12
   step 1), which refuses a day without a midnight and every day after
   `budapest::CHRONO_TZ_LAST_CHANGE_YEAR` on the field: backend3 stores none
   of them (chrono-tz's table ends there, ADR 0041 §2). The public month
   and grid bounds, which are never stored, use `budapest::date_to_midnight`,
   which converts every year.
   Never format or parse these forms in a handler. `src/domain/date_text.rs`
   holds the strict text forms, which other pure code may reuse, as the day of
   the public keyset cursor does (`src/domain/cursor.rs`, public-api.md
   §5.2).
7. **Admin API**: thin handlers in `src/controllers/admin/<name>.rs`, each
   mounted by one entry of the admin route table with its requirement
   (deny by default, ADR 0007 sections 4-5): recipe 10; a list and its
   record follow the shared list contract: recipe 11, and a create or an
   update the shared write contract: recipe 12. Errors use the
   envelope and `ErrorCode` of ADR 0021 section 4
   (`controllers::admin::error_response`).
   Every handler, admin and public, returns
   `controllers::error::HandlerResult` (an answer, or `HandlerError`),
   never Loco's `Result<Response>`, `Result<Json<T>>` or another `Result`
   with Loco's error. `tests/architecture/handler_results.rs` refuses, in
   `src/controllers/`, a `Result` of an answer with Loco's error and a
   `#[debug_handler]` function that returns another `Result`; mark every
   handler that is not generic with `#[debug_handler]`, so that the scan
   sees it.
   `?` turns every error into it, and its answer is Loco's own, but a
   database failure is logged by its kind, its SQLSTATE and the names of
   its constraint, table and column, never with the driver's report,
   which can quote the refused row (ADR 0023 §9, "Logs"; `AGENTS.md`,
   "Errors in the log"). Code that turns a `loco_rs::Error` into an answer
   outside a handler, such as the route table's guard, calls
   `controllers::error::loco_error_response`, never `.into_response()`.
   A handler that reads a JSON body takes `Result<Json<T>, JsonRejection>`
   and answers a refused body with `controllers::admin::json_rejection_response`:
   `422 invalid_body`, or `413 body_too_large` above the request body limit
   (research: DECISIONS R15 (D74)). The route table puts every route that is
   not an upload route under `DefaultBodyLimit::max(JSON_BODY_LIMIT)`, so
   its body may be at most 4 MiB (ADR 0023 §5).
   An upload handler (the media library's, or an entity image field's) is
   marked `.upload()` in the table, so it keeps the 128 MiB of
   `server.middlewares.limit_payload` (ADR 0015 §6). It takes
   `Result<Multipart, MultipartRejection>` last. An entity's image upload
   (`controllers::admin::authors::upload_image` is the first; recipe 12
   step 9 has the rest of the field) reads and stores the one `file` part
   with `controllers::admin::media::store_image_part` (the folder and
   `media_uploads(&ctx)?`), and counts and answers what goes wrong with
   `ImageFailure`. Its `upload_error_response` maps each refusal to its
   Hungarian `ErrorCode` and its status (ADR 0021 §4): an upload that would
   leave less than `media.min_free_bytes` free is `507 insufficient_storage`
   (research: DECISIONS R24 (D121)). It counts each request in the upload
   metrics: `media_uploads(&ctx)?.metrics.start()` first (a create that brings
   its image: recipe 12 step 9), then `stored` or `end` on that record
   (`AGENTS.md`, "Metrics"). `store_image_part` writes no row and no activity
   entry: the handler stores `stored.stored_value` on its entity in its own
   transaction, begun only after the file is stored, so a slow upload holds no
   connection. That is the legacy rows' shape, the bare `<32 hex>.<ext>`
   or `index/<32 hex>.<ext>` for a post's index image
   (`media_rules::stored_value`, data-migration.md §6), never `stored.path`,
   the path below the root: the public URL is
   `{public_base_url}/{disk}/{stored value}` (public-api.md §2.3), and the
   admin's is `/storage/` followed by `stored.path` (ADR 0015 §3), which
   `storage_rules::entity_image_url` builds from the column's value. A
   stored value that it refuses goes out as no image, with a warning that
   `controllers::row_warnings::row_warnings(&ctx)` lets through once per
   row and process under the kind `ADMIN_IMAGE`, as the posts', the
   authors' and the colleagues' answers do (research: DECISIONS R77 (D358)):
   a row with several images asks for its one key at the first bad one and
   then logs a line for each (`admin::posts`). The
   slice that adds the column joins the file-owner registry with one line,
   `FileOwner { entity: "<table>", column: "<column>", folder: <the
   EntityImageFolder> }` in `FILE_OWNERS` (`src/domain/owned_files.rs`):
   the `DeleteOwnedFiles` worker checks a file only against the registered
   columns of its folder and refuses a folder that has none (recipe 9).
   The entity's revision snapshot type lists the column in `FIELDS` under
   the same name (recipe 2 step 6): a purge reads the column's files from
   every revision by that name, and `files_of_record` refuses a snapshot
   type that lacks it.
   `tests/models/owned_files.rs` runs the reference query of every
   registered column against the migrated schema. A replace or a clear
   removes no file: the old file stays while a revision shows it, and goes
   with the record's purge (step 7 of recipe 2).
   Request tests of an entity's image follow
   `tests/requests/admin_authors_image.rs` and give each test its own media
   volume (`tests/support::TempMedia`); what every upload shares is tested in
   `tests/requests/media_upload.rs`. Add the routes that send the image to
   `tests/requests/admin_media_urls.rs`, which holds every media address of
   the admin API to `/storage/...` (ADR 0015 §3).
   A handler for a signed-in account takes
   `controllers::admin::session::AdminSession`, which hands it the session
   that the route table's guard opened for the request: the account, loaded
   on every request, and `401 unauthorized` already answered when it is
   trashed, anonymised or inactive, when the token's `tv` is stale, or when
   the scope is not the route's (ADR 0006 §1). The guard also read the roles
   and extra grants the account holds into `session.grants`
   (`domain::authz::AccountGrants`: `effective()` and `is_admin()`), so a
   role change applies on the next request (ADR 0007 §5); never query
   `user_roles` or `user_permissions` in a handler. The default accepts only a full
   `admin` session; `AdminSession<AdminOrPasswordChange>` is for the three
   routes ADR 0006 §4 opens to a `password_change` session, which the table
   also marks `.accepting::<AdminOrPasswordChange>()`. The extractor never
   opens a session itself: on a route outside the table, or a `Public` one,
   it answers `500`. Never take Loco's `JWT` or `JWTWithUser` in an admin
   handler: they skip these checks. A request test covers the route's `401`
   without a session and its `403` (recipe 10); a write it sends with the
   session cookie carries `Origin: ADMIN_ORIGIN` (`tests/support`), or the
   guard refuses it first with `403 origin_mismatch` (ADR 0044). The guard
   also renews a full session in the session cookie that has less than an
   hour left (the passive sliding refresh, ADR 0006 §1), on the handler's
   answer: a handler that ends or replaces the session (logout, a password
   or two-factor change) sets the `__Host-admin_session` cookie itself,
   with `domain::session_cookie`, and the guard then adds none beside it,
   so the handler's cookie is the answer's only one. `session.carrier` says
   whether the token came in the cookie or as a Bearer token, which is
   never refreshed (ADR 0006 §3).
8. **Public endpoint**, if the feature has one: recipe 3.
9. **Admin screen** under `admin/src/`: resources through backend3's own data
   provider in `admin/src/data-provider/` (never `ra-data-json-server` or
   `ra-data-simple-rest`), every string from `admin/src/i18n/hu.ts` with the
   ADR 0021 section 6 terms, and the trash and history patterns of ADR 0011
   section 8, built clean-room: never an `@react-admin/` package
   (`npm run clean-room` fails on one). A resource's screens live in
   `admin/src/resources/<resource>/`, its reads are the generic list
   handlers and its list a `ResourceList` (recipe 11 step 7). Every
   screen sits behind the sign-in
   (`requireAuth`, ADR 0006); a refused request shows its envelope's message
   through `envelopeMessage` of `admin/src/api/error-envelope.ts` (ADR 0021
   section 4), and the auth provider signs out on `401` only. Each handler
   sends its requests with its context's `request(path, init)`, never with
   `fetch`, so a `401 unauthorized` waits for the in-place sign-in dialog
   and the open form keeps what the user typed (ADR 0006, "Follow-up work";
   `admin/CLAUDE.md`, Authentication): a body that can be sent twice (a
   string, `Blob` or `FormData`), a query's `params.signal` passed on (the
   provider declares `supportAbortSignal`), and a refused answer rejected
   with `refusalError`. Only a `401 unauthorized` (no valid session, ADR
   0021 section 4) waits for the dialog; any other answer, a `401
   invalid_credentials` for a wrong current password included, comes back
   to the handler at once. The dialog signs in only the account whose
   session ended and ends any other session with the confirmed sign-out:
   the maintainer's answer of 2026-11-15 (research: DECISIONS R37 (D158)).
   Whether the sidebar lists the resource and its pages open comes from the
   access map of `/auth/me`, through `authProvider.canAccess`: the slice
   adds its row to the access table (recipe 10 step 6), never a check of its
   own in the admin. So do its buttons: the access wrappers of
   `admin/src/auth/access-buttons.tsx` (recipe 10 step 5), which pass the
   record so its record-level rule decides.
10. **Importer step** for the feature's legacy tables: recipe 4.
11. **Tests at every layer**: domain unit tests and proptests, in-module;
    domain tests that need fixture files (such as the image corpus in
    `tests/fixtures/images/`) in `tests/domain/`, because `src/domain/` may
    not read files; model tests in `tests/models/`; request tests in
    `tests/requests/`; admin unit tests next to the components (`npm test`),
    and for paste code, the body editor's look, the tree's drag and drop and
    the round trip of the import's outputs also in Chromium, Firefox and
    WebKit (`npm run test:browser`, `admin/vitest.browser.config.ts`,
    editor.md §13.4, §13.5);
    one Playwright test of the main flow
    (`npm run e2e`), which signs the seed account in first with `signIn(page)`
    of `admin/e2e/fixtures.ts` and lists any HTTP error answer it expects in
    `expectedHttpErrors` (`admin/CLAUDE.md`, "The admin gate"). A fixture the
    E2E flow needs in the database is created by `Hooks::seed` through the
    models (`AGENTS.md`, "The seed account"), which refuses every environment
    but development, test and e2e; the values the E2E suite expects are
    mirrored in a file of `admin/e2e/` that `tests/seed/mod.rs` holds to the
    seed's constants (one `seed-<resource>.ts` per seeded resource, such as
    `seed-account.ts`, `seed-labels.ts` and `seed-events.ts`; the `e2e/` row
    of `admin/README.md` lists them all), and a
    test that writes such rows must leave the seeded ones as the other
    tests, which run in parallel, expect them. Tests that a generator writes use
    `boot_test` and `serial_test`, which backend3 does not depend on: rewrite
    them to `tests/support::with_app` or `with_server`, which give each test
    its own database and always drop it. A test of a time-dependent rule
    starts at a chosen instant with `with_app_at` or `with_server_at`
    (recipe 7).
12. **Regenerate the contract**: run the test suite so ts-rs rewrites
    `admin/src/bindings/` and the OpenAPI snapshot updates, review both, and
    commit them (the `Contract` job fails on drift, ADR 0005 section 4). A
    slice that changes the rich-text policy also runs
    `cargo loco task rich_text_manifest` and commits
    `admin/src/rich-text/policy.json` and `css-vectors.jsonl`, which the same
    job checks (editor.md §3.9). A slice that changes the editor
    (`admin/src/rich-text/`) or a sanitiser regression fixture
    (`tests/fixtures/regressions/`, which the editor loads too) runs
    `npm test` or `npm run test:e1` in `admin/`, which rewrites the editor's
    golden files in `tests/fixtures/e1/`, and commits them: the same
    job checks them, and `tests/rich_text/golden.rs` checks that the server
    stores each one unchanged (editor.md §13.6, P2 and P3). Both kinds of
    files, and generated bodies, then go through the public site's own code
    in three browsers (`admin/e2e/sink-chain.spec.ts`, editor.md §13.6, P6;
    `AGENTS.md`, "Before you call it done", has the commands). A new editor
    feature joins `admin/src/test/editor-fixtures.ts`, and a paste fixture
    joins `admin/test/fixtures/paste/` (the `paste-` golden group of
    `admin/src/test/golden-e1.ts`), so
    the server checks what it writes.
13. **Docs**: update the ADR or spec the slice changes, and `AGENTS.md`,
    `CLAUDE.md` or this skill if a rule, command or path changed.
14. **Gate**: the "Before you call it done" block of `AGENTS.md`.
15. **PR**: a title such as `feat(db,api,admin): add labels with trash and history`
    (ADR 0012 section 3), a body that names the parity IDs and ADRs and has one
    `Closes #N` line per finished parity issue. The slice goes in as one PR as
    built: about 500 hand-written lines is guidance, not a limit, and neither
    is the plan's estimate (ADR 0031). Split it for size only when the
    maintainer or another human reviewer asks, and then by feature, never by
    layer; a size remark from an automated review agent is not a reason to
    split, hold or re-plan it. Never drop tests or docs to make it smaller.
    Mark it ready only when every check is green; Tide then merges it.

---

## 2. Add an entity under the safety net

Every admin-editable entity gets audit columns, soft delete with a trash,
revisions and activity-log entries in the PR that adds it (ADR 0011 section 1).

1. **Columns** (ADR 0011 section 2) in the entity's migration:
   `created_at`, `updated_at` as `timestamptz NOT NULL`; `created_by`,
   `updated_by` as nullable `bigint` foreign keys to `users(id)`; plus
   `deleted_at timestamptz NULL` and `deleted_by` unless the entity cannot be
   deleted (like site settings). Index the foreign keys. Declare them
   `ON DELETE RESTRICT`, as `users`' own are, not Loco's default `SET NULL`
   for a nullable reference: accounts are anonymised, never deleted, and
   keep every reference (ADR 0011 §6, ADR 0006 §7). The instants come from
   PostgreSQL's clock (recipe 7 step 6): `created_at` and `updated_at` keep
   their `CURRENT_TIMESTAMP` defaults.
2. **Uniqueness over live rows** uses partial unique indexes
   `... WHERE deleted_at IS NULL` (ADR 0011 section 3, ADR 0009 constraints).
   Decide for each rule whether trashed rows count, as the ADRs say.
3. **Model methods** in `src/models/<name>.rs` (ADR 0011 section 7): create,
   update, delete, restore and purge take the transaction and the actor (a
   user id or `System`) as arguments. Create and update write the row first
   and then call `models::revisions::record_save(&txn, actor, Save { .. })`
   in the same transaction: it locks the record's row, writes the next
   revision and the `create`, `update` or `revert` entry (recipe 8) that
   names it, with the changed field names of an update computed against the
   latest revision; set the entry's `label` for a content record only. An
   update takes `revert_of: Option<i32>` (recipe 12 step 3), and
   `Reason::of_edit(revert_of)` is its reason. A single record that cannot
   be deleted (the site settings, `models::site_settings`) has one save
   instead: the migration writes no row, the first save inserts it with the
   `create` revision, a save that another first save beat is refused as
   stale, and every later save is an update; its transaction begins under
   `READ COMMITTED` (`begin_save`, as `pages::begin_new_page` does), so that
   the save that was beaten reads the other one's row whatever the
   database's default level; it has no delete, restore or purge, and its
   history routes follow recipe 14 step 1.
   Delete, restore and purge are the shared ones of `models::trash` (recipe
   13); delete and restore write only the activity entry. An update or restore
   sets `updated_at` (and delete `deleted_at`) to
   `Expr::current_timestamp()`, never to an app-clock instant (recipe 7
   step 6). A relation change (labels on a post)
   updates the parent's audit columns and writes a parent revision.
   `record_save`, `revisions::append` and its bulk form `append_imported`
   take a transaction, never the pool: the row lock that numbers concurrent
   saves lasts until the save ends (`src/models/revisions.rs`). The importer
   writes its `import` revisions with `append_imported` (`Actor::Import`)
   and one entry per table (recipe 4), and so does the release-1 seed, whose
   three tables' models therefore call `revisions::record_save_or_seed`
   instead of `record_save` (ADR 0142). `append` writes a bare revision with
   no entry: nothing in `src/` calls it, only the tests, to set up such a
   revision.
4. **The live-row helper**: one finder that adds `deleted_at IS NULL`, used by
   every public query on every table it touches (ADR 0011 section 3). Every
   model function that the public API calls and that takes a database
   connection is a live-row finder, and its name has the word `live`
   (`find_live_by_email`, `list_live_page`). A model function that takes no
   connection reads no rows (ADR 0008 rules 2 and 4), so the public API may
   call it under any name: `serve_content` (ADR 0013), which takes the cache
   and the metrics family, and `ReadCounts::count_read` (public-api.md section
   15), which adds to counts in memory. The architecture test
   (`tests/architecture.rs`) fails when a module under `src/controllers/v1/`
   or `src/dtos/v1/` names an entity, a column, a query trait, an entity
   finder or raw SQL; calls through `crate::models` a function without that
   word that takes a connection or that `src/models/` does not define; or
   calls a method (`post.labels(db)`) with the name of such a model
   function. It also fails when a function with that word in `src/models/`
   has no `DeletedAt.is_null()`, no `deleted_at IS NULL` in its SQL and no
   call of another live-row finder. A table without a trash (a record that
   cannot be deleted, so far only the site settings) has only live rows:
   its public read still goes through a finder with the word `live`
   (`site_settings::Model::find_live_record`), and the table is listed in
   `TABLES_WITHOUT_TRASH` of `tests/architecture.rs`. A live-row finder in
   such a model file needs no trash filter only while its own body reads
   that table alone: its own `Entity` and `Column`, with no other path
   (`Self::` included), SQL text, join, relation, loader or other model
   function that takes a connection. One that reads another table, such as
   `users` for an editor's name, filters the trash as any other finder. A
   test there fails once such a table gets a `deleted_at`.
5. **Dependencies**: refuse a delete while live rows depend on the target, and
   a restore while a row it depends on is trashed or a live row holds its
   unique value (409). The refusal names the blocking rows in a Hungarian
   message through an `ErrorCode` (ADR 0011 section 3, ADR 0021 section 4);
   recipe 13 steps 2 and 3 show both.
6. **Revision snapshot**: a plain struct in the entity's domain module that
   implements `domain::revision::RevisionSnapshot`: `ENTITY_TYPE` is the
   table name, `FIELDS` the explicit allow-list of the editable fields plus
   relation id lists (every one serialised, `null` for no value, never a
   `skip_serializing_if`), `SCHEMA_VERSION` from 1; never secrets
   (`SECRET_FIELDS`), never the entity model (ADR 0011 section 4). A field
   that holds rich text is also named in `RICH_TEXT_FIELDS`, so that the
   history never sends it as stored (recipe 14 step 2). An instant that
   the API sends as a Budapest wall time is also named in
   `WALL_TIME_FIELDS` (recipe 14 step 4). A field that holds
   ids of other rows, one or a list, is also named in `REFERENCES` with their
   table, so that a revert drops the ids of purged rows;
   `check_snapshot_type` refuses an `..._id` or `..._ids` field that is not.
   The type derives serde only, no ts-rs or utoipa (ADR 0008 rule 6). A shape
   change bumps `SCHEMA_VERSION` and appends one `UpcastStep` from the old
   version to `UPCASTS`, a pure function over the JSON members with a unit
   test of its own; `check_snapshot_type::<T>()` in the type's unit tests
   fails on a gap in the registry. The importer's `import` revisions use the
   same type, so it exists before the entity's importer step.
7. **Permanent delete** (`admin` role only) follows the entity's row of the
   ADR 0011 section 6 table. `models::trash::purge` (recipe 13) does it in
   this order for an entity that is purged; an anonymisation writes its own.
   It runs in a transaction that called
   `activity_log::with_permanent_delete_flag` first: the `revisions`
   trigger lets a `DELETE` of the record's revisions through only then.
   Write the record first (the purge deletes the row on the condition that
   it is still in the trash; the anonymisation updates the account), then
   remove the revisions with
   `models::revisions::delete_for_record::<T>(&txn, id)`, never with a
   `DELETE` of your own. It locks the record's row before it deletes, so a
   save that is still running ends first and its revision is deleted too;
   a plain `DELETE` would miss that revision, which would then outlive the
   purge or keep the personal data that the anonymisation removes.
   Owned files are removed by the `DeleteOwnedFiles` job after the commit
   (ADR 0011 §6, ADR 0016; recipe 9). Before the row and its revisions
   go, collect the files they name with
   `models::owned_files::files_of_record::<S>(&txn, owners, id)`, where `S`
   is the entity's revision snapshot type, with the registry of
   `workers::delete_owned_files::owned_files(&ctx)?`: it reads the
   registered columns of the row and the members of the same name in every
   one of its revisions, an older snapshot upcast first, because an image
   replaced long ago is shown only by an old revision and nothing would
   name it after the purge. It refuses an `S` whose `FIELDS` lack a
   registered column, and skips with a warning what names no file. End
   the transaction with
   `workers::delete_owned_files::commit_then_enqueue(&ctx, txn, &paths)`
   instead of `txn.commit()`: it commits, then enqueues the jobs, so no
   job runs while the purge may still roll back. After the commit it
   never fails; `AfterCommit::NotEnqueued` means the files stay as harmless
   orphans, which the log names, until an operator's `orphan_sweep` run
   queues them again (`AGENTS.md`, "Queue workers"; research: DECISIONS
   R31 (D141)). That task lists the registered folders of `FILE_OWNERS`,
   so a new entity image column that joins the registry is swept with no
   change to it, and a folder of its own appears in its output. Its table
   joins the task's import guard with the same line: the task lists a
   folder only once the activity log holds the `import` entry of each of
   its owner tables (research: DECISIONS R65 (D298)), so a column of a
   table whose `import` entry no import writes would keep its folder from
   ever being swept. Two tests fail on such a column:
   `domain::orphan_sweep`'s
   `every_owner_table_is_a_table_that_the_import_may_write`, for a table
   that is not on `IMPORT_TARGET_TABLES`, and `tests/tasks/import_mysql.rs`'s
   `a_dry_run_leaves_the_target_empty_and_apply_its_activity_entries`, for
   one whose import step does not exist yet (an `apply` must commit the
   entry of every owner table). Register the column with or after the
   table's import step, or decide first how that folder is swept.
8. **Admin API and UI**: the restore, purge and history routes of ADR 0011
   section 8 (recipe 13 for the first two, with the delete, and recipe 14
   for the history) behind the resource's permission (ADR 0007 section 4),
   and the trash filter on the list (recipe 13 steps 6 and 7). The
   „Előzmények” panel is already on every edit page (recipe 14).
9. **Tests**: in the entity's model tests, implement
   `tests/support::safety_net::SafetyNetEntity` for the entity's own create
   and update methods and call `assert_safety_net`: it checks revision 1
   and the `create` entry, the next revision and the `update` entry with
   exactly the changed fields, the audit columns and the one instant of
   both, and that a refused activity entry rolls the save back
   (`tests/models/safety_net.rs` proves it on the test-only `probe_notes`
   entity of `tests/support/probe_notes.rs`, which is also a complete
   example). For delete, restore and purge, run the trash helper and test
   each refusal (recipe 13 step 5). Add a request test that every public read path
   ignores trashed rows, through the soft-deleted twins of the public
   fixtures (recipe 3 step 6).
10. **The registry of the record types** (parity NEW-05, NEW-06, NEW-08). Add
   the entity's line to `RECORD_TYPES` in `tests/support/record_types.rs`:
   its table, its path in the admin API, how a record is made and changed,
   every column that names owned files (`file`, and `other_files` for the ones
   that the run leaves empty), which types need it, the texts that only its
   record has (`marks`), and every public route that shows it (`shown_by`, or
   `inside` another record; `not_shown` with the reason when none does) or
   names it in its path (`addressed_by`). Then add its test to the list in
   `tests/requests/safety_net.rs`, in the same order.
   `every_type_table_and_public_endpoint_has_its_line` fails until the line
   exists, and names what is missing. A type that differs from the rule says
   so in its line, with the reason; the run (`tests/support/safety_net_run.rs`)
   gets no exception. What is no record type has its own lists in the same
   file, each entry with its reason:
   - `OTHER_TABLES`: every other table of the schema, such as a join table or
     a table of counters. The entry names the audit columns that the table
     has all the same;
   - `OTHER_RESOURCES`: a row of the access table that offers a write
     (create, edit, publish, delete, restore or purge);
   - `OTHER_WRITES`: an admin route that writes and serves no resource of the
     access table, by the start of its path.

   In the admin, `src/resources/safety-net.test.tsx` takes the types from the
   access cases (`tests/fixtures/authz_cases.json`) and needs only the sample
   record that every resource has (`admin/src/test/sample-records.ts`).

---

## 3. Add a public endpoint with its fixtures

The public API at `/api/v1` replaces backend2's GraphQL API. Its contract is
`docs/design/public-api.md`. The one-day utoipa spike (ADR 0005 section 5)
has passed; `docs/design/openapi-spike.md` records it and the rules for
public DTOs and operations that steps 2 and 5 follow.

1. **Find the endpoint** in `public-api.md` section 7: path, parameters,
   schema (section 6), visibility rules (section 3), paging (section 5),
   errors (section 8), caching (section 9), size limits (section 10) and its
   "Tests" paragraph.
2. **DTOs** in `src/dtos/v1/`: responses with `utoipa::ToSchema`, query and
   path parameters with `utoipa::IntoParams`, camelCase through serde (ADR
   0005 sections 2-3). Instants, dates and event wall times use the forms of
   ADR 0010 and the shared newtypes of `src/dtos/shared.rs` (recipe 1 step
   6). `CalendarDate` and `EventWallTime` have their `ToSchema` derive, with
   the pattern of their form and a description of their own for API users
   (`CALENDAR_DATE_DESCRIPTION`, `EVENT_WALL_TIME_DESCRIPTION`): the derive
   would publish the type's doc comment as the schema's `description` (rule
   3), which is written for API users (rule 5), while the comment of a shared
   type is written for the admin, whose TypeScript binding carries it. A new
   shared type gives its schema a text the same way, with
   `#[schema(description = ...)]`. Every `Option` field carries
   `#[schema(required = true)]`, documented ranges are stated with
   `minimum` and `maximum`, and a newtype states its pattern on the derive
   with `#[schema(value_type = String, pattern = ...)]` (openapi-spike.md
   section 3, rules 1, 3 and 4).
3. **Pure parts first** in `src/domain/` (parameter parsing per section 2.5,
   the keyset cursor `src/domain/cursor.rs`, date ranges), with unit tests for
   every documented row and the proptest properties of `public-api.md`
   section 16.1. The parameters of section 2.5 live in
   `src/domain/v1_params.rs`: the handler takes the raw query (axum's
   `RawQuery`) and the path values as strings, decodes the query with
   `v1_params::Query::parse` and reads each parameter with `Query::first`
   (the first value wins), then checks them in the order of section 8, path
   parameters first, returning the first `Rejection`. A new parameter adds
   its check there and its `Rejection` variant at its place in that order.
4. **Query on the model** using the live-row helper of recipe 2; every
   public read of posts starts from `posts::Model::find_live_visible`, which
   adds the one rule of a visible post (`domain::public_posts::VISIBLE`,
   section 3), but for a draft's preview, which reads through
   `posts::Model::find_live_preview_by_id` alone, by the id and the token
   together. Pages have the same pair, `pages::Model::find_live_visible`
   over `domain::public_pages::VISIBLE`, and a read of another table that
   needs a visible page joins that select instead of repeating the rule, as
   the menu does (`menu_items::Model::live_public_menu`). A paged post list
   (section 5) adds its filter as a variant of `posts::VisibleList` and reads
   its page through
   `posts::Model::find_live_visible_page(db, list, before, limit)`, where
   `before` is the keyset of the checked cursor (`Cursor::keyset`); it has the
   order, the comparison with the keyset, the extra row of `hasPreviousPage`
   and the batch reads of the authors and labels, and its handler answers
   `dtos::v1::posts::PostList` through `controllers::v1::posts::PostPages`,
   which holds the handles that the items need and is taken before the first
   query. A filter by a term, as `VisibleList::Search`'s, matches through
   `models::search` only. A list of the posts under one record, as an author's
   (`controllers::v1::authors`) or a label's (`controllers::v1::labels`),
   checks its `{id}` and its paging with `posts::record_list_request`, asks
   the record's live finder in the handler and passes what it answered to
   `PostPages::answer_under`, which makes a missing record the `404` and only
   then reads the page; its operation documents the paging with
   `PostPageQuery`. The request tests of such a list start from
   `tests/requests/public_record_routes.rs`, which has the rules that name no
   record. A post list that is not paged, as an archive month, reads a range
   of dates with `posts::Model::find_live_visible_between`; both make their
   items with `controllers::v1::posts::post_items`. A calendar month is a
   `domain::calendar_month::CalendarMonth`: `v1_params::year_month` reads one
   from a path, `bounds()` gives the Budapest midnights that a stored date is
   compared with, and `grid_bounds()` those of the whole weeks that hold the
   month, which the events' grid is (section 7.10). A list by name, as the
   colleagues' (`colleagues::Model::live_in_public_order`), sorts in the
   database with `list_page::order_expr`, the admin lists' own expression, and
   then by id ascending (ADR 0020 §4). A list with a hard cap, as the
   Diáktoll issues' (`diaktoll_issues::Model::live_public_issues`), orders and
   limits in its one query, by a constant of `src/domain/`. The handler reads
   rows only through
   such live-row finders, whose names have the word `live`; it calls
   `serve_content` for a body directly, because it takes no database
   connection (recipe 2 step 4). Only the routes of one post and of one page
   count reads (public-api.md section 15): their handlers take the
   `AnsweredRecord` extractor and note the id of the row that they found, and
   nothing more, because the layer `controllers::v1::read_count::count_reads`
   decides by the final status. A new route counts nothing unless the
   maintainer asks for it (`AGENTS.md`, "The public read counts").
5. **Handler** in `src/controllers/v1/<name>.rs` with `#[utoipa::path(...)]`
   that gives the full `/api/v1/...` path (the module's `ROUTE` constant), a
   `tag` and a unique `operation_id` (openapi-spike.md section 3, rules 2 and
   6): the tag is the first segment of the path after `/api/v1` and the id a
   verb and the resource in camel case, as the first endpoint has them
   (`settings`, `getSettings`). The handler's doc comment is the operation's
   published summary and description (rule 5), written for API users; its
   notes for the Rust reader are `//` comments, and it is `pub(crate)`, so
   that clippy asks for no `# Errors` section in the published text. It is
   registered through Loco `Routes` (`Routes::get` records the method
   directly; the route-coverage test fails for a route whose method Loco
   cannot read) and listed in `paths(...)` of `PublicApi` in
   `src/controllers/v1/openapi.rs`.
   The module's `routes()` writes each path in full and sets no prefix, and
   is merged in `controllers::v1::routes()` (`src/controllers/v1/mod.rs`)
   before its `.layer(...)` call, never added in `App::routes`: that builder
   adds the CORS layer of ADR 0014 and the panic handler, and
   `Routes::merge` drops a prefix. If `cargo loco generate controller`
   injected an `.add_route(...)` line into `App::routes`, move it there. A
   client error is a `crate::dtos::v1::error::Error` answered with
   `Ok(error.into_response())` (a refused parameter with
   `Ok(Error::from(rejection).into_response())`), never turned into a
   `loco_rs::Error`, which Loco logs at `ERROR` level; a database failure
   stays `?` and becomes Loco's `500`, logged by its kind and constraint
   (step 7 of recipe 1). A body that `serve_content` answers busy is
   `Ok(server_busy_response(busy.retry_after_secs))` of
   `dtos::v1::error` (`503 server_busy` with `Retry-After`). The search,
   which can keep a database connection busy for long, reads under places of
   its own, taken once the parameters are accepted
   (`controllers::v1::search_connections`,
   `models::search_connections::SearchConnections::read`, ADR 0130), and is
   answered the same way when it gets none in time. Another such read can
   get a share in `domain::connection_share` and a type over
   `models::connection_places`; that it may outlive its request needs an ADR
   of its own (ADR 0057 §3). In every other case the answer with a body
   sends `served.content`, `""` for `None` (DEC-5a), and never
   `served.refusal`, which is the admin's. A media URL comes from
   `domain::public_media` with the base of
   `controllers::v1::media::public_media(&ctx)`, and a stored value that
   the answer cannot send as stored (an image value that names no file, a
   gallery that is no array of strings) answers `null` or `[]`. Where the
   contract has no empty value for it (a banner's image), the whole item is
   left out instead, and so is every item with a link in a form that no save
   accepts, also where the contract's `link` may be `null` (the menu, the
   notices, the banners). Each logs a warning that
   `controllers::row_warnings::row_warnings(&ctx)` lets through once per row,
   kind and process, under a `RowWarning::kind` of the handler's own. Answer
   a `200` with
   `controllers::v1::caching::cacheable_json` (`no-cache` and the weak
   `ETag` of section 9, which Loco's `etag` middleware turns into a `304`),
   or `caching::preview_json` for a preview (`no-store`, no `ETag`); never
   with `format::json`, which sets neither. A query parameter that carries a
   secret, as the preview `token`, or a visitor's own text, as the search's
   `q`, must not reach the log: Loco's span holds the whole address, so
   `controllers::logger` takes it out there. The route layers give every
   error `no-store`, and the OpenAPI document describes the caching headers
   of every `GET` operation by itself (openapi-spike.md section 3, rule 7).
6. **Fixtures**: add every fixture that `public-api.md` section 17.1 lists for
   this endpoint, under the name used there, as invented data (never copied
   from production), to `FIXTURES` in `tests/support/fixtures.rs` (its
   module documentation has the rules). A fixture's load function writes its
   rows directly, through the models on the transaction that
   `FixtureWriter::db` gives, never through `/api/admin`; gives every row an
   explicit id below `TWIN_ID_OFFSET`; and writes the soft-deleted twin of
   every public row with `FixtureWriter::twin` (or `twin_with`, for a column
   that is unique over trashed rows too), as ADR 0011 asks of every public
   row type. A table without a trash (the site settings) has no twin, and
   its route's samples say so (`Rows::NoIds`). Each fixture's load function
   and the values its tests compare with live in a module of
   `tests/support/fixtures/` named after its table
   (`fixtures/site_settings.rs`). A test loads the fixtures it reads with
   `fixtures::load(&ctx.db, &["<§17.1 name>", ...])`, which returns the twin
   ids. `tests/requests/public_fixtures.rs` checks that each name is a §17.1
   name and that all fixtures load together. Check that each shape of the
   ADR 0019 section 2 table that the endpoint serves has its named fixture.
   Shapes that only legacy data has go into the import-path fixtures of
   section 17.2 (recipe 4).
7. **Specification tests** in `tests/requests/public_<name>.rs`: one test per
   rule, named after the rule (for example
   `home_paging_visits_every_published_post_once`), asserting full order,
   parsed JSON field by field, the response against its schema
   (`openapi_schema::assert_matches_operation` with the document from
   `served_document`), the twins' absence (a `404` for a twin's id, lists in
   full order without them), and the headers of section 16.2, with the
   helpers of `tests/support` (`public_get`, `assert_public_cors`,
   `assert_public_not_found`). Every `/api/v1` route in Loco's route table
   (`tests/support::public_paths`) gets the CORS and method checks of
   `tests/requests/public_router.rs` and the caching checks of
   `tests/requests/public_caching.rs` without further work. Time-dependent
   tests inject "now" (recipe 7). An answer that changes with the time alone,
   as `/canteen/current` does at Monday 00:00 (section 7.9) and `/notices` at
   the end of a notice (section 7.14), also gets a test that revalidates it
   with `If-None-Match` just before and at the change, which must end the
   `304`; the suites that compare two answers of a route run at
   `public_samples::suite_now()`.
8. **Route samples** for the global suite of section 16.3
   (`tests/requests/public_global.rs`, which fails until they exist): add a
   `RouteSamples` entry for each new route to `ROUTE_SAMPLES` in
   `tests/support/public_samples.rs` (its module documentation has the
   rules). Give path values and `accepted` values that reach a live row of
   the named fixtures: the base request must get the route's cacheable
   `200`, and its body must list a row whose twin one of those fixtures
   wrote (`rows: Rows::Twinned`; `Rows::NoIds` with the reason only for an
   answer without row ids). For every documented query parameter give an
   `other` value that is answered differently (a refused one is the usual
   choice), and a `Spaced::Value` that the route answers differently with a
   plus sign than with a space (a search text only the spaced form
   matches), or `Spaced::Unobservable` with the reason when no value can
   show it (a `limit`). An optional parameter that changes the answer, such
   as the preview `token`, stays out of the base request (`in_base: false`)
   and names the path of the row it is accepted on (`path: Some(...)`, the
   draft). `size` says what bounds the route's list (public-api.md section
   10, `tests/support/public_sizes.rs`). `tests/requests/public_sizes.rs`
   sends every `ListSize::Paged` route its values of `limit`, with more than
   100 rows there: when the base request lists other rows than the posts of
   the busy author or label, add its rows to `fill_the_paged_lists`, or the
   test fails. A bound of the code names the test that shows it, and a new
   reason for a list that is returned whole needs ADR 0023 section 4
   amended. The suite reports samples that cannot show a rule, then checks
   the trailing slash, `POST`, unknown and repeated parameters, `+`
   decoding, CORS, the error envelope, the schema, the twins and the `304`
   of every route, and sends random strings to every parameter. The route
   also gets a line in `PUBLIC_ADDRESSES` of `tests/support/record_types.rs`,
   with an address that reaches the records of the safety-net run, and its
   template goes into `shown_by`, or `inside`, of every record type it shows
   (recipe 2 step 10). A route that shows no record of any type gets its
   reason in `WITHOUT_RECORDS` there instead.
9. **Smoke check**: a new route also gets its check in the smoke suite that
   the nightly rehearsal and gate G8 run against a real server (cutover.md
   §5.2). Add it to `Route` in `src/domain/smoke/route.rs`, with the check it
   belongs to, and the request with valid parameters found from other
   answers to that check in `src/tasks/smoke_public_api/suite/`; a rule that
   production data can break gets a pure function in `src/domain/smoke/` and
   a test in `tests/tasks/smoke_public_api/` that breaks it between the
   server and the suite, because a unit test of the function does not notice
   when the suite stops calling it. A
   new member with the address of a file goes into `FILE_MEMBERS`
   (`content.rs`). `every_public_route_has_a_smoke_test_and_every_file_member_is_known`
   fails until both know it. Its output never holds a value of an answer.
10. **Contract**: review the `.snap.new` the tests write beside
   `tests/requests/snapshots/openapi_document.snap` and accept it (`cargo
   insta review`), bump `info.version`'s minor by hand for an addition, and
   keep the route-coverage test of `tests/requests/openapi.rs` green (ADR
   0005 section 4). A snapshot change is an API change: say so in the PR.
11. **PR**: `feat(api): ...` (or with `db`/`admin` scopes if the slice adds
   them), `Closes #N` for the PUB or NEW parity IDs it finishes.

---

## 4. Add an importer step

The `import_mysql` task (ADR 0017) imports the legacy MySQL data once, at the
cut-over, and every night in the rehearsals. `docs/design/data-migration.md`
is its specification; each slice adds the step for its own tables.

1. **Read the table's mapping** in `data-migration.md` section 6, the global
   rules of section 5, the defects (D-numbers) of section 8 that touch it and
   its verification checks in section 10.
2. **Pure transforms** in `src/domain/` (ADR 0008): one function from legacy
   row values to the target row, taking every input as an argument, including
   `snapshot_at` and the resolution entries. The entries come from the
   step's section of the validated resolution file,
   `domain::import_mysql::resolutions::ResolutionFile` (data-migration.md
   section 8.2), whose precondition fields (`expect_*`) the defect check
   compares with the source row; a defect that needs a new section or field
   adds it there, to `Section::fields` and to the schema table of section
   8.2 (`tests/image_data/` compares the two), with a test of every new
   message. Each defect of the table is a `DefectRule`
   (`src/domain/import_mysql/defects.rs`, ADR 0017 §3, ADR 0047; D8's
   `DuplicateNames` in `src/domain/import_mysql/labels.rs` is the model):
   `detect` finds every instance in the source rows on every run, never from
   the file, each with its row ids, its public paths (`/posts/<id>`,
   `/information/<slug>`, `/search/label/<id>`; another kind needs an ADR
   that amends ADR 0047 §3, as ADR 0052 did for labels) and the defect's
   proposed default of section 8.1 where the rule can compute one; `found`
   reads the precondition of an entry whose row the rule no longer finds
   (for D3 it decides whether the entry holds, for N7 whether it is no
   longer needed); `resolution` turns a valid entry into what the step
   applies. How the defect's entries work is the defect's own
   `DefectId::entry_policy` (ADR 0047 §4: required, optional for D10, a fix
   made in the source for D3, an acceptance for N7
   whose entry is listed as no longer needed once its unchanged body has
   no unplanned removal, none for D4 and D7), never the rule's. A value
   the report or the sheet shows is a `Value`; a new fixed word joins the
   closed `Word` enum, never a string. The step runs it with
   `DefectDetector::new(options.mode, &file).run(&rule, &rows, &mut
   parts.defects)` and applies the returned `Decisions`: the entry's
   resolution, the default, or the source value. A rule whose resolution
   changes an earlier table runs before that table's step (D2 before
   `authors`, `posts::choose_authors`), and a row whose source value the
   target does not take is `refuse`d with `TargetRule::OpenDefect`, which
   the run does not count a second time (D3). Never compare a
   precondition or stop on a defect in the step itself. A rich-text body
   goes through the content write service,
   `models::content::ContentSanitising::renormalise_legacy` (ADR 0013 section 6),
   never through `domain::normalise::normalise` alone: it runs the
   normaliser with the sanitiser that every write uses, up to N7 and the N9
   checks (`data-migration.md` section 7, its readings in 7.4), and returns
   the refusal, or a `StoredContent` with the body, its search text, its
   policy and its integrity tag, which `post_columns` or `page_columns` puts
   into the active model; without the policy and the tag, every read would
   sanitise the body again. A NULL body stays NULL and is not passed. Beside
   the body it returns the files of the inline `data:` images (N4), planned
   in the folder of the row, which `tasks::import_mysql::inline_images::store`
   writes, once per table, after every row is judged and before the
   first is written (`data-migration.md` section 4.3). `renormalise`, without
   `_legacy`, is for bodies that backend3 stored: it refuses such an image.
   A step with bodies calls none of this itself: `tasks::import_mysql::bodies`
   brings every body to its fixed point, reports and reviews them all
   together (`BodyImport::normalise_and_review`), hands back what to store
   (`StoredBodies::take`, `expected_body` for V4) and, after the step has
   judged its rows, writes the files (`store_inline_images`), as the posts'
   and the pages' steps use it. The step then calls `BodiesToCheck::check`
   right after its writer, which reads every stored body back for V5 and V6
   (`domain::import_mysql::body_checks`, `legacy_markup`). These judge the
   normaliser, so they never call one of its rules, and a new difference that
   a rule makes in a text is an exception of its own in `body_checks`, with a
   proof, a body that it excuses and one that differs in one more word. The
   diff of each changed body goes into `posts.diff` or `pages.diff`
   (`BodyDiffs`), the only output that may hold a word of a body. Its pure
   half is
   `domain::import_mysql::bodies`: a `LegacyBody` is a row's source with what
   became of it, `review` runs D4 (posts only) and N7 through the detector
   and through `n7_review::N7Review`, which
   refuses a body with an unplanned removal unless an `N7-accept` entry
   accepts the row (a dry run collects every refusal, `apply` stops at the
   first), and a `BodiesPart` is a table's bodies' part of the report. A body
   that the normaliser refuses refuses its row, by `TargetRule::Body`.
   A new normaliser rule adds its step to the pass in
   `src/domain/normalise/mod.rs`, its `Rule` variants, and a
   before-and-after pair to `tests/fixtures/normalise/` (a new N7 rule a
   pair named after it, `n7-<rule>`; the runner,
   `tests/normalise/fixtures.rs`, says what it checks); a rule that plans
   a removal that N7 makes (it rewrites the markup before N7 sees it, or
   N7's `PLANNED_REMOVALS` gains a row) takes the fixtures it settles off
   the runner's `UNPLANNED` list. The admin's editor round trip
   (`admin/src/rich-text/normaliser-round-trip.test.ts`, data-migration.md
   section 12) loads the output of every pair and must save it byte for
   byte, so an output is always in the editor's stored form. A rule that the
   editor has too gets a case in `tests/fixtures/embed_cases.json` or
   `tests/fixtures/structure_cases.json`, which both suites make. Unit tests
   cover every rule of sections 5-7 for the table, each defect including a
   precondition mismatch, and each exemption flag of section 4.3; proptests cover
   round trips and idempotence.
3. **The step** in `src/tasks/import_mysql/<table>.rs` (code that only the
   task uses, ADR 0008 rule 5; `authors.rs` is the model, `labels.rs` for a
   step with a defect, and `accounts.rs` for one with join tables or a check
   of its own), called from
   `run(&source_db, &target_db, &ImportOptions, &LoadedResolutions, &mut
   ReportParts)` in `src/tasks/import_mysql/mod.rs`, inside the one
   target transaction that `run` opens (`target::in_import_transaction`,
   whose `dry-run` rolls back and `apply` commits), after the checks of the
   code tables and of the empty target. The source rows are read inside the
   locked source session
   (`src/tasks/import_mysql/session.rs`): the step adds a field to
   `SourceRead`, which `session::read` fills on `SourceSession::connection`
   before the session closes (a table keyed by its own `id` in one line,
   with `SourceSession::rows_by_id`), so every row is read under the one
   `LOCK TABLES` (only the task reads `ctx` and the source setting
   `settings.import.source_database_url`, which production and development
   fill from `IMPORT_SOURCE_DATABASE_URL`; data-migration.md section 4.1),
   and only with `tasks::import_mysql::source::select_rows`, the source
   query layer: it reads only the 17 tables of the allow-list in
   `src/domain/import_mysql/source_tables.rs` and refuses any other table,
   the newsletter's first (NWS-01), before it sends anything. The one
   other read, `select_rows_in_physical_order`, has no `ORDER BY` and takes
   `menu_items` alone, whose stored order is what the live site serves
   (section 6.11, ADR 0018 §3.6); no other step reads or needs that order.
   Both select the columns of the table's entry in
   `src/tasks/import_mysql/expected_schema.rs`, which the session's
   fingerprint has checked. Its errors carry no part of the source URL.
   Only `src/tasks/import_mysql/source.rs` and `session.rs` build or send a
   statement to the source or open a connection to it:
   `tests/architecture.rs` fails when another file of the import task names
   sqlx's statement or connection API (`sqlx::query`, `Executor`,
   `MySqlPoolOptions`, `MySqlPool::connect`, ...). A new kind of statement
   goes into a file that joins `SOURCE_STATEMENT_FILES` in that test, names
   its tables from `SOURCE_TABLES` and maps the driver's errors with
   `source::source_error`, as `session.rs` does. The sequences use the
   session's `AUTO_INCREMENT` values (`SourceFacts`, data-migration.md
   §5.1). A target table that the step writes and that
   `IMPORT_TARGET_TABLES` (`src/domain/import_mysql/target.rs`) does not
   list joins it, so the guard refuses a target in which it holds a row
   (section 4.2), and the insert order of section 4.3 names it in the same
   place (`tests/domain/import_target_tables.rs` compares the two).

   The step decodes the rows after the session, and `run` decodes those of
   every step before the first table is written, with a `LegacyRow`
   (`src/tasks/import_mysql/row.rs`), whose `id`, `reference`,
   `optional_reference`, `text`, `optional_text`, `optional_instant` (a
   `TIMESTAMP`, section 5.2), `utc_datetime` (a `DATETIME` that Laravel wrote
   in UTC), `wall_datetime` (a `DATETIME` read as it stands, without a zone:
   an event's start or end, a Europe/Budapest wall time that the step
   converts with `input::stored_wall_time`, ADR 0010 point 6, or a
   `canteen_data` audit value, whose zone the run's
   `canteen_audit_local_before` decides), `date` and `optional_date` (a
   `DATE`), `json` and `boolean` apply the global rules of section 5.3
   (`domain::import_mysql::values`) and stop the run, naming table, row and
   column; a new kind of value gets its rule and its method there. The step
   collects the rows of each table with `row::decoded`. A step with several
   tables keeps each result in a `row::Unread` and returns that when one is
   missing, never a `?` between two tables, and `run` does the same with the
   steps: so the run stops only once every table is decoded, and names every
   such row (the first 50, then a count).
   `code` and `optional_code` read a `smallint unsigned` code as it stands
   (section 5.3, "Codes"): the step's domain rule checks that the target
   knows it, so an unknown code refuses only its row. Read a
   legacy column that admits NULL with an `optional_` method, whatever its
   target column is, and another row's id never with `id`: a NULL for a
   `NOT NULL` target column and a reference to no row refuse only their row,
   which a dry run collects (ADR 0047 section 2).

   The step's `decode` returns its rows as a `writer::Decoded`: the decoded
   rows, and `read`, what the session read of the legacy table (its row
   count and ids, `SourceRows`), which `row::source_rows` takes from the
   session's rows themselves after they are decoded, never from the decoded
   rows. Hand it every row that the session read of the table, also when the
   step skips some of them; `tests/architecture/source_reads.rs` fails on
   any other construction of a `SourceRows` in `src/`, though it cannot see
   which rows a step hands over. The step builds its target rows with the
   pure transforms and hands them to the shared writer
   (`src/tasks/import_mysql/writer.rs`) as an `EntityTable`, which
   `EntityTable::new` makes from that `read`, in the
   foreign-key order of section 4.3 and, within a table whose rows refer to
   each other, parents first. V1 and V2 compare the target with `read`, not
   with what the step hands over, so every legacy row is accounted for:
   `add` (the active model with every column set, `None`
   included, and the entity's revision snapshot, recipe 2 step 6), `refuse`
   (a field rule of `src/domain/` that the import keeps, the documented form
   of a legacy value that no save writes, `TargetRule::LegacyForm`, as a
   post's legacy preview token, a NULL for a `NOT NULL` target column,
   `TargetRule::not_null`, or a value that several legacy rows have and a
   unique index of the target takes once, `TargetRule::Shared`, which the
   step finds over all rows before the first is written and which refuses
   every row of the group, naming the others, as a page's slug), `drop_row` (a resolution drops it, with the
   defect whose resolution does) or `merge_row` (D8 merges it into another
   row, which the report names). A row that the step leaves out otherwise
   fails V1 and V2, and so does a drop by a defect that section 10's
   reference counts do not document for the table: a new delta of an entity
   table joins `DOCUMENTED_DROPS` (`src/domain/import_mysql/tables.rs`)
   with section 10's table. A row that a resolution adds without a legacy
   row (D2's generic author is the only one) goes through `create`, under
   the id that `TableWriter::new_row_id` gives, and V1 and V2 expect it only
   where `DOCUMENTED_CREATIONS` in the same file names the table and the
   defect, with section 10's table. A save-time rule that section 4.3 exempts
   is a variant of `Exemption` (`src/domain/import_mysql/tables.rs`), and
   each row it applies to goes into `exempted`; the ids that each resolution
   changed go into `resolved`. `TableWriter::write` does the rest, so no
   step repeats it: the bulk inserts without save hooks, the `import`
   revisions, the one `import` activity entry with the resolution file's
   digest (`LoadedResolutions::digest`, never a second read of the path;
   section 5.4), the sequence of section 5.1, the checks V1 to V4, V7 and the
   table's part of the report. V4 (section 10) compares every column of every
   row read back with what the step expects, so a step hands over two things
   that `EntityTable::new`, `JoinTable::new` and every row ask for: a
   `DigestedTable` (`domain::import_mysql::digests`), a constant beside the
   pure transforms that names every column of the table, its key and what the
   report may show of the rows (`RowDetail`: `Listed`, or `Sealed` for a
   table whose whole row somebody could try values against, such as an
   account, section 11.3), and with each row its `ExpectedRow`, one cell per
   column in the same order, computed from the legacy row and the transforms,
   never from the active model, as `LegacyEvent::expected_cells` does. The
   writer refuses a `DigestedTable` that lacks a column of the entity. A value
   that two runs over one source may store differently (a random one, the
   time, `snapshot_at`) is an `ExpectedCell::Run`, with a line in
   `digests::RUN_COLUMNS` and in section 11.2's list; and the table's rows
   join `tests/tasks/import_determinism.rs`, which imports one source into
   two databases and fails on a table without a row and on a difference
   that is not on that list. `TableWriter::write` runs V11 (section 10) too
   for a step that hands it a `TimesPlan`: the legacy value of every compared
   time of every added row (`domain::import_mysql::times::ExpectedTimes`, a
   `SourceTime::BudapestWall` for an event's start or end, a canteen day's
   date (its midnight) or a `canteen_data` audit value before the run's
   `canteen_audit_local_before`, which the stored instant must give back in
   Budapest to the second, a `SourceTime::Instant` for a UTC column, or `None`
   for a column that must be NULL) and
   a plain function that gives the same columns' instants of a row read back;
   `events.rs` and `canteen.rs` are the models. Such a table joins
   `checks::TIMED_TABLES`, and a join table joins `JOIN_TABLES` beside it, so
   that the report's list of checks looks for the result.
   V7 looks below `storage_root` for every file
   that a written row names in a column of the file-owner registry
   (`FILE_OWNERS`, read from the row's revision snapshot), so a table whose
   columns are registered needs no code for it; a missing file fails the run
   in both modes, after its last table (section 10). V15 compares the addresses
   that the public API makes of those columns with backend2's: a new column of
   an imported table there is a variant of
   `domain::import_mysql::media_addresses::AddressColumn`, whose test fails
   until it is one, with its legacy values (`LegacyValues::new`) and its query
   (`src/tasks/import_mysql/media_addresses.rs`). A body that the
   normaliser changed also needs its `import_original` revision first:
   `add_rewritten` the row with the snapshot that holds the legacy body, as
   `posts.rs` does, instead of `add`ing it. `revisions` is append-only
   (ADR 0011 section 5), and the writer appends a row's `import` revision
   with its table, so its snapshot is complete then: a value that a later
   table holds and the snapshot names (a post's label ids after D8) is
   handed to the step before its table is written, never patched in later.

   A join table goes to `TableWriter::write_links` as a `JoinTable`, after
   the tables it joins. It has neither an id nor revisions (its rows are in
   their parent's snapshot, section 5.4), so the writer inserts the rows,
   writes the activity entry and checks V1 and V4. `JoinTable::new` takes the
   number of legacy rows that its step decoded from the session's read, one
   for each row read, and the table's `DigestedTable`; each row is `add`ed,
   with its legacy key for a refusal and its `ExpectedRow` for V4, or counted:
   by `leave_out` when a rule of section 6 leaves it out (a deleted
   account's role assignment), by `drop_rows` with the defect whose
   resolution drops it with the row it links (D8's collapsed pairs, the
   links of D6's dropped days). V1 takes off a defect's link drops only
   where section 10 documents that delta for the table, as for an entity
   table: a new one joins `DOCUMENTED_LINK_DROPS` beside
   `DOCUMENTED_DROPS`, and any other still fails V1, by the defect's name
   (the maintainer's answer of 2026-12-19, "Name the defect and check it
   against a list", research: DECISIONS R68 (D319)).
4. **Refusals** (section 4.2): in `apply`, an uncovered defect instance
   (where the defect needs an entry), a precondition mismatch (a changed
   row, or an entry for a row that the rule no longer finds, except a D3
   entry whose post has the pinned value) or a row that a constraint or a
   kept field rule refuses stops the import with a message that names the
   defect id or the table, the row id and the rule. A dry run collects each
   of them and goes on (ADR 0047): the detector does it for the defects, and
   the writer for the rows, by retrying a failing batch row by row inside
   savepoints, so each refused row is reported and left out. `run` ends with
   `ReportParts::conclude`, which fails a dry run that collected a problem,
   so it still exits non-zero, and either mode when a file is missing (V7), an
   invariant is broken (V8) or a media address changed (V15).
   A refusal never shows a value of the row: it may be an account. A legacy
   calendar day converts through `budapest::date_to_stored_midnight`, never
   `date_to_midnight`, and its `NoMidnight` or `AfterTzTable` (a day after
   `budapest::CHRONO_TZ_LAST_CHANGE_YEAR`) stops the import and reports the
   row (ADR 0010 point 6, ADR 0041 §2).
5. **Verification and report**: the writer runs V1 to V4 and V7, and V11 with
   a `TimesPlan`, and reports the table, a step with bodies runs V5 and V6
   (step 2), and V8 and V15 run once after the last step;
   add the other checks of section 10
   that touch it (an invariant that a query can ask for is a variant of
   `domain::import_mysql::invariants::Invariant` and of the V8 row), the data
   shapes and fallback branches of its rows to
   `src/domain/import_mysql/shapes.rs` (ADR 0019 section 2, section 11.3), the
   shapes that a visitor can see to public-api.md section 17.2 and to
   `tests/tasks/import_public_api.rs`, which imports one source and asks the
   public API for the exact answer of every row (write the expected answer out,
   never compute it with a function of backend3), and
   the step's further data to the run report of section
   11.3: it joins `ReportParts` in `src/domain/import_mysql/report.rs`, as
   the source session's `source` does, and the step fills it through the `parts` that
   `run` receives as soon as the step ends, so the report of a run that
   fails later still shows it; `RunSummary` renders `summary.json`,
   `report.md` and the editors' sign-off sheet `signoff.md` from it. The
   detector fills the Defects part and the sheet (`parts.defects`); a
   defect that needs another column on the sheet (D1's, D5's and D7's
   current date, `signoff::shows_current`) adds it in
   `src/domain/import_mysql/signoff.rs`, whose property test checks every
   line of a section against that section's columns, and says how its
   table words NULL (`signoff::null_text`). All text on the sheet is Hungarian
   (data-migration.md section 8.2; research: DECISIONS R38 (D163)), in ADR
   0021 section 6's terms: a new heading, phrase or defect title, and a new
   `Word`'s wording in `signoff::word_text`; `report.md` and `summary.json`
   stay English. Nothing but legacy ids, calendar days, instants, SHA-256
   digests, index image paths, the words of `Word` and live-site paths may
   go on the sheet, and two things that the Defects part never holds and
   only `signoff::render` shows: D6's menus side by side (dish names, never
   a person's name; ADR 0047 §3), which the canteen step hands over in
   `ReportParts::duplicate_menus`, and, after the defects, the two lists of
   the posts' and the pages' bodies (the dead host and the images without
   alternative text: ids, public paths and numbers, never a text of a body;
   ADR 0114, ADR 0138), whose rows `BodiesPart::sign_off_lists` takes from
   the bodies' parts, `ReportParts::bodies`. Anything else on the sheet needs
   an ADR that amends ADR 0047 §3. In `report.md`, `escape_cell` keeps the
   control characters of a legacy value out of the operator's terminal, so
   every cell goes through it. A step that fills a Markdown section
   replaces its "No import step of this build reports here yet." line. Add
   new `summary.json` fields without changing `REPORT_FORMAT`; rename or
   remove one only with a `REPORT_FORMAT` bump.
6. **Fixtures**: test the step through the whole task on synthetic rows
   (`tests/tasks/import_labels.rs` is the model): `with_legacy_rows`
   (`tests/tasks/legacy_rows.rs`) makes a MySQL database of the test's own
   with the legacy schema, the legacy roles and permissions
   (`tests/fixtures/legacy/access.sql`), without which the import refuses a
   source, and the test's SQL, so the compose source stays empty and tests
   with different rows run in parallel. `with_importable_source`
   (`tests/tasks/import_mysql.rs`) adds the app, with that source set. The
   tests assert the imported rows, the second run refused by the step's own table, the
   collected and the stopping refusals, and, when the legacy table has
   write-instant columns, a `snapshot_at` earlier than its rows refused. The
   rows cover every production shape of the table that `public-api.md`
   section 17.2 and the ADR 0019 section 2 table list, written by hand in the legacy format, and
   assert the result through the public API's request helpers.
7. **Safety**: the source must be a local throwaway MySQL in `test`,
   `development` and `e2e`. The guard hook blocks a non-local
   `IMPORT_SOURCE_DATABASE_URL` for cargo commands (ADR 0024 section 4,
   layer 2), and the task itself refuses a source that is not local there
   (layer 3, `src/domain/import_mysql/source_guard.rs`): the host must be
   `localhost`, `127.0.0.1` or `::1`, or the URL's `socket` parameter must
   name a Unix socket; a container-network name such as `mysql` is
   refused. Never point a run at the production database; the operator
   runs the production import in the cut-over window.
8. **Run it**: start the source, `podman-compose --profile import up -d
   mysql`, and load `schema.sql` and `access.sql` of `tests/fixtures/legacy/`
   into a database of your own, `verseghy_test_<name>`, as `loco_rows`, with
   the container's own client (the command is in `AGENTS.md`, "Commands";
   the compose source's `verseghy` has no roles, so the import refuses it),
   then
   `IMPORT_SOURCE_DATABASE_URL=mysql://loco_rows@127.0.0.1:3306/verseghy_test_<name>
   cargo loco task import_mysql mode:dry-run snapshot_at:<RFC 3339, UTC>
   resolutions:data/import/resolutions.toml storage_root:<dir> report:<empty
   dir>` against the local databases (the default `resolutions` path is the
   image's copy, `/app/data/import/resolutions.toml`), then check
   `report.md`, `signoff.md`, `summary.json` and the two `.diff` files in the
   report directory. The task refuses
   an unset source (empty or `disabled`), an unknown argument, a
   `snapshot_at` that is not UTC or lies after the start of the run, a
   report directory that is not empty or lies inside `storage_root`, and a
   resolution file that fails validation (every problem is named by entry
   and field). Once it runs, it refuses a target whose `roles` or
   `user_permissions` CHECK differ from the code, or in which a table it
   writes holds a row (recreate the local database to start over, as the
   `AGENTS.md` commands say), a source whose schema differs from the
   expected DDL, a `snapshot_at` earlier than the latest timestamp in the
   source, and legacy accounts, roles or permissions that break an assertion
   of sections 6.12 to 6.15. The task and its MySQL driver exist only with
   the default Cargo feature `import-mysql`; code and tests that use the driver are
   behind it, and the CI `Test` job builds and tests once without it. Its
   tests set the source in the context they run the task with
   (`tests/tasks/import_mysql.rs`), because `config/test.yaml` names none;
   the source layer's and the source session's tests read the compose
   source (`tests/tasks/import_mysql_source.rs`,
   `tests/tasks/import_mysql_session.rs`), and the target's checks have
   theirs in `tests/tasks/import_mysql_target.rs`.
9. **PR**: the `import` scope, for example `feat(import): import labels and post labels`,
   with the D-numbers it resolves and the parity IDs it finishes.

---

## 5. Add a Rust dependency

Every requirement of the workspace lives once, in `[workspace.dependencies]`
of the root `Cargo.toml`, and the crates inherit it. Dependabot rewrites only
that table of the root manifest, so a requirement in the root package's own
tables gets every update beyond it as a Cargo.lock-only PR that fails every
`--locked` job. `migration/` inherits too, although Dependabot would rewrite
its manifest: each requirement and its reason then live in one place, and the
two crates cannot drift apart (the header of `Cargo.toml` and the cargo entry
of `.github/dependabot.yml`).

1. **Need**: check that Loco does not already do it (`AGENTS.md` rule 2) and
   that the crate's licence is on the `deny.toml` list (ADR 0022 section 4).
2. **Workspace entry** in the root `Cargo.toml`, `[workspace.dependencies]`:
   the version requirement, with a comment that says why the crate and its
   features are there. `default-features = false` and a rename
   (`package = "..."`) go here, because a member cannot set them. So do the
   features that every crate using it needs. Write it as
   `<crate> = "<requirement>"` or `<crate> = { version = "<requirement>", ... }`,
   with bare keys, never dotted (`<crate>.version = ...`) or quoted
   (`"<crate>" = ...`) ones: Dependabot rewrites the requirement in place by
   searching for those forms, does not find the others, and their updates
   would be Cargo.lock-only PRs again (`check-workspace-deps.sh` rejects
   them). Avoid a rename where you can: Dependabot's parser skips a renamed
   entry, so it gets no version updates and is bumped by hand. Keep the
   literal `[dependencies]` out of the comments above the package's own
   table: `cargo loco generate deployment lambda` injects after the first
   line that matches `\[dependencies\]` (`scripts/tests/test-generator-anchors.sh`
   checks that).
3. **Member entry** in the crate that uses it (`[dependencies]` or
   `[dev-dependencies]` of the root package, or `migration/Cargo.toml`):
   `<crate> = { workspace = true }`, plus `features = [...]` that only this
   crate needs (features only add up) or `optional = true`. Nothing else goes
   here. Once the workspace entry exists, `cargo add <crate> -p backend3`
   (`--dev` for a test dependency, `-p migration` for the migrations) writes
   the equivalent `<crate>.workspace = true`; before that, `cargo add` writes
   a plain requirement into the member, which the check below rejects.
4. **Lockfile**: build once without `--locked` (`cargo build`) so
   `Cargo.lock` picks the crate up, and commit `Cargo.toml` and `Cargo.lock`
   together.
5. **Dependabot rule**: if the crate's types cross Loco's API or an ADR pins
   its major, add an ignore rule with its reason to the cargo entry of
   `.github/dependabot.yml`, following the rules in that file's header.
6. **Licence notices**: `bash scripts/crate-notices.sh --out target/licenses`
   (after `rm -rf target/licenses`), which writes the notices that the image
   ships and fails on a gap, as the `cargo-deny check bans licenses sources`
   job does (ADR 0042). If it says that a crate gets the standard text
   although it ships a licence file, or that a file a clarification names
   has changed, read the file and add or renew the crate's clarification in
   `about.toml` with the SHA-256 it prints, in the one form `about.toml`
   uses (its comment says which). A licence that `deny.toml` allows for one
   crate only goes into that crate's `accepted` in `about.toml` too. A new
   `-sys` crate that compiles bundled C code under a licence its `license`
   field does not declare (as libwebp-sys and libdeflate-sys do) gets a
   clarification that names the bundled licence file.
7. **Check**: `bash scripts/ci/check-workspace-deps.sh` (the `Toolchain`
   job runs it), `cargo deny --workspace --all-features check bans licenses
   sources`, then the `AGENTS.md` gate.

Generators: in loco-gen 1.4.0, only `cargo loco generate deployment lambda`
adds a requirement to `Cargo.toml`: `lambda_http = { version = "1.3" }` in
the package's `[dependencies]` (and `[package.metadata.lambda]` at the end).
`oauth` and `notifier` turn on a `loco-rs` feature there. backend3 ships as a
container image (ADR 0022), has its own sign-in (ADR 0006) and sends no
notifications, so it runs none of the three, but if one of them or a future
generator adds a requirement to a member table, move it as in steps 2 and 3:
`check-workspace-deps.sh` names the entry and the fix. Bumps of `loco-rs` and
the Sea-ORM crates stay dedicated PRs (ADR 0024 section 3); they change the
same `[workspace.dependencies]` entries.

---

## 6. Add a task

A `CronJob` in website_k8s runs a recurring task as `backend3-cli task <name>`,
and an operator may run it by hand; the shared advisory lock keeps the two
apart (ADR 0016 §4).

1. **Generate** it with `cargo loco generate task <name>` and a snake_case
   name; rewrite the generated test on `tests/support::with_app` (recipe 1
   step 11). Its arguments are `key:value` pairs (`vars.cli`): `backend3-cli`
   refuses any other form before the task runs
   (`src/domain/task_arguments.rs`), so the `vars.args()` of the vendored
   Loco skill, with its flags and file lists, is not used here, except to
   refuse one of the task's keys that comes twice, which Loco's map of the
   pairs hides by keeping only the last: pass `vars.args()` and the task's
   keys to `task_arguments::repeated_key`, as `create_account`,
   `import_mysql`, `compare_import_reports`, `content_normalize`,
   `export_activity`, `export_rich_text_bodies`, `staging_seed`,
   `seed_release1` and `smoke_public_api` do. A task that writes private
   files (stored bodies, a report about them or about the site) takes their
   directory as a required argument, compares it with `settings.media.root`
   and creates it and its files through `src/models/private_dir.rs`, and puts
   nothing of a row into a message or a log line, as `content_normalize`,
   `export_activity` and `export_rich_text_bodies` do.
2. **Lock**: after checking its arguments, `run` does all of its database
   work inside `with_task_lock(&ctx.db, &self.task().name, || async { ... })`
   (`src/models/task_lock.rs`) and returns `Ok(())` for both outcomes, so a
   run that finds the lock held exits 0. The two exceptions are
   `compare_import_reports` and `smoke_public_api`, which fail then, because
   their exit code 0 says that two reports are equal (ADR 0123) and that
   every check passed (ADR 0143); another one needs an ADR of its
   own. Lock under the registered name, and never take an advisory lock by
   hand. Write the call in the body of the `impl Task for <Type>` that
   `cargo loco generate task` writes, with
   `&self.task().name` as its second argument, and keep the generated
   `tasks.register(tasks::<name>::<Type>);` line in `register_tasks` itself
   (a `#[cfg(...)]` in front of it is fine): `tests/architecture.rs` fails
   for a `Task` impl without that call, for a registered task whose impl it
   cannot read at that path, and for any other statement in
   `register_tasks`, such as a helper that registers tasks (research:
   DECISIONS R15, D95). It sees the call, not what runs outside it, so
   review checks that all of the work is inside. The helper's holder sets
   its own timeouts and isolation level, so the database defaults an
   operator sets do not end or change it; the task's own transactions stay
   under them.
3. **Idempotent**: two runs give the same result as one, because the
   `CronJob` retries a failed run. A task that needs the uploads volume only
   enqueues a job for the worker (ADR 0015 §3), as
   `enqueue_media_trash_purge`, `enqueue_sitemap` and
   `enqueue_media_storage_scan` do. The one task that reads the volume
   itself, `orphan_sweep`, runs by hand in a backend3 pod, which mounts it,
   never as a `CronJob`, and it too only lists the files and leaves their
   removal to the `DeleteOwnedFiles` job (research: DECISIONS R31 (D141)).
   `staging_seed`, which stores the pictures of its posts there, runs by hand
   too, in staging's backend3 pod and never on production (ADR 0113), and
   `seed_release1`, which stores the partner banners' pictures, runs by hand
   in a backend3 pod right after the import (ADR 0142).
4. **Tests** in `tests/tasks/<name>.rs`, including the lock-held test that
   ADR 0016 (Consequences) requires of every task: take the lock with
   `support::hold_task_lock(&ctx.db, "<name>")`, run the task with
   `loco_rs::boot::run_task::<App>`, and assert `Ok` (an error for the
   exceptions of step 2) and that none of the work happened, as
   `tests/models/task_lock.rs` does for its probe task.
5. **CronJob**: a recurring task needs its `CronJob` in website_k8s, with the
   settings of the ADR 0016 §4 table; that PR is left for human review.

---

## 7. Use the current time

The rules that compare with "now" read one source, the app clock in the
`AppContext` (ADR 0010 point 7), so every time-dependent rule can be tested
at a chosen instant (public-api.md section 16.2). The instants that rows
store, the audit columns and the instants of revisions and activity
entries, come from PostgreSQL's clock instead (step 6). `App::after_context` registers the system clock; the
interface is `Clock` in `src/domain/clock.rs`.

1. **Read it once, at the edge.** A controller, worker or task takes
   `crate::app::clock(&ctx)?.now()` (a `DateTime<Utc>`) once per request or
   job run and passes the instant down. `src/domain/` takes "now" as an
   argument (ADR 0008 rule 1) and computes "today" from it in Europe/Budapest
   with `budapest::today(now)` (`src/domain/budapest.rs`, ADR 0010 points 5
   and 7). Models and external-system code take the instant, or
   `&dyn Clock` where one call needs several readings (the session extractor
   of ADR 0006 section 1), never `&AppContext`.
2. **Never read the system time yourself.** `tests/architecture.rs` fails on
   every other read of it in `src/`, unit tests included (`Utc::now`,
   `SystemTime::now`, Sea-ORM's `ChronoUtc::now` and the other forms the
   test lists), on chrono's `Local` (it reads the process `TZ`, ADR 0010
   point 4) and on `set_clock` outside `src/app.rs`. `Instant::now` stays
   allowed outside `src/domain/`: it measures durations and never becomes an
   instant.
3. **Tests.** Unit tests inside `src/` pass an instant, or `FixedClock` where
   the code takes a clock. Integration and request tests use
   `tests/support::with_app_at(instant, |router, ctx, clock| ...)` or
   `with_server_at(instant, |server, ctx, clock| ...)`; the `TestClock` stands
   still until `clock.advance(TimeDelta)` or `clock.set(instant)` moves it.
   It replaces the system clock after boot, so code that runs during boot
   (hooks, initializers) still sees the system clock.
4. **Limit: Loco's JWT reads the system time.** `JWT::generate_token` sets
   `exp` to the system time plus its `expiration` (seconds), and
   `JWT::validate` checks `exp` against the system time with a leeway of 0
   (loco-rs 1.4.0 `src/auth/jwt.rs`). A handler that wants a token to end at
   an instant `target` passes `target - clock(&ctx)?.now()` as the lifetime;
   in production the app clock is the system clock, so `exp` is `target`, to
   the second, or one second later when the system clock's second turns
   between the app clock's reading and Loco's. A deadline that `exp` must
   never pass, such as the absolute session limit, counts the lifetime from
   "now" rounded up instead (`domain::session::renewal`), so that it may end
   up to one second early but never late. Under a `TestClock` the lifetime
   is still exact, but `exp` is the wall clock plus it, and moving the test
   clock neither ages nor expires a token. Session tests (ADR 0006 section 1) assert exactly what
   the handler derives from the app clock (the lifetime, and values computed
   from it such as a cookie's `Max-Age`), and check `exp` only against that
   lifetime added to wall-clock readings taken just before and after the
   request. These readings and the boot test of the system clock are the
   only reads of the wall clock in tests. To test a rule that compares a
   token's `exp` or `auth_time` with "now" (the sliding refresh), place the
   app clock relative to a real token instead of ageing the token:
   `tests/support/session_refresh::place_session` signs it, reads the `exp`
   Loco wrote and sets the `TestClock` to that `exp` minus the time left, so
   Loco still accepts the token while the rule sees exactly the remaining
   time and the `auth_time` the test chose (`tests/requests/auth_refresh.rs`).
5. **Generated code.** The first `cargo loco db entities` for a table with
   `updated_at` writes `src/models/<name>.rs` with a `before_save` that sets
   `updated_at` to `chrono::Utc::now()` on an update that left it unchanged
   (loco-rs 1.4.0 `src/db/entities.rs`). The check rejects that line, and
   ADR 0011 section 2 keeps some updates from changing `updated_at`, so
   delete the fallback and let `before_save` return `Ok(self)`: the write
   path sets the audit columns (ADR 0011 sections 2 and 7), from
   PostgreSQL's clock (step 6). The `Local::now()` examples of the vendored
   Loco skill (`doctrine.md`, `recipes/model-and-migration.md`) do not apply
   here.
6. **Stored instants come from PostgreSQL's clock.** The audit columns
   (`created_at`, `updated_at`, `deleted_at`) and the instants of revisions
   and activity entries are set by the database, never from the app clock:
   the `CURRENT_TIMESTAMP` column defaults on insert, and
   `Expr::current_timestamp()` in an UPDATE (research: DECISIONS R15, D90).
   An account's `last_login_at` follows the same rule, a reading that
   extends D90 to that column so that it equals the `occurred_at` of the
   account's newest `login` entry (`users::ActiveModel::record_sign_in`
   writes `GREATEST(last_login_at, CURRENT_TIMESTAMP)` and says why).
   Both give the start of the transaction, so every row that one save
   writes carries the same instant, and model write methods take no "now"
   for them (ADR 0011 section 7's `update(txn, actor, changes)`). The app
   clock still decides the rules that compare with "now" (today's date,
   expiry, throttle windows). A test of a stored instant compares it with
   PostgreSQL's own `now()` in the same transaction, or with two
   `clock_timestamp()` readings around the call, never with the
   `TestClock`. That reads the database's clock, not the test process's, so
   step 4's list of wall-clock reads stays complete. The one exception is the
   importer, which keeps the legacy `created_at` and `updated_at` of imported
   rows and writes them explicitly (ADR 0011 section 2, recipe 4).

---

## 8. Record an activity entry

Every data change, sign-in or account event and media operation writes one
entry to the append-only `activity_log` (ADR 0011 section 5); a save that
also takes an action of its own (publishing a post, changing an account's
roles, extra grants or state) writes the action's entry beside the save's
(step 1, `revision_id`). The pure parts
are in `src/domain/activity.rs` (`Actor`, `Action`, `check_entry`,
`changed_field_names`); the model is `src/models/activity_log.rs`.

1. **Build the entry** from `Entry::new(Action::...)` with struct-update
   syntax, setting only what the action has (the example on
   `models::activity_log::Entry`):
   - `entity`: `EntityRef::record("<table>", id)`, or
     `EntityRef::table("<table>")` for an entry about a whole table (the
     importer writes one `import` entry per table per run, with counts, and
     `seed_release1` one for each of its three tables);
   - `revision_id`: the revision the action wrote, if any; it needs a
     record. A create, update or revert gets its entry from
     `models::revisions::record_save`, which sets the record and the
     revision for it (recipe 2 step 3), so an entry is built by hand only
     for an action that writes no revision, such as a delete or a restore.
     A save that also takes a named action of ADR 0011 section 5 keeps its
     own entry and writes the action's entry beside it, after it, about the
     same revision and with the same request id: never in its place, so
     that the log's filter by the action finds every one of them and its
     filter by `update` every change ("Yes, two entries", research:
     DECISIONS R49 (D210)). So far a post's save that changes `published`
     adds a `publish` or `unpublish` entry (`record_save` in
     `src/models/posts.rs`), and an account's edit that changes its roles
     or extra grants adds a `roles_changed` or `grants_changed` entry, or
     both (`users::ActiveModel::edit`). An account's deactivation or
     activation is a save too, since `active` is content (a snapshot holds
     it, and section 4 does not list it among the account events): its
     revision and `update` entry come from `revisions::record_save`, and
     `user_deactivated` or `user_activated` beside them
     (`users::Model::set_active`). No save writes its revision with
     `revisions::append`, which writes no entry (recipe 2 step 3). A new
     action of this kind does the same;
   - `label`: the display label of a content record (its title or name), so
     the log stays readable after a purge. Only with an `entity`, and never
     on a sign-in or account entry or for `users`, `authors` or
     `colleagues`, which are people: their entries keep only the id. A media
     operation has no label: its paths go in `details`, and the trash reads
     a deleted file's former path from there. The table's CHECKs refuse
     the same (ADR 0011 section 5), because a label can never be removed;
   - `details`: a JSON object, never the changed values but for the one
     exception below. For an update,
     `changed_fields_details(&changed_field_names(&before, &after))` over
     the revision snapshots before and after (`{"changed_fields": [...]}`);
     for a media operation, `media_details` with the old and new path and the
     size (`None` for a folder); for a batch, the counts; for the `reorder`
     entry of a menu item's move to another parent, `menu::move_entry_details`
     with the ids of the old and the new parent, `null` for the top level
     (`{"old_parent_id", "new_parent_id"}`; ADR 0090 §2 amends ADR 0011 §5
     for it), and none for a move among the siblings. The admin API sends
     none of `details` but a media entry's paths and, for that one
     `reorder` entry, the two parents with their names (`parent_change`,
     ADR 0098): a detail that the admin must show is a member of its own on
     `dtos::admin::history`'s types, never the whole object;
   - `request_id`: the controller takes it from Loco's `LocoRequestId`
     request extension, so the entries of one request group together;
     `None` in tasks, jobs and the importer. It is always a UUID v4 that
     Loco made: Loco would keep a client's `x-request-id` header as the id
     (loco-rs 1.4.0 `src/controller/middleware/request_id.rs`), so
     `App::after_routes` drops that header from every request before Loco's
     middlewares run (`src/controllers/request_id.rs`; research: DECISIONS
     R23 (D119)), and no entry holds text a caller chose, signed in or not.
     The same id is in the request's log lines and the response's
     `x-request-id` header. Do not read the header yourself;
   - `ip`: only for sign-in and account events, the address that Loco's
     `remote_ip` middleware resolved (ADR 0023 §2), canonical (an IPv4
     address in its IPv6 form becomes the IPv4 address) and always in full;
     `None` where the configuration leaves the middleware off. The activity
     log of all records shows it to the holders of `view logs`; a record's
     own history, which asks for less, never sends it (research: DECISIONS
     R46 (D200)).

   An admin handler gets the request id and the address from the extractor
   `controllers::admin::client_context::ClientContext`, whose inner
   `activity_log::RequestContext` it passes down to the model method that
   writes the entry, as `users::ActiveModel::record_sign_in`, `log_out` and
   `users::record_failed_sign_in` do. A sign-in or account entry is about
   the account: `entity` is `EntityRef::record("users", id)`. Its actor is
   the account that acted (`Actor::User(id)`), which is how the
   anonymisation finds the entries whose `ip` it clears (`actor_id = <id>`,
   ADR 0011 section 6). The exceptions so far are `login_failed` and
   `account_locked`: their caller has not signed in, so they are written by
   `Actor::System`, and the anonymisation finds them by their record
   (section 6, "`login_failed` entries for the account", to which ADR 0050
   adds `account_locked`), so a failed attempt is never put on the
   account's owner.
   A wrong current password inside a session writes them the same way, for
   another reason: its caller has a session, but whoever guesses the password
   with one is not known to be the account's owner. This is the rule for the
   own password change, the own e-mail change and turning two-factor sign-in
   on (ADR 0069) and off: "Keep it: the same entries as a failed sign-in,
   with the system as the actor", the maintainer's answer of 2026-12-08
   (research: DECISIONS R43 (D192)). Such a handler records the failure with
   `users::record_failed_sign_in`, like a sign-in.
   Every other account entry, including one written before a full sign-in
   (`password_changed` by a reset link, `recovery_code_used` at the
   two-factor step), takes the account as its actor unless its own slice
   decides otherwise and amends section 6 to match.
2. **Record it on the change's transaction**:
   `activity_log::record(&txn, actor, entry)`, with the actor passed down
   from the controller (`Actor::User(session.user.id)`, the account of the
   handler's `AdminSession`, recipe 1 step 7), or `Actor::System` in tasks
   and queue jobs and `Actor::Import` in the importer (ADR 0011 section 2). A
   failed insert then rolls the change back, and a rolled-back change leaves
   no entry. A change on the media volume cannot join a transaction: it comes
   first, with a guard that undoes it when dropped, and then
   `media_library::commit_entry` writes the entry and lets the change stay.
   Until then the guard holds open the entry that its change made: an entry
   that it renames from before the rename, for example with
   `media_library::pin_entry` (`O_PATH`, as an upload, a rename or move and
   a step of the media trash do), or a folder that it creates as the folder
   it opened right after `mkdirat` (as a new folder does). Its undo acts only
   on an entry that `media_library::holds_entry_at` finds to be that one, by
   device and inode number; never keep an inode number alone for it, because
   ext4 and xfs give a freed number to the next new file at once.
   Otherwise only an entry that records no data change (a failed sign-in)
   goes on a transaction of its own, so it survives the request's rollback:
   its model function takes the pool, `&DatabaseConnection`, never a
   transaction (`users::record_failed_sign_in(&ctx.db, ...)`), so it cannot
   be put on the request's transaction by mistake. That transaction also
   counts the failure on the sign-in throttle (`models::login_throttle`,
   ADR 0023 section 3), per e-mail address and per client address, an IPv6
   client by its /64 network (`domain::throttle::client_network`, ADR 0050
   section 3), and it runs the same statements for an address
   without an account, whose entry it rolls back to a savepoint, so the time
   of the answer does not tell the two apart (research: DECISIONS R32
   (D150)); the `account_locked` entry of a failure that locks the account
   (ADR 0050) has a savepoint of its own, and an entry that a later slice
   adds to a failure follows the same pattern. An account in the trash
   counts as no account here (D149). A refused entry of a failed sign-in never
   changes its answer: it is logged, and the answer is the same `401` as for
   an unknown address. A failure that cannot be counted answers `500`, for
   every address and for a right password too. The handler passes what the
   function returned to `login_metrics(&ctx)?.failure(...)` (`AGENTS.md`,
   "Metrics").
   `record` refuses an entry that breaks a rule of `check_entry` before it
   writes anything. Leave `occurred_at` alone: it comes from PostgreSQL's
   clock (recipe 7 step 6).
3. **Never update or delete an entry.** The table's triggers refuse every
   `DELETE` and `TRUNCATE` (so `App::truncate` never covers the table), and
   every `UPDATE` but one: inside a transaction that called
   `activity_log::with_permanent_delete_flag(&txn)`, an UPDATE that only
   sets `ip` to NULL. Only the anonymisation of a user issues it, for that
   user's own sign-in and account entries (ADR 0011 section 6). The
   `revisions` table reads the same flag: it refuses every `UPDATE` and
   `TRUNCATE`, and a `DELETE` outside a permanent-delete transaction, so a
   purge (and the anonymisation, for the account record's revisions) sets
   it, writes the record, and then deletes the revisions with
   `models::revisions::delete_for_record`, which locks the record's row
   first (recipe 2 step 7). Set
   the flag on the outermost transaction of the permanent delete, never on a
   nested one: a nested transaction is a savepoint, and committing it keeps
   a `SET LOCAL` until the outer transaction ends (only rolling it back
   undoes the flag), so the work after it would run with the flag too.
4. **A new action** needs an ADR that adds it to ADR 0011 section 5 first.
   Then, in one PR: a row in the `actions!` table of `src/domain/activity.rs`
   (in its group; `Action::ALL` follows), the decision in `counts_as_edit` of
   `src/domain/dashboard.rs` whether it is an edit that the dashboard counts
   (its `match` does not compile without it), a migration that drops and re-adds
   the `activity_log_action_known` CHECK with the whole list (ADR 0009's
   rule for string codes), and the schema snapshot. A new account action
   also drops and re-adds `activity_log_ip_account_only` and
   `activity_log_label_content_only` with the whole list of account
   actions, as `m20261208_000100_activity_account_locked` does; any other
   action replaces only the first CHECK, as
   `m20261208_060400_activity_media_folder_create` does.
   `tests/models/activity_log.rs` fails while the CHECKs and `Action::ALL`
   differ.
5. **Tests**: model tests assert the entries each operation writes (action,
   actor, entity, label, the changed field names) and that a failed entry
   rolls the change back. Compare `occurred_at` with the database's clock,
   as recipe 7 step 6 says.

---

## 9. Add a queue worker

Out-of-request work runs on Loco's Postgres queue inside the web process,
never with `tokio::spawn` (ADR 0016 §3). A recurring job is enqueued by a
task that a CronJob runs (recipe 6), because CronJob pods never mount the
uploads volume (ADR 0015 §3). `AGENTS.md`, "Queue workers", has the rules
this recipe follows.

1. **Generate** it with `cargo loco generate worker <name>`: it writes
   `src/workers/<name>.rs` with `Worker`, `WorkerArgs` and `class_name()`
   (the job's name in `jobs dump` and `jobs retry`), and registers it in
   `App::connect_workers`. Rewrite the generated test,
   `tests/workers/<name>.rs`, on `tests/support::with_app` (recipe 1 step
   11); `config/test.yaml` runs jobs inline (`ForegroundBlocking`), so
   `perform_later` returns the job's own outcome.
   `config/development.yaml` queues jobs (`BackgroundQueue`), and a plain
   `cargo loco start` runs none of them: start the server locally with
   `cargo loco start --server-and-worker`, as the image does, to see the
   job run (`AGENTS.md`, "Queue workers").
2. **Arguments**: ids and small values only, never file contents
   (ADR 0016 §3). Do not refuse unknown members of `WorkerArgs`
   (`deny_unknown_fields`): Loco 1.4.0 merges a failed job's error into its
   stored data as an `error` member, and `jobs retry` runs the job with that
   data. Check the arguments at the start of `perform`, before any work,
   with a pure rule in `src/domain/` where there is one.
3. **Handles**: what the job needs besides `ctx.db` (settings, a registry)
   comes from a struct that `App::after_context` stores in the shared
   store, as `OwnedFiles` and `MediaUploads` do, so a test can replace it
   with a volume and registrations of its own. The work itself lives on a
   model or a model module without an entity, which takes the connection
   and the handles as arguments (ADR 0008 rules 2 and 3); blocking
   file-system calls go through `tokio::task::spawn_blocking`, which the
   job awaits.
4. **Idempotent**: two runs give the result of one; a test runs the job
   twice on the same input and checks that the second changes nothing and
   does not fail (ADR 0016, "What must be true").
5. **Outcome**: a job that works on a row records its outcome there
   (ADR 0016 §3), and a reconciliation task re-enqueues the rows still
   marked as not done. A job that measures something (`ScanMediaStorage`)
   writes its result, and on a failure only that it failed, so that the last
   good result stays. A job whose work is files (`DeleteOwnedFiles`,
   `PurgeMediaTrash`, `GenerateSitemap`) has no row to mark: its outcome is the
   state of the files, a failure leaves only orphans that nothing refers to
   (ADR 0011 §6) or, for `GenerateSitemap`, the last whole sitemap, which may
   be out of date, and its recovery is an operator's `jobs retry` once the
   cause is fixed (`AGENTS.md`, "Queue workers"). The owned files of a job
   that was never enqueued, of an upload dropped after its rename, and the
   legacy files that no backend1 row names have no failed job to retry: the
   `orphan_sweep` task finds them (two guards:
   no folder before the `import` entry of each of its owner tables, and no
   file younger than `domain::orphan_sweep::MIN_AGE`) and queues
   `DeleteOwnedFiles` for them, whose reference check decides what it
   removes (research: DECISIONS R31 (D141), R65 (D298)). Either way a failure
   returns an error, and never loops with `sleep` or retries by itself.
   The worker leaves the `max_retries()` of the vendored Loco skill at its
   default, 0: adopting Loco's retries is a PR of its own (ADR 0016,
   Consequences).
   Let the job try all of its items before it fails, and name each failed
   item in the error, which Loco stores on the failed job.
6. **Enqueue after the commit**: a job that follows a database change is
   enqueued only once that change has committed, so it never acts on a
   change that rolls back. `commit_then_enqueue` in
   `src/workers/delete_owned_files.rs` is the pattern: it takes the
   transaction by value, commits, then enqueues with `perform_all_later`
   (one round trip for several jobs), and after the commit it logs a
   failed enqueue rather than fail the request whose change stands.
   A write of a post or a page that can change the sitemap has one too (ADR
   0019 §4): it ends with `workers::generate_sitemap::commit_then_enqueue(ctx,
   txn, effect)`, where `effect` is `domain::sitemap::SitemapEffect::of_post`
   or `of_page` of the `sitemap_entry()` of the row before and after the
   write. `tests/architecture/sitemap_writes.rs` fails for a function that
   writes one of the two tables and is not on its list: add it there with its
   decision, and to the table of public-api.md §3. A write that can never
   change the file (a purge, a new preview token, the import, the seeds) is
   listed there with the reason, and keeps the commit that it has.
   A job that does the same work whoever asks for it is queued with
   `perform_later_unique` under one key (`generate_sitemap::enqueue`), so a
   burst leaves one job waiting. That is safe only for a job without
   arguments that reads its input when it starts, and only after the commit:
   Loco counts a waiting job as a duplicate and a running one not.
7. **Tests** in `tests/workers/<name>.rs`: the work and its idempotence,
   each refusal of the arguments, each failure (it returns an error, and
   the other items were still done), the order around the commit (a commit
   that fails enqueues nothing), and, with a `PgQueue` on the test's pool
   in `BackgroundQueue` mode, the job as the queue stores it
   (`tests/support::queued`: `queued_context` and `queued_jobs`).

---

## 10. Add an admin API route

Every `/api/admin` route is one entry of the admin route table,
`table()` in `src/controllers/admin/routes.rs`, with the requirement an
account must meet to call it (ADR 0007 sections 4-5, "Deny by default").
`App::routes` mounts the admin API from that table only. A route that
`App::routes` mounts outside the table fails `tests/requests/admin_routes.rs`,
and one built in another hook (`before_routes`, `after_routes`, `serve`, an
initializer) fails `tests/architecture/admin_mounts.rs`, which reads the
source for a path under `/api/admin` and for the table's router builders
outside the table; its documentation lists what a text check cannot see.

1. **Write the handler** in `src/controllers/admin/<name>.rs` (recipe 1
   step 7). It never logs a value of the query, which can be what a person
   searched for: `controllers::logger` shows the log the path of every
   `/api/admin` route with `redacted` as its query (ADR 0141), and a new route
   needs nothing for that. It takes `AdminSession` when it needs the account,
   and never checks a permission itself: the table's guard has done that
   before the handler runs. There are two exceptions. The dashboard's handler
   (`controllers/admin/dashboard.rs`), whose route every signed-in account
   may call, asks `domain::dashboard::Section` which sections of its one
   answer the account may see, and neither reads nor names the others (ADR
   0019 §6). The other is a handler whose one request writes
   records of another resource than its route's: it also asks
   `domain::authz::allows` with `session.grants`, against that resource's
   row of the access table, for each action that its writes take, before
   the database is asked, and answers `403 forbidden` when one is refused,
   as the week save (`controllers/admin/canteen_weeks.rs`) asks the
   `canteen_days` row for the `create`, `edit` or `delete` of each day
   (ADR 0007 §4: "each day is checked"). A property of the access table
   then holds the route's own rule to imply those actions, so that an
   account that the guard lets in is never refused one
   (`the_week_save_writes_only_days_that_its_account_may_write` in
   `src/domain/authz.rs`). A handler that checks or sets a password (or a
   recovery code, ADR 0006 section 6) takes the permits with
   `controllers::admin::password_hashing(&ctx)` and passes them to its model,
   which hashes inside `PasswordHashing::run_with`
   (`src/models/password_hashing.rs`), with the hasher that it gives and no
   other: one `run_with` for everything the answer hashes, dummy hashes
   included, with no database connection or transaction held across it, and
   after the throttle check
   (`login_throttle::throttle_check`), whose refusal is answered with
   `too_many_attempts_response`. What the `run_with` hashes beside a
   password (new recovery codes, a typed recovery code's comparison) is
   hashed for a wrong password too: a refusal after the hashing, `429` when
   others locked the address meanwhile or `503`, is the same for both, so its
   time must not tell that the password was right (ADR 0023 §3; research:
   DECISIONS R39 (D171)). A model test holds each such path to it with
   `tests/support/hashing_cost.rs`: `counted_hashing()` gives permits whose
   hasher makes the real hashes and counts them with their parameters, and
   the test compares the count of each path, a right password's and every
   failure's, with `password_check_and(n)`, one password check (one bcrypt
   and one Argon2id hash) and the `n` hashes beside it. Never compare the
   time of two paths: a busy machine changes it by more than a hash.
   The handler's two steps in the database, the throttle check with the
   lookup before the hashing and the record of the outcome after it, each
   run inside `SignInConnections::step`
   (`src/models/sign_in_connections.rs`; `Attempt::step` in
   `controllers/admin/auth.rs` does it and answers the refusals): one `step`
   for everything the answer records, and no hashing in it. Such a step runs
   on after a disconnect, which ADR 0057 allows a sign-in and an own password
   change, ADR 0060 an own e-mail address change
   (`controllers/admin/account.rs`), ADR 0065 every check of the current
   password on the own account page, such as turning two-factor sign-in on
   (ADR 0069) and off and new recovery codes
   (`controllers/admin/two_factor.rs`), ADR 0066 the use
   of a one-time reset link (`controllers/admin/credentials.rs`; research:
   DECISIONS R50 (D219)), ADR 0067 the sign-in's TOTP step, which checks
   a code of the app, or a recovery code in its place, not a password, and
   completes a password sign-in
   (`controllers/admin/totp_step.rs`; research: DECISIONS R51 (D229)),
   whose steps for a recovery code ADR 0074 records (the comparison between
   the throttle check and the code's step; research: DECISIONS R54 (D242,
   D243)), and
   ADR 0072 the check of the TOTP code that a script's sign-in
   (`/auth/token`) sends with its password (ADR 0006 §3). That code is
   checked inside the step that records the script's sign-in, which runs to
   its end like every step of a password sign-in, so a right code still
   signs in and a wrong code that was checked is still counted; the check
   adds no step of its own (`Attempt::check_script_code` in
   `controllers/admin/auth.rs`; research: DECISIONS R54 (D239)). The
   steps of any other check of a password or a code may run on only once an
   ADR names that check, with the maintainer's answer. `Busy` and
   `NoConnection` are answered with `server_busy_response` and count as no
   failure.
   A handler that sets a password without checking one, the issue of a
   temporary password (`controllers/admin/credentials.rs`), has neither the
   throttle check nor those steps: it hashes with no transaction open, then
   asks again, on the transaction that stores the hash, what it asked
   before the hash, so that a change made meanwhile is judged too. On that
   transaction it also ends the lock on the account's e-mail address with
   `login_throttle::end_lock`, which never waits for the counter's row, as
   the use of a reset link does (ADR 0066 §3, ADR 0070 §3).
   `tests/architecture/password_hashing.rs` fails on a hash outside `run`,
   and on a new blocking helper in `src/models/users.rs` that hashes until its
   `HASHING_FUNCTIONS` names it.
2. **Add the entry** to `table()`:
   `AdminRoute::get(path, requirement, handler)` (or `post`, `put`,
   `patch`, `delete`), with the path below `/api/admin` (`/labels/{id}`)
   and the requirement from ADR 0007 section 4's table:
   - `Requirement::Permission(Permission::EditLabels)`: the resource's
     permission, for its list, read, create, update, delete and restore
     alike; a record's history uses the list permission;
   - `Requirement::AdminRole`: what only the `admin` role may do
     (permanent delete, figures about individual people, ADR 0007 section
     2); never a permission;
   - `Requirement::AnyActiveUser`: the account's own screens („Fiókom”), and
     the dashboard, whose sections ask for their own permissions, or for the
     `admin` role (step 1);
   - `Requirement::Public`: only the sign-in steps of ADR 0006, which issue
     a session, and the use of a one-time reset link (section 5), by someone
     who cannot sign in. A new one goes into `PUBLIC_ROUTES` of
     `tests/requests/admin_routes.rs` in the same PR, with its ADR.
   An ADR 0007 section 4 row that reads "or" (the labels and authors
   pickers that `edit posts` may read, the page picker of `edit menu`)
   is `Requirement::AnyPermission(&[...])`: the account needs one of the
   listed permissions, and an empty list lets nobody in. The labels'
   reads use it first (`controllers::admin::labels::READ`). Only routes
   take it: the access row of step 6 asks for the resource's own
   permission alone (research: DECISIONS R35 (D153)). A route that needs
   several permissions at once is `Requirement::AllPermissions(&[...])`, and
   an empty list lets nobody in there either
   (`controllers::admin::editor_images::POST_IMAGES`). Then chain what the
   route needs:
   - `.upload()` for a route that receives a file (128 MiB instead of the
     JSON routes' 4 MiB, ADR 0015 section 6);
   - `.accepting::<AdminOrPasswordChange>()` only for the three routes
     ADR 0006 section 4 opens to a `password_change` session, whose
     handlers take `AdminSession<AdminOrPasswordChange>`; such a route goes
     into `PASSWORD_CHANGE_ROUTES` of the same test.
   A record-level rule (a published post, the user guards of ADR 0007
   section 6, ADR 0062 and ADR 0071) is not a route requirement: the handler checks it after
   loading the record, with a function of `src/domain/authz.rs`, and
   answers its own `403` code. A rule that compares one account's rights
   with another's asks `AccountGrants::holds_every_permission_of`, as
   `check_credential_issue` and `check_unlock` do, and never copies the
   comparison; its admin mirror asks `holdsEveryPermissionOf` of
   `admin/src/auth/access.ts`, and its question carries the account's
   `roles` and `extra_permissions`. A rule about what a save may change compares
   the submitted values with those of the locked row, as `check_post_save`
   does for the posts, and is asked before the model's own refusals.
   A credential that an account issues for another one names its issuer
   (`password_reset_tokens.issued_by`, `users.temp_password_issued_by`,
   NULL for the system's), and its use asks the issue's rule again on the
   account's locked row, with the grants and the states of both accounts
   then (`credential_still_stands`, ADR 0062 §2, ADR 0070 §2): the
   redemption of a reset link and the password step of a sign-in with a
   temporary password, which a refusal turns into a wrong password. A new
   kind of credential does the same.
   A change that can take an active admin away
   (its role, its state, its record) also asks
   `users::Model::is_last_admin`, after it has locked every account that it
   changes.
3. **What the guard answers.** First, for every requirement, `Public`
   included: a write (`POST`, `PUT`, `PATCH`, `DELETE`) that carries the
   session cookie or the two-factor cookie without exactly one `Origin`
   header equal to the admin origin (`settings.admin_auth.origin`), a
   missing header included, `403 origin_mismatch`, before anything is read
   (`controllers::admin::origin`, ADR 0006 §3 as amended by ADR 0044). A
   Bearer request without a credential cookie is not checked. Then, for
   every requirement but `Public`: no valid session, or a scope the route
   does not accept, `401 unauthorized`; then an account that does not meet
   the requirement, `403 forbidden`, before the handler reads its body. A
   list the account may not see is therefore a `403`, never `[]`. Every
   answer carries `Cache-Control: no-store`. A full `admin` session in the
   session cookie with less than 3,600 s left gets a renewed cookie on
   whatever the guard answers after it opened the session, the handler's
   answer or the `403 forbidden` (the passive refresh, ADR 0006 §1),
   unless the handler set the session cookie itself; a new route gets it
   without further work, and so does a handler's own record-level `403`
   (step 2). The maintainer kept this as built on 2026-11-15: "Keep as
   built: every guarded answer, the 403 included" (research: DECISIONS
   R35 (D156)). A write route needs nothing of its own for the `Origin`
   check: the table is the only way to mount one, and
   `tests/requests/admin_origin.rs` walks every write route of it.
4. **Test** the route in `tests/requests/<name>.rs`: its `401` without a
   session, its `403` for an account that lacks the requirement (an
   account with one role or one extra grant, `tests/support/admin_probe.rs`
   gives them), and its answers for one that meets it. A test request that
   writes with the session cookie also sends `Origin: ADMIN_ORIGIN`
   (`tests/support`, the test configuration's admin origin), as the admin
   UI does; without it the guard answers `403 origin_mismatch` first. A
   test of what a script may do signs in at `POST /api/admin/auth/token`
   instead and sends the token it answers as a Bearer header, without
   `Origin` and without a cookie, as a script does (ADR 0044 §2;
   `tests/requests/auth_token.rs`). The
   table's own test (`tests/requests/admin_routes.rs`) then sees the route,
   and so does every other check that walks the table. Among them is the
   role matrix (`tests/requests/authz_matrix.rs`, with the harness
   `tests/support/authz_matrix.rs`): it calls the route as each role, no
   role, each single grant and each all-but-one set, with a full session,
   no body, an absent id in every path parameter and, on a write, the
   admin origin (`ADMIN_ORIGIN`, ADR 0006 §3, ADR 0044), and
   fails where the answer differs from the requirement: `403` with the
   `forbidden` code for an account that lacks it, anything else for one
   that meets it, except a `5xx` and, on a route that needs a session, a
   `401` (a `Public` route's `401` is its handler's own). So a handler
   never answers `forbidden` itself (a record-level rule has its own code,
   step 2). A request without a body or for an absent record may change
   only the calling account's own data in the test database, such as the
   logout, which ends the account's sessions (the harness signs a fresh
   token after every request a handler may have answered); never another
   record, and nothing outside the database. Every write route under
   `/api/admin/users` must also refuse the account that holds every
   permission but `edit users` (ADR 0007 §5); a slice that mounts a user,
   role or extra-grant write anywhere else extends `is_user_editor_write`
   of the harness to that route in the same PR, with a probe test. The own
   account's save (`PUT /account`) and its two-factor steps
   (`/account/totp/*`) are no such writes: they reach only the caller's own
   name, address and two-factor sign-in. The
   global trash's restore is the exception: it refuses each record inside a
   `200`, which the trash helper checks as an account with every permission
   but the resource's own (recipe 13 step 5). A resource's own bulk delete
   and restore are no exception: the guard asks for the resource's
   permission. The matrix compares each answer with the route's declaration
   only: the record-level rules, and whether the declared requirement is the
   one ADR 0007 §4 names, are this step's request tests and step 6's access-row
   tests. A layer added in front of the guard that reads more than the
   session and the origin adds what it needs to the harness's one request
   builder (`send`), so the matrix still reaches the guard.
5. **The admin** gets the refusal as an envelope: a data-provider handler
   rejects a refused answer with `refusalError` of
   `admin/src/api/error-envelope.ts`, so ra-core's notification shows the
   Hungarian `errors.<code>` message, and a `403` keeps the user signed in
   (`checkError` signs out on `401` only) and makes the auth provider read
   `/auth/me` again, so the sidebar and the screens follow a role change
   (ADR 0007 §7). The screens show only the buttons the account may use:
   the create, edit and bulk-delete buttons are the wrappers of
   `admin/src/auth/access-buttons.tsx` (`CanAccessCreateButton` and the
   rest; the restore and purge buttons go inside `CanAccessRestoreButton`
   and `CanAccessPurgeButton`), never the kit's own, which the lint rule
   `local/no-ungated-buttons` refuses. The delete button is
   `MoveToTrashButton`, and for selected rows `DeleteSelectedButton`
   (recipe 13 step 7), never `CanAccessDeleteButton` or
   `CanAccessBulkDeleteButton`, which delete without asking and are only for
   the kit's own pages.
6. **The access row.** A route of an ra-core resource (the resource's
   list, record, write, trash and history routes) also gives the resource
   its row in `RESOURCE_ACCESS` of `src/domain/authz.rs` (ADR 0007 §4, §7),
   in the PR that mounts the first of them: a `ResourceAccess` with the
   ra-core resource name and one `ActionRule` per action the admin offers
   (`list`, `show`, `create`, `edit`, `delete`, `publish`, `restore`,
   `purge`, `history`), each with the requirements its routes carry in the
   table (all of them; `publish` reads "edit posts and publish posts").
   **The ra-core resource name of an entity is its `ENTITY_TYPE`**, the
   table's name (ADR 0011 section 4), whatever the path of its routes:
   `/menu-items` serves `menu_items`, and `canteen_days` and
   `site_settings` are named the same way in the access row, `.serving`,
   `TrashedType::resource`, `handlers.ts`, `<Resource name>` and `hu.ts`.
   The activity log and the global trash find a record's pages and labels
   by that name, and their type filters send it. The module's tests refuse
   a name with a hyphen, and `assert_trash_routes` looks the row up by the
   `ENTITY_TYPE`. A row asks only for the resource's own permission, also
   where ADR 0007 section 4 reads "or" (the labels and authors that `edit
   posts` may read for the post form's pickers, the pages that `edit menu` may
   read): the other permission goes on the routes the picker calls, whose
   `AnyPermission` of step 2 lets it in, never into the row, so every rule
   stays a list that needs all of its requirements. Asked whether such a
   row asks only for the resource's own permission or carries the "or"
   too, so that an account that holds only the picker's permission also
   sees the list screen and is offered the resource's `history`, the
   maintainer answered "The row asks for the resource's own permission;
   the "or" stays on the routes" on 2026-11-15 (research: DECISIONS R35
   (D153)). The labels' row is the first such row: an account with
   `edit posts` alone still gets the post form's picker (ra-core's
   reference inputs never ask `canAccess`), but not the „Címkék” sidebar
   entry, the labels list (its address opens the access-denied page) or
   the labels' `history`, which asks for what `list` asks for, as its
   routes do: no picker calls them. The module's
   tests refuse a row that names a resource twice, lists an action twice
   or without a requirement, makes an action public, lets anything but the
   `admin` role purge, or gives `history` other requirements than `list`.
   Mark each route the admin calls for an action with
   `.serving("labels", &[AccessAction::List])` (one call per resource the
   route serves): the route table's tests (`routes.rs`) fail when an
   action of a row has no route that serves it, when a route serves an
   action that no row offers, and when a row offers an action to an
   account that a route serving it refuses (they try every set of roles
   with up to two extra grants, and each rule's weakest account), so the
   sidebar never shows an entry that answers `403`. A write that serves no
   resource, or a row that offers a write and is no record type of ADR 0011
   §1, gets its reason in the registry of the record types, or
   `every_type_table_and_public_endpoint_has_its_line` fails (recipe 2 step
   10: `OTHER_WRITES`, `OTHER_RESOURCES`). A route may let in
   more accounts than its row, never fewer. `/auth/me` then sends the
   row's actions in each account's access map (`session_access_map`: none
   to a `password_change` session), and the admin's
   `authProvider.canAccess` answers from it. Add the row's cases to
   `tests/fixtures/authz_cases.json` (one that allows and one that
   refuses at least; `tests/domain/authz_cases.rs` fails without them, and
   tells you the `access` list `/auth/me` sends for each case), and
   update the `access` of the cases on that resource that already exist.
   A record-level rule goes into `src/domain/authz.rs` for the handler,
   into the case table's Rust dispatcher (`record_rule_allows`), into
   `RECORD_RULES` of `admin/src/auth/access.ts`, and into cases with a
   record, which `admin/src/auth/authz-cases.test.ts` requires. A rule about
   a change, not the record alone, reads the change from a member that only
   the question has, as `toggled` of a user.

---

## 11. Add an admin list endpoint and its screen (the list contract)

Every stored admin resource is listed through one contract, which the labels
settled first (parity SHR-02 to SHR-04; ADR 0005, ADR 0020 §3, §4):
ra-core's list screens, its pickers and its `getMany` all call
`GET /api/admin/<resource>` with the same query parameters and get the same
answer. The record of a resource is `GET /api/admin/<resource>/{id}`.

1. **The spec** in the resource's domain module
   (`src/domain/<resource>.rs`): a `domain::list_query::ListSpec` constant,
   as `domain::labels::LIST`. Its `sort_keys` are the allow-list of `sort`:
   one `SortKey` per field a column header may sort, named as the DTO
   serialises the field (ra-core sorts on record fields), with
   `SortKey::text` for a text column (sorted `COLLATE hu_icu`, ADR 0020 §4)
   and `SortKey::plain` for an id, a number or an instant.
   `SortKey::text_without_prefix` is a text column whose order leaves out
   one exact, case-sensitive leading prefix, which `list_page` replaces
   with `regexp_replace` before the collation: the colleagues' names
   without „Dr. ” (`domain::colleagues::NAME_SORT`, which the public list
   shares, parity COL-06, ADR 0020 §4).
   Keep the prefix a constant of the domain module, so that a model test
   can hold PostgreSQL's order to `Collation::sort_text`.
   `SortKey::null_smallest` is for a date or an instant that some rows lack
   (an account's last sign-in, the date of a draft post): NULL sorts before
   every value, not after it as in PostgreSQL's own order, so that „latest
   first” does not open on those rows. It must have a key
   on `id`, which ra-core sorts on when a screen sets none. Give the
   resource's default order (`default_sort`, `default_direction`), and its
   `filters`: `FilterKey::ids("id", "id")` for ra-core's `getMany`, another
   id list on a foreign key, such as `author_id`, for a `getManyReference`,
   `FilterKey::flag` for a boolean column (the posts' `published`), and
   `FilterKey::search(&[...])`, the search box (SHR-04), over the text
   columns that backend1's search box covered, which ADR 0020 §3 and the
   resource's parity row give (the labels: `name`). Never name a column that
   is not text, such as an id or a date: every search would be a `500`. A
   list without text columns (the canteen days), or whose ADR gives it other
   filters and no search (the activity log, ADR 0011 §8), declares no search.
   A unit test asserts `LIST.problems()` is empty, and the spec's own tests
   pin the default order, the sortable fields and the searched columns.
2. **What the contract fixes** (`src/domain/list_query.rs`, never per
   resource): `page` from 1, `perPage` one of 10, 25, 50 and 100 (default 25,
   no "all"), `sort` and `order` (`ASC` or `DESC`) at most once each, every
   other parameter a filter of the spec, and the order `sort`, then `id`
   as the tie-break. The tie-break is `id` descending whatever the sort's
   direction (none after a sort on `id`), as SHR-03 says and as the
   maintainer answered on 2026-11-15 (research: DECISIONS R37 (D157)), so
   ADR 0020 §4 reads `<column> COLLATE hu_icu, id DESC` for admin lists;
   it is `TIE_BREAK`, never a per-resource setting. An id-list filter
   takes at most 100 ids and is paged like any other list, so `getMany`
   and `getManyReference` send `perPage=100` with at most 100 ids per
   request and split a larger set: without `perPage`, the answer
   holds only the first 25 of them, although `total` counts them all. A
   refusal is the first failing check in a fixed order, answered by
   `dtos::admin::list::list_query_error_envelope` as a `422`
   (`invalid_page`, `invalid_per_page`, `invalid_sort`,
   `invalid_order`, `unknown_filter`, `invalid_filter`) whose `field` is the
   parameter. The search term is `q`, at most once: `domain::search_term`
   trims it, an empty one applies no filter, and one over 200 characters or
   with a NUL is a `422` (`search.term_too_long`, `search.invalid_term`).
   It matches a row when one of the searched columns contains it, whatever
   the case and accents, with `%`, `_` and `\` as plain characters. That
   predicate is `models::search`, the only place that writes it: never a
   `LIKE`, an `ILIKE` or a sea-orm `contains` of a resource's own. The term
   reaches no log (ADR 0141; recipe 10 step 1). A spec's
   column is the entity's own, or a joined table's as `<table>.<column>`
   (the posts' `authors.name`), whose to-one join the model's select makes.
   The other kinds, each given once (`domain::users::LIST` has them all but
   `FilterKey::flag`): `FilterKey::role` and `FilterKey::extra_permission`,
   the rows whose column is the id of an account that holds a role or an
   extra grant; `FilterKey::is_null`, which takes only `true`;
   `FilterKey::before_day`, an instant before a day's start in Budapest; and
   `FilterKey::flag`, a boolean column, which takes `true` or `false`.
   `FilterKey::trash()` is the „Lomtár” filter, `trashed=true` (recipe 13
   step 6). The activity log (`domain::history::LOG`) has the rest:
   `FilterKey::from_day` and `FilterKey::through_day`, the first and the last
   day of a range, both included; `FilterKey::type_name`, a type of record by
   its table's name; `FilterKey::action`; and `FilterKey::actor`, an account's
   id, `system` or `import`. Another kind of filter is a `FilterKind` variant
   with its checks and tests there, a `FilterValue` variant, and its SQL in
   `models::list_page::condition`.
3. **The model** (`src/models/<resource>.rs`): `Model::find_live()`, the
   live-row helper (recipe 2 step 4), and `Model::list_live_page(db, &query)`,
   which hands it to `models::list_page::fetch`: that applies the filters,
   the order and the window, and reads the page and the total in one
   read-only `REPEATABLE READ` snapshot, so it takes the pool, not a
   transaction. A list that joins, or leaves out a long column, gives
   `models::list_page::fetch_rows` a select of its row type's columns
   (`PostRow`). `find_live_by_id` reads the record. The spec's columns are
   resolved by name on the entity; a name it lacks is a `500`, which the
   model tests catch. A type-ahead with an endpoint of its own reads its rows
   with `models::search::type_ahead`, which returns at most 20 (ADR 0020
   §3), or with `type_ahead_rows` when its rows carry more than the
   entity's columns (the dish picker's usage counts, `models::dishes`). A
   ra-core picker that searches through this list endpoint asks for
   `perPage=10`, the one page size within that cap.
4. **The handlers** (`src/controllers/admin/<resource>.rs`): the list takes
   axum's `RawQuery`, calls `domain::list_query::parse(&LIST, raw.as_deref())`,
   answers a refusal with `envelope_response(list_query_error_envelope(&e))`
   before any query, and answers
   `ListResponse { data, total }` (`dtos::admin::list`) with the resource's
   DTO as `data`'s rows. The record route takes
   `Result<Path<String>, PathRejection>` and reads the id with
   `domain::v1_params::id` (digits, 1 to 2^53 − 1): an id that cannot name a
   row, a missing row and a trashed row all answer `404 not_found`, never
   axum's plain-text `400`. The accounts are the one exception: a trashed
   account still shows its name, marked (ADR 0006 §7), so
   `GET /api/admin/users/{id}` also answers an account in the trash, with its
   `deleted_at` (`users::Model::find_not_anonymised_by_id`), and only an
   anonymised one is a `404`. The list leaves out both; its trash filter
   (recipe 13 step 6) shows a trashed account, never an anonymised one.
5. **The routes** (recipe 10): both with the resource's read requirement
   (`AnyPermission` when ADR 0007 §4 adds a picker), marked
   `.serving("<resource>", &[AccessAction::List])` and
   `&[AccessAction::Show]`, with the access row and its cases.
6. **Tests**: the spec's unit tests; model tests for the live finders, the
   order with the tie-break in both directions, the window and total, and
   each filter, the `id` filter also with more than 25 ids at `perPage=100`
   (`tests/models/labels.rs`, which also pins once that `list_page` reads
   the page and the total in its snapshot); request tests for `401`, `403` (a
   list the account may not see is never `[]`), the picker's permission,
   paging, header sorts, the `id` filter, a search on each searched column,
   each `422` with its `field`, the record's `404`s, and that trashed rows
   never show, but for an account's record, step 4
   (`tests/requests/admin_labels.rs`). `tests/models/search.rs`
   covers the match itself (accents, wildcards, the cap) for every resource.
   A resource whose default order is by a name or title also runs ADR 0020's
   ten-word order test.
7. **The admin** (`admin/src/`): the reads need no request code of their
   own. Register `createListHandlers({ path, parseRow })` of
   `data-provider/list-handlers.ts` under the resource's name in
   `resources/handlers.ts`; its handlers send through the provider's
   `request` with ra-core's `params.signal`, so a `401 unauthorized` waits
   for the in-place sign-in and an unmounted screen's query ends (recipe 1
   step 9). `parseRow` is a reader of one row of the
   resource's binding that copies only the binding's fields and returns
   `undefined` for anything else (`resources/labels/label-handlers.ts`'s
   `parseLabel`): `getList` sends ra-core's paging, sort and filters as the
   query (`data-provider/list-contract.ts`, whose constants
   `tests/domain/list_contract.rs` holds to `domain::list_query`; add the
   resource's spec and its searched columns, if any, to its `LIST_SPECS`),
   `getOne` reads the record route, and `getMany` reads the list's `id`
   filter, 100 ids to a request. A refused answer rejects with
   `refusalError`, so a `403` shows `errors.forbidden`, never an empty list.
   The list screen is a
   `resources/ResourceList.tsx` (25 rows to a page, 10, 25, 50 and 100 on
   offer, no export: the kit's `List` would ask for 10 rows, offer 5 and
   export 1,000, which the contract refuses, and `ResourceList.test.tsx`
   fails on a screen in `src/resources/` that imports it) with the
   resource's default order as its `sort`, and the kit's `DataTable`, one
   `DataTable.Col` per field with its `resources.<name>.fields.<field>`
   label in `hu.ts`; a text column takes `field={TruncatedTextField}`,
   which cuts a long value to 40 characters (SHR-05); give the resource a
   record in `src/test/sample-records.ts`, with which
   `resources/list-cells.test.tsx` checks its cells. A list's search box is
   the kit's `SearchInput` in the list's `filters`, with `SEARCH_PARAM` of
   `list-contract.ts` as its `source` and `alwaysOn` (`LABEL_LIST_FILTERS`).
   The other filters follow
   it without `alwaysOn`, so the filter button adds them
   (`USER_LIST_FILTERS`): the kit's `SelectInput` for a choice, backend3's
   `resources/DateInput.tsx` with its `filter` prop for a day, and for an
   `is_null` filter a badge with `defaultValue`, never a switch, whose "off"
   the server refuses. A filter of one click may stay in view beside the
   search box instead, as a `resources/ToggleFilter.tsx` that is `alwaysOn`,
   a button that says whether it is pressed (the posts' „Piszkozat” and the
   „Lomtár” of recipe 13). A list without a search box whose ADR names its
   filters keeps those in view (`ACTIVITY_LIST_FILTERS`, ADR 0011 §8).
   Until the resource has a show or edit page, the table takes
   `rowClick={false}`; with one, each row also has a link to it, because the
   keyboard cannot reach a row click: a `CanAccessEditButton` as the last
   column for an edit page (`LabelList`), the record's name or title for a
   show page (`PostList`, `UserList`). Until it has a bulk action, it takes
   `bulkActionButtons={false}`. Register it with
   `<Resource>` in `src/App.tsx` (`LabelList` is the first), with its
   `resources.<name>.name` (`"<one> |||| <other>"`) in `hu.ts`, which
   `resources/resource-coverage.test.tsx` checks for every `<Resource>`
   together with its handlers. Test the row reader, the
   screen through `AdminApp` over a `fetch` stub
   (`resources/labels/LabelList.test.tsx`), and in Playwright paging,
   the search, header sorts with the tie-break and, for a name order, the
   Hungarian alphabet against the server (`e2e/labels.spec.ts`); the rows
   it lists come from the seed (`SEED_LABELS` in `src/domain/seed.rs`,
   mirrored in `admin/e2e/seed-labels.ts`, which `tests/seed/mod.rs` checks).

**Fixed lists.** A list whose few rows the code defines, so far the roles and
the permissions (`src/controllers/admin/authz.rs`, parity RBAC-03, RBAC-04),
does not follow the contract: it has no table to sort or filter. Its handler
answers the whole list in the code's order with `ListResponse::whole`, after
`list_query::refuse_parameters`, which answers any query parameter with
`422 unknown_filter`. It has no spec, no `LIST_SPECS` entry and no record
route, and its access row offers `list` only. In the admin its handler is
`createFixedListHandlers`, and its screen a `ResourceList` with
`pagination={false}` and `disableSort` on every column
(`resources/roles/RoleList.tsx`).

The media library (`src/controllers/admin/media_library.rs`) is answered whole
too, one folder at a time: its one parameter, `path`, is read with
`list_query::only_parameter`, and its data-provider handler sorts the rows
(`resources/media/media-handlers.ts`). Its upload, `POST /media/files`, reads
the folder and the conflict choice from the query and the file from the body;
code that stores another file in `uploads/` calls
`models::media_library::upload::{receive_file, store_file}`, with
`OnConflict::KeepBoth` where nobody can be asked, and never writes there
itself. Its trash, `GET /media/trash` (`src/controllers/admin/media_trash.rs`,
ADR 0111), is answered whole as well, after `list_query::refuse_parameters`,
and the admin reads it as the `media` list with the `trash` filter. Code that
takes a file or a folder out of `uploads/` calls
`models::media_library::trash::delete`, which moves it into the media trash
with its `media_delete` entry, and never removes it itself (the 30-day
clean-up does, `models::media_library::trash::clean_up`); the media trash
has no table, so a type with a trash of its own is not the way to add one
(its `MediaTrash` joins `REGISTRY` with `deletes_by_id` false).
A column that holds the path of a library file, as `banners.image` does, joins
the one read of `models::media_library::references`, so that no rename, move,
delete or permanent delete takes the file from under it (ADR 0015 §5;
research: DECISIONS R68 (D314), R70 (D332)). A new table needs all of these:

- a `Keeper` and a `ReferenceTable` that `blocks`, and its rows in `holders`,
  each with its label as the admin shows the record
  (`domain::media_references`, as `banner_label`);
- an `ErrorCode` `media.named_by_<records>` of its own in `in_use_envelope`
  (`src/controllers/admin/media_library.rs`), never another table's, with its
  Hungarian message, `errors.media.named_by_<records>`;
- a `MediaReferenceResource`, with its line in the dialogs' list,
  `media.references.<resource>` (`MediaReferences.tsx`; both messages are in
  `admin/src/i18n/hu.ts`).

A column that only links to files, as `menu_items.link` or
`events.description` does, joins `naming_each` alone, the read behind
`references_of` and `references_of_each`, which the dialogs warn from and no
step asks (ADR 0015 §5; research: DECISIONS R81 (D366)): one call of
`add_linking` with the `EntryFinder` of `domain::media_references` for how the
column holds an address (`Held::Body` for HTML, `Held::Link` for a bare link,
`Held::Text` for plain text), so that its texts are read once however many
entries are asked about, a `ReferenceTable` and a
`MediaReferenceResource` for a new table, and its line in
`media.references.<resource>`. `blocks` is then `false`; a table that is there
for both reasons, as `banners` is, has a text for each (`bannerKey` in
`MediaReferences.tsx`).

The choices of one filter may have a route of their own when the list they
come from asks for another permission: `GET /activity/actors`
(`src/controllers/admin/activity.rs`), the accounts that the activity log
names. It reads the database, and like a fixed list it is answered whole with
`ListResponse::whole`, after `list_query::refuse_parameters`. It belongs to the
screen's resource, as a data-provider method (`getActors`), and has no access
row of its own.

**Whole trees.** A hierarchy that a tree screen shows (ADR 0018 §3.4), so far
the menu items (`GET /menu-items/tree`, `src/controllers/admin/menu_items.rs`,
parity MENU-03), is answered whole too: every live row with its list's item,
read by a model finder in one query in the tree's order (top level first,
then by parent and `position`; `menu_items::Model::live_tree`), as
`ListResponse::whole` after `list_query::refuse_parameters`. The route sits
beside the list's, serves the list's `list` action and needs no access row of
its own. In the admin it is the data-provider method `getTree`
(`createTreeHandlers` of `src/data-provider/tree-handlers.ts`, beside the
resource's list handlers), and the screen is the generic `TreeWithDetails`
of `src/components/tree/`, which nests the rows by `parent_id` itself and
holds the details pane and the new-record buttons; the resource's screen
passes its texts, depth cap, forms and node line (`admin/CLAUDE.md`, "List
screens").

A move of a record among its siblings or to another parent (ADR 0018
§3.3) is `POST /<resource>/{id}/move` with `{parentId, index}`, so far
the menu items' (`menu_items::move_item`, parity MENU-03), served as the
resource's `edit`. The pure plan is generic, in `domain::tree`:
`plan_move` among the siblings, and `plan_tree_move`, which takes the cap
as `max_depth: Option<u8>` and first checks the new parent (`check_new_parent`:
missing, a cycle, over the cap, from `depth`, `height` and
`descendants`) and then plans both lists. Each gives the index clamped to
the list, and each changed position with its two steps, `-(position + 1)`
and then the final value, the new parent set in the second, because a
non-deferrable unique index of the positions would refuse a swap in one
`UPDATE`. The model reads the item's parent first; among the siblings it
locks only the live siblings, `FOR NO KEY UPDATE`, in id order, under
`READ COMMITTED` (ADR 0080 §1, which amends the `SELECT … FOR UPDATE` of
ADR 0018 §3.3): `FOR UPDATE` would deadlock with a create whose foreign key
takes the parent row `FOR KEY SHARE`. It writes the two steps and one
`reorder` entry for the moved item, and no revision; `updated_at`,
`updated_by` and so the version stay as they were, and a move that changes
no position writes nothing (ADR 0080 §2, an exception to ADR 0011 §2 and
§4). To another parent, the move first takes `LOCK TABLE menu_items IN
EXCLUSIVE MODE` and only then reads the whole menu, because the depth rule
reads more than the two lists that it renumbers; it writes the same
history, but its entry's `details` name the old and the new parent,
`{"old_parent_id", "new_parent_id"}`, ids or `null` for the top level
(`domain::menu::move_entry_details`; ADR 0090 §2). A move among the siblings
whose item a move to another parent took meanwhile rolls back to its
savepoint and goes that way (ADR 0090 §1, Q3), and its entry names the
parent that the other move gave the item.
A refused parent is a `422` on `parentId` (`MenuMoveError`:
`field_unavailable_record`, `menu.cycle`, `menu.max_depth`). The answer is
the whole tree as the tree route sends it, read in the same transaction.
The admin's copy of the rules is `src/components/tree/tree-moves.ts`, and
one shared case table, `tests/fixtures/menu_move_cases.json`, with a table
for each plan, runs in both test suites. The data-provider method is
`moveInTree` (`createTreeHandlers`), and `TreeWithDetails` offers „Fel”,
„Le”, „Beljebb” and „Kijjebb” on the selected node, each disabled where the
cap or a cycle rules its move out (`nodeMoves`), which apply the move at once
and then show the server's tree, or roll it back with the Hungarian message
(`src/components/tree/MoveButtons.tsx`). With a mouse, a node is also dragged
by its handle: `src/components/tree/tree-drop.ts` turns the place under the
pointer into a parent and an index, asks the same `planTreeMove`, and the drop
goes the way of the buttons (`admin/CLAUDE.md`, "List screens"). A create
form picks the parent with `TreeParentInput` (`src/components/tree/`), the
whole tree as radio buttons with the nodes at the cap disabled.

A flat list whose order the editors set by hand, so far the partner banners
(`POST /banners/{id}/move` with `{index}`, `src/controllers/admin/banners.rs`,
parity NEW-02), follows the same plan over one list, the live records
(ADR 0082, which reads ADR 0080 for them): the live records hold `0..n-1`
under a partial unique index of the live rows; a create and a restore put a
record last under `LOCK TABLE ... IN SHARE ROW EXCLUSIVE MODE`; a move and a
delete run at `READ COMMITTED` and lock every live record `FOR NO KEY
UPDATE`, in id order, before they read the positions; a delete renumbers
the live records after its own `UPDATE`, so it closes its gap; and a move
writes the two steps of `domain::tree` and one `reorder` entry, no
revision, leaves the audit columns and the version alone, writes nothing
when it changes no position, and answers the moved record. The record's
revision snapshot holds no position. In the admin the data-provider method
is `moveInList` (`createListOrderHandlers` of
`src/data-provider/list-order-handlers.ts`), and the list shows the place
with „Fel” and „Le” in a column of `ListOrderButtons`
(`src/resources/ListOrderButtons.tsx`), only in the list's own order, and
no place for a record of the trash, whose kept place a live record may hold.

**Links to the public website.** An absolute link that an editor copies or
sends is built by a function of `src/domain/public_urls.rs` on
`settings.public_site_url`, never on `media.public_base_url` (the public API's
media URLs) and never in the admin.

---

## 12. Add an admin write endpoint (the write contract)

Every admin create and update reads its body, refuses what it cannot store
and writes the same way, which the labels settled first (parity SHR-09,
SHR-10, SHR-13, SHR-18; ADR 0005, ADR 0009, ADR 0011 §7, ADR 0021 §4):
`POST /api/admin/<resource>` creates, `PUT /api/admin/<resource>/{id}`
updates, and both answer the saved record as the record route sends it.

1. **The field rules** in the resource's domain module
   (`src/domain/<resource>.rs`): a constant per writable field, spelt as the
   request DTO spells it, which is the envelope's `field`
   (`domain::labels::NAME_FIELD`); a constant per limit, from parity.md and
   ADR 0009 (`NAME_MAX_CHARS`); and a checked input type whose fields are
   private and whose only constructor is its `check` function
   (`LabelInput::check`), so a value that reaches the model has passed every
   rule. `check` calls the shared rules of `src/domain/input.rs` in the
   order the form shows the fields, and returns the first refusal:
   `required_text` and `optional_text` trim (SHR-09) with `input::trim`,
   which removes what the admin's `String.prototype.trim` removes, never
   with Rust's `str::trim` (the two differ at U+0085 and U+FEFF, and the
   admin and the server must agree on what is empty), and an optional text
   that is absent, empty or only white space is `None`, stored as NULL, never
   `''`; `color` takes `#rrggbb` as the CHECK of ADR 0009 does, and `email`
   takes what the browser's `type="email"` input does. Every limit
   of the table is checked there, lengths in characters as PostgreSQL's
   `length()` counts them, and U+0000, which no `text` value holds, in
   every text field, so the database never refuses a checked value and the
   editor sees a field error, never a `500` (SHR-13). A new kind of field
   rule (a date, an enum, a number range) is a `FieldRule` variant with its
   tests in `src/domain/input.rs`, an `ErrorCode` with its arm in
   `dtos::admin::write::field_error_envelope`, and a Hungarian message; the
   codes of these shared rules are `snake_case` (`field_required`,
   `field_too_long` with `max`, `field_too_short` with `min`, from
   `required_text_between` (a page's title), `field_invalid_character`,
   `field_invalid_color`, `field_invalid_day` with `max_year`, for a day whose
   midnight `input::stored_day` cannot store, `field_invalid_time`, for a
   Europe/Budapest wall time that `input::stored_wall_time` cannot store (one
   that the spring change skips), `field_invalid_email`,
   `field_unknown_image`, step 9, and `field_unavailable_record`, step 3, which
   the model answers). A rule of one resource only (`post.date_required`) is a
   dotted code of its own. Unit tests and proptests, as recipe 1 step 4; the
   revision snapshot type (recipe 2 step 6) goes in the same module.
2. **The request DTO** in `src/dtos/admin/<resource>.rs`: a struct of the
   writable fields only, with `ts_rs::TS` and a hand-written `Deserialize`
   that reads a private derived struct with `#[serde(deny_unknown_fields)]`
   through `dtos::admin::write::deserialize_object`, which takes a JSON
   object and nothing else (recipe 1 step 6), as `LabelRequest` does. One DTO
   serves the create and the update when both write the same fields; an image
   is the exception (step 9). A body with another member (the record's `id`, an audit column, a typo), a
   repeated or mistyped member, a missing required one, or a body that is
   not an object is refused whole as `422 invalid_body` before any field is
   checked (SHR-10), so the admin's data provider sends the DTO's members
   only, never ra-core's whole `data` (step 8). An optional text is an
   `Option<String>`, and leaving it out counts as `null`, so an update that
   leaves it out clears the column (`AuthorEditRequest`'s `description`; its
   image is the exception, step 9). The ids of other records are required
   members too, `[]` or `null` for none (`PostRequest`'s `label_ids` and
   `author_id`): a client that leaves them out must not take the links off.
   Test that it reads exactly its members and refuses each of those, and that
   its member names are the domain's field constants. The DTO never declares
   `revert_of`: an update's body is a `dtos::admin::write::UpdateRequest` of
   the DTO, which takes it beside the DTO's members (ADR 0011 §4, "Revert").
3. **The model** (recipe 2 step 3): the create on `impl Model`
   (`labels::Model::create(txn, actor, &input, request_id)`), the update on
   `impl ActiveModel`, consuming `self` and reading only its `id`
   (`label.into_active_model().edit(txn, actor, &input, revert_of,
   request_id)`). Both take the checked input type and write its fields and
   the audit columns, nothing else (but for an image, step 9). The insert
   leaves `created_at` and `updated_at` to their defaults; the update is one
   `UPDATE ... WHERE id = $id AND deleted_at IS NULL RETURNING *` through
   `update_many().set(...)` with `col_expr(Column::UpdatedAt,
   Expr::current_timestamp())` (recipe 7 step 6), and a row that matches
   nothing is `ModelError::EntityNotFound`.
   Then both call `revisions::record_save` with the snapshot built from the
   stored row and, for a content record, the entry's label. It also checks
   the update's `revert_of` against the record's revisions. A uniqueness
   rule over live rows is decided by its partial unique index, never by a
   lookup before the write, which a concurrent save could race: map the
   write's error with `models::unique_index::conflict_or_error(error,
   INDEX)`, which turns that index's refusal, and only that one, into
   `ModelError::EntityAlreadyExists` (the labels: `LIVE_NAME_INDEX`). The
   transaction is aborted then, and the caller only rolls it back. A conflict
   whose answer names the value is a typed error inside `ModelError::wrap`
   (`models::pages::SlugTaken`, found with `slug_taken`). A value that the
   server makes, such as a new page's slug from its title (ADR 0018 §2.3), is
   written inside a savepoint (`txn.begin()`), so that the index's refusal of
   a value that another save took meanwhile rolls back only that write, and
   is made and written once more before it is answered as the conflict: the
   backstop that ADR 0018 §2.4 sets for a page's Clone, where the unique index
   decides and the endpoint "retries once on a conflict".
   A field that names other records (a post's `label_ids` and `author_id`)
   names live ones (POS-H11): before any write the model locks the named live
   rows `FOR SHARE` until the save ends, and a missing one is a `FieldError`
   with `FieldRule::UnavailableRecord` (`models::posts`, `check_references`).
   The ids are one array parameter (`eq_any`). The rows of a join table are
   written in the same transaction (SHR-11), after an `UPDATE` of the record
   that also runs when only they changed (POS-H16). Before it reads the stored
   links, the update locks the record's row itself, so a second save waits.
   A link to a trashed record stays until an editor takes it off (ADR 0011
   §3), so the DTO holds the stored ids, trashed ones included, and an update
   checks only the ids that it adds (research: DECISIONS R48 (D208)).
4. **The handlers** take `AdminSession` (the actor,
   `Actor::User(session.user.id)`), Loco's request id as
   `Option<Extension<LocoRequestId>>` (it goes to the revision and the
   entry, read with `controllers::admin::request_id_of`; a content entry
   holds no address), for an update the id as
   `Result<Path<String>, PathRejection>` read with `domain::v1_params::id`
   (an id that cannot name a row is `404` before the body is looked at), and
   `Result<Json<Request>, JsonRejection>` last, for an update
   `Json<UpdateRequest<Request>>`. In this order:
   `json_rejection_response` (`422 invalid_body`, `413 body_too_large`);
   the domain check, answered with
   `envelope_response(field_error_envelope(&error))`; then one transaction,
   in which an update reads the live row (`find_live_by_id(&txn, id)`) and
   edits it. An update whose check needs the stored row does it there instead,
   after the read, which locks the row: `users.rs`, whose own-address rule
   (`403 user.own_email`), guards on the roles and the grants (ADR 0007 §6)
   and address check compare with the stored values. It takes `ClientContext`
   instead of the request id, because a changed role or grant also writes an
   account entry, which holds the address.
   `EntityNotFound` answers `404 not_found` and `EntityAlreadyExists` the
   resource's `409` code (`<resource>.<value>_taken`, with `field` and the
   value as sent, trimmed, in `params`, as
   `dtos::admin::labels::name_taken_envelope`), and an error that
   `controllers::admin::refusal_envelope` recognises its `422`: a field that
   only the model could refuse (`revisions::refused_field`), or `422
   invalid_revert_of` (`revisions::unknown_revert_of`), each after
   `txn.rollback()`. A success commits and answers the record's DTO: `201
   Created` for a create, `200` for an update. Any other error is the `500` of
   `?`, logged by its kind and constraint, never with the refused row (step 7
   of recipe 1), and the dropped transaction rolls the row, the revision and
   the entry back together.
5. **The routes** (recipe 10): both with the resource's own write
   permission (`labels::WRITE`), never the read routes' picker "or", marked
   `.serving("<resource>", &[AccessAction::Create])` and
   `&[AccessAction::Edit]`. Add the `create` and `edit` rules to the
   resource's access row, update the `access` of its cases in
   `tests/fixtures/authz_cases.json`, and add a case that allows and one
   that refuses each action.
6. **Messages**: every new `ErrorCode` gets its Hungarian `errors.<code>`
   message in `admin/src/i18n/hu.ts`, filled only with the `params` the
   server sends, which `hu.test.ts` lists per code
   (`WRITE_REFUSAL_PARAMS`). A field message is shown at its input, so it
   says „ez a mező” and never names the field. A dotted code is one quoted
   leaf of `errors` (`"label.name_taken"`), which polyglot and
   `lookupMessage` reach as `errors.label.name_taken`.
7. **Tests**: the domain rules' unit tests and proptests; the DTO's tests
   (step 2); model tests (`tests/models/labels_write.rs`): the safety-net
   helper for a user and for the system (its `SafetyNetEntity` gives each
   create a new value where a live value must be unique, since the helper
   creates more than one record, and hands `revert_of` on to the update
   method, whose reverts the helper checks), the conflict whatever the case, a
   save that meets the value in another save's uncommitted row (it waits, then
   is the conflict once the other commits and is saved once it rolls back;
   `with_second_pool` and `until_one_waits` of `tests/support/concurrent.rs`
   end the first save only once the database shows the second waiting),
   the value of a trashed row free again, a record that may keep its own
   value, the update of a missing or trashed row, a save that changes
   nothing (it still writes a revision, whose entry lists no field), and
   that only the named index is a conflict; request tests
   (`tests/requests/admin_labels_write.rs`, every request with
   `Origin: ADMIN_ORIGIN`, recipe 10 step 4): `401`; `403` for every account
   without the write permission, the picker's included, before the body is
   read; the `201` and `200` with the trimmed values; the audit columns,
   the revision and the entry with the response's request id; each field
   rule's `422` with its `field` and `params` on both routes; each refused
   body as `invalid_body`, and `413`, on both routes; the `409`; the
   update's `404`s; a revert, and the `422` of one to a revision that the
   record does not have; and that every refusal writes nothing. A resource
   with an optional text also tests its empty values, left out, `null`, empty
   and white space only, down to the column's NULL, as the authors'
   description, the first one, does
   (`tests/requests/admin_authors_write.rs`).
8. **The admin forms** (`admin/src/`; parity SHR-06, SHR-07, SHR-18). The
   saves need no request code of their own: spread
   `createWriteHandlers({ path, parseRow, toRequest })` of
   `data-provider/write-handlers.ts` beside the resource's list handlers
   (`resources/labels/label-handlers.ts`). `toRequest` picks the DTO's
   members from the form's values (`labelRequest`), and sends an emptied
   required text as `""`, so the server refuses it at its field. A refusal
   whose `field` is one of those members is shown at that input, so the
   form needs an input for each; any other refusal is a notification, with
   its `params` filled in. A form that stays on its page tells a refusal of a
   value that was corrected during the save in a notice
   (`resources/refused-values.ts`), which names an input with a label of its
   own by the form's `ownLabels`; for a rule of the server about two inputs,
   add the refused one to `JUDGED_WITH` there. The pages are a
   `ResourceCreate` and a `ResourceEdit` around one `ResourceForm`
   (`resources/ResourceForms.tsx`), which brings the save toolbar
   (`resources/labels/LabelForm.tsx` is the first) and makes a save that
   leads to another page once (`resources/SaveOnce.tsx`). Give every field the
   server requires `validate={required()}` for its marker, and `aria-required`
   on a kit input, whose marker screen readers do not read; leave every other
   rule to the server. The rows of a list input are `resources/ListRows.tsx`
   (`resources/site-settings/SiteSettingsPage.tsx`). A colour is a
   `resources/ColorInput.tsx`, a day a `resources/DateInput.tsx`, and a form
   with tabs has a `resources/FormTabs.tsx` in its `ResourceForm`
   (`resources/posts/PostForm.tsx`). A default that depends on today comes
   from the server (`controllers::admin::posts::defaults`, ADR 0018 §1.3),
   never from the browser's clock. Register the pages as the `create` and
   `edit` of the `<Resource>` in `src/App.tsx`. Test the screens through
   `AdminApp` (`resources/labels/LabelForm.test.tsx`), and in Playwright a
   create, an edit and a refusal at its input (`e2e/label-forms.spec.ts`);
   after a create that leads to the edit page, wait for that page
   (`expectEditPage` of `e2e/fixtures.ts`), because the address changes while
   the saved form is still on screen;
   what such a test writes must not disturb the tests beside it, and is
   deleted at its end (`e2e/written-labels.ts`).
9. **An image field** (`authors.image` is the first; parity AUT-03; ADR 0015
   §6). A new file goes through a route of its own,
   `POST /api/admin/<resource>/{id}/<field>` with the update's permission
   (recipe 1 step 7), which saves it with a model method of its own
   (`ActiveModel::set_image`) and answers the record. That route needs the
   record's id, so the create's DTO has no image, and the update has a DTO of
   its own (`AuthorEditRequest`). An image that the create requires, as a
   post's index image (parity POS-H13), cannot come this way, or a record would
   exist without it: there the create itself is the upload
   (`controllers::admin::posts::create`). It is one `multipart/form-data`
   request, the create's DTO as JSON in the part `fields`, read with
   `controllers::admin::media::fields_part`, and then the file, stored with
   `store_next_image`. Everything that can be refused without the file is
   refused before it is read (`posts::Model::check_new`), with `discard_rest`
   for what is left of the request, so a refused title neither costs an
   optimisation nor leaves a file behind. The upload's metrics start only
   after these checks, before the file is read: a create that is refused or
   cut off before that is no upload. The model's create takes the stored
   value and checks again. An update refuses `null` there. In the update's
   DTO the image is a required nullable member
   (`deserialize_with = "Option::deserialize"`): a client that leaves it out
   must not clear it. It is the address that the record route sends, or
   `null` to clear. The model turns it into the stored value with
   `models::owned_files::kept_image`, which takes only the row's own image or
   one of the record's revisions', after it has read the row under the
   update's own lock (`LockType::NoKeyUpdate`); the handler answers the
   refusal like any other of the model (`refusal_envelope`, step 4). In the
   admin the input is `resources/ImageInput.tsx`, and `createWriteHandlers`
   gets `toUpdateRequest` and `imageField`: an edit uploads a newly chosen
   file first, then sends the rest, and a create sends the rest first, then
   uploads to the new record (research: DECISIONS R47 (D205)), or with
   `createsWithImage` both at once, for a required image, whose input gets
   `validate={required()}` and offers no removal. When only the later upload
   fails, the record exists without an image: the create rejects with
   `SavedWithoutImageError`, and `ResourceCreate` says why and goes on to the
   edit page. Nothing of this is the screen's work, unless it passes
   `ResourceCreate` an `onError` of its own, which must then do the same.

   A **list of images**, a post's gallery (parity POS-F02), follows the same
   steps with these differences. The upload route,
   `POST /api/admin/posts/{id}/images`, takes one file, because the size limit
   is a file's and a long list would outlast the router's timeout, and its
   model method appends the file in SQL (`ActiveModel::add_gallery_image`), so
   that two uploads at once both stay. Each is a save with a revision of its
   own. The update's DTO has the whole list as a required `Vec<String>` of
   addresses in the order to store, which `models::owned_files::kept_images`
   turns into the stored values, and the response has the same list, with the
   legacy files that are no images. In the admin the input is
   `resources/GalleryInput.tsx` and the option `galleryField`: both saves
   upload the new files one after the other, and the create does it after the
   record exists, so `SavedWithoutImageError` then names the missing files.
   An upload that went through stays saved when a later part of the same save
   is refused: `data-provider/stored-files.ts` notes the file, so that the
   next save sends its address and `ImageInput` and `GalleryInput` say that it
   is saved.
10. **The version** (ADR 0064; research: DECISIONS R49 (D211)). Nobody
    replaces another person's save unseen, so every save of an existing
    record states the version that it is based on. The response DTO has
    `version: DateTime<Utc>`, the row's `updated_at`, in the list, the record
    route and every write's answer (`LabelResponse`). The update's body is the
    `UpdateRequest` of step 2, which reads `version` (required) and
    `overwrite` beside the DTO into `based_on`; an image upload's first part
    is `fields`, a `VersionRequest`, read with
    `controllers::admin::media::version_part` before the file, and a single
    state step's body is a `VersionRequest` too. The model implements
    `models::stale_save::Versioned` for its entity (three one-line items), and
    the handler's transaction calls
    `stale_save::lock_and_check::<Entity>(&txn, id, based_on)` before the
    write, or `stale_save::check_stored(row.updated_at, based_on)` on a row
    that it has locked already (`lock_live_by_id`); `refusal_envelope` answers
    `409 record_changed`. It comes after the `404` and before the rules that
    read the stored record (the writer lock, the guards, a taken name,
    `invalid_revert_of`). An upload looks the record up, and checks a lock
    such as the writer lock, before it reads the body, compares once before
    the file, on the record read without a lock, and again on the locked row
    after it. A single state step compares also when it would change
    nothing, so that its answer is either the page's own save or the version
    that it sent. A create, a trash step and a bulk step state no version,
    and neither does a draft's new preview token, which is no content update
    and moves no version (ADR 0068), or a menu item's move among its
    siblings, which moves none either (ADR 0080 §2), or a partner banner's
    move in its list, which moves none either (ADR 0082), or the issue of an
    account's reset link or temporary password, an account event that leaves
    `updated_at` alone (ADR 0011 §4), or an account's „Zárolás feloldása”, an
    account event that writes no column of the account (ADR 0011 §4,
    `controllers/admin/sign_in_lock.rs`).
    Tests: `tests/support/stale_save.rs` adds the stored version to a test's
    update (`versioned_body`, `image_upload_version`) and takes it out of an
    answer that a test compares whole (`unversioned`); the resource joins
    `Resource` of `tests/requests/admin_stale_save.rs`, whose tests cover
    every route's answers, refusals and saves on purpose, and adds its
    refusals that read the stored record to the order tests there
    (`assert_changed_first`), and joins `Table` of
    `tests/models/stale_save.rs`. In the admin, the row reader requires
    `version` (`isVersion`), and `createWriteHandlers` and `ResourceEdit` do
    the rest: the form's basis, the `fields` part of an upload, the notice
    with „Újabb változat betöltése” and „Mentés így is”, and the page's own
    saves (`data-provider/stale-save.ts`). A step that the write handlers do
    not send states the version itself and notes its answer with
    `noteOwnSave` (`resources/users/user-handlers.ts`), unless it moves no
    version, as the unlock there. Test a refusal on the
    resource's form (`resources/labels/LabelForm.test.tsx`).
11. **The registry of the shared rules** (parity SHR-05, SHR-07, SHR-09,
    SHR-10, SHR-13). `tests/requests/admin_form_rules.rs` sends every field
    of every admin write its limit and one more, white space around it,
    nothing, U+0000 and an unknown member beside it, and fails until a new
    route, member, text column or CHECK is registered. Add the resource to
    `tests/requests/admin_form_rules/registry.rs`: a `Form` for each of its
    create and update, with a valid sample of every field, its kind and the
    domain's limit constant, and the column that stores it, a link table's for
    a list; or an `OtherWrite` with its reason for a write that is no form,
    such as a step. An update's sample holds a value in every optional field,
    so that the check sees whether an empty one clears it.
    Which fields are required stands in `tests/fixtures/form_fields.json`
    only, one line per form and state, which the admin's
    `resources/form-fields.test.tsx` compares with the form's markers. Where
    a documented decision differs from a rule, add an `Exception` with the
    decision and with what the server does instead; any other answer still
    fails, and so does an exception that is no longer needed.

---

## 13. Add an entity's trash (the trash convention)

Every entity with a trash is deleted, restored and purged the same way, which
the labels settled first (parity NEW-05, SHR-12; ADR 0007 §4, ADR 0011 §2 to
§6): `DELETE /api/admin/<resource>/{id}` moves a live record to the trash,
`POST .../{id}/restore` brings it back, and `POST .../{id}/purge`, „Végleges
törlés”, deletes a trashed record for good. The list's selected rows go with
`POST /api/admin/<resource>/delete`, and their „Visszavonás” is
`POST /api/admin/<resource>/restore` (ADR 0056). The ADR 0011 §6 table says what
each entity's purge removes besides the row and its revisions: a post's, for
example, its `post_labels` rows and then its owned files. Only accounts keep
their row: their purge anonymises them (`users::ActiveModel::anonymise`), and
an anonymised account is in no trash (`Trashable::trash_condition`).

1. **Join the convention**: `impl Trashable for Entity` in
   `src/models/<name>.rs`, with the entity's revision snapshot type (recipe 2
   step 6), `entry_label`, the label of its entries: a content record's title
   or name, `None` for people (ADR 0011 §5), and `label_expr`, the same label
   as an SQL expression, which the global trash reads. A type whose trash
   leaves out some rows that have a `deleted_at` also gives
   `trash_condition`, what such a row must meet besides, over its own
   columns: the accounts' is `anonymised_at IS NULL`, because an anonymised
   account keeps its `deleted_at` and never appears in a trash (ADR 0006 §7,
   ADR 0011 §8). Every step, the trash filter and the global trash read the
   trash through `models::trash::in_trash`, which adds it.
2. **The model methods** on `impl ActiveModel`: `move_to_trash`, `restore`
   and `purge`, each `(self, txn, actor, request_id)`, reading only the
   record's `id` and calling the function of the same name in
   `models::trash`. That function changes the row in one statement, on the
   condition that it is live (delete) or in the trash (restore, purge), and a
   row that does not match is `ModelError::EntityNotFound`; then it writes
   the one activity entry. Delete sets `deleted_at` and `deleted_by` and
   leaves `updated_*` alone; restore clears them and sets `updated_at` and
   `updated_by`; neither writes a revision. Every instant is
   `Expr::current_timestamp()` (recipe 7 step 6). The entity's method adds
   only its own rules, in the same transaction: `restore` maps the refusal
   of a live-row unique index with `models::unique_index::conflict_or_error`
   (recipe 12 step 3); a restore refused while a row it depends on is in the
   trash locks that row first. A delete refused while live rows depend on the
   record, and a purge refused while any row does, lock **the record's** row
   first and read the dependent rows in the next statement, which then sees
   those of a save that the lock waited for; every save that names the record
   holds its row `FOR SHARE` (the authors, `models::authors`, with the posts).
   The refusal is an error type of the model with
   `domain::trash::Dependents`, the first few names and the number of all
   (`MAX_NAMED_DEPENDENTS`, five): ADR 0011 §3 and §6 set no limit, and the
   maintainer confirmed it (research: DECISIONS R49 (D212)).
   Add `find_trashed_by_id` beside `find_live_by_id`.
   A step that changes more than the trash's columns passes them to
   `models::trash::move_to_trash_with` or `restore_with`, which set them in
   the same statement: an account's delete also sets `active` to false and
   increments `token_version`, which ends its sessions, and its restore sets
   `active` back to what the account's latest revision holds, because every
   change of `active` writes a revision and the delete writes none
   (ADR 0006 §7; `models::users`, where an account without a revision, only
   a seed's or a test's, comes back deactivated). Those columns are the
   `other_changed_columns` of its `TrashEntity` (step 5). They never include
   one that the step sets itself, `models::trash::STEP_COLUMNS` (the `id`
   and the audit columns): both refuse such a column with
   `TrashError::OwnColumn` before any query.
   An entity whose live rows hold the places `0..n-1` of a list (the menu
   items, ADR 0018 §3.3) also closes the gap that a delete leaves, and gives
   a restored record the last place, in the same transaction, and the
   records that the gap moves up keep their audit columns and get no entry
   and no revision (the banners' ADR 0082 §3; the menu items' ADR 0099
   §5); such a step
   takes the lock of the moves between the lists (the menu items'
   `LOCK TABLE menu_items IN EXCLUSIVE MODE`, ADR 0090 §1) and runs at
   `READ COMMITTED`, so that its read after the lock sees what a move
   committed (`models::menu_items`, `ActiveModel::move_to_trash`,
   `restore`). A restore that only the record's place stands in the way of
   (a parent in the trash or too deep) is refused like one that a trashed
   row is in the way of (step 3).
   `purge` sets the permanent-delete flag, so its transaction is the
   outermost one, never a savepoint. The `purge` of an entity with files
   also takes the file-owner registry and returns the files, which it collects
   under the lock, and its handler ends with `commit_then_enqueue` instead of
   `commit` (recipe 2 step 7; `controllers::admin::authors::purge_author`).
   The delete and the restore of a post or a page end with the sitemap's
   `commit_then_enqueue` (recipe 9 step 6).
3. **The handlers** read no body: the id as in recipe 12 step 4, one
   transaction, `find_live_by_id(&txn, id)` for the delete or
   `find_trashed_by_id(&txn, id)` for the other two, then the step. Delete
   and restore answer `200` with the record's DTO, and purge `204 No
   Content`. A missing record, and one in the other state, is `404
   not_found`. The transaction of each step is a function of its own, which
   returns the refusal's envelope for a refused record
   (`controllers::admin::labels::delete_label`, `restore_label`,
   `purge_label`), because the bulk steps call it too: `impl TrashedType` on a
   unit struct in the resource's controller that derives `Default`
   (`LabelTrash`), with the requirement of the restore route, and one line in
   `REGISTRY` of `controllers::admin::trash`. A record-level rule (ADR 0007
   §5) goes inside that function, so that every caller keeps it: the
   accounts' (`controllers::admin::users::delete_user`, `restore_user`) lock
   the row, then check the guards of ADR 0007 §6 with
   `domain::authz::check_state_change` (not one's own account, and an admin's
   only with the `admin` role, for the restore too) and, for the delete of an
   active admin, the last-admin rule, as the deactivation does, each a `403`
   with the deactivation's codes. The posts' (`delete_post`, `restore_post`)
   lock the row and then ask the writer lock (`domain::authz::may_edit_post`,
   ADR 0018 §1.2): a published post, or one that was published when it was
   deleted, needs `publish posts`, or `403 post.published_locked`. The
   accounts' purge (`purge_user`) locks the account in the trash and asks the
   restore's guards, then anonymises it in its own transaction, the outermost
   one, as the permanent-delete flag needs (ADR 0011 §5, §6).

   A restore whose unique value a live row has taken is a `409` with a code of
   its own, `<resource>.restore_<value>_taken`, whose `params` name the live
   row (`dtos::admin::labels::restore_name_taken_envelope`) and whose `field`
   is `null`: the create's `409` asks for another value at a field, and a
   restore has no field. The index's refusal aborts the transaction, so roll
   it back first and look the live row up on the pool.

   A restore that a trashed row it depends on is in the way of (ADR 0011 §3)
   is a `409` with a code of its own too, whose `params` name that row: a
   post whose author is in the trash, `post.restore_author_trashed`
   (`dtos::admin::posts::restore_author_trashed_envelope`). The model locks
   the row it depends on `FOR SHARE` whatever its state, and a delete of that
   row locks it too, so of the two steps the second sees the first: a restore
   after the delete is refused, and a delete after the restore finds the
   restored record (`models::posts`, `ActiveModel::restore`).

   A delete or a purge that other rows are in the way of is a `409` too, with
   a code for each, because only the purge's message speaks of rows in the
   trash: `author.has_live_posts` and `author.has_posts`, whose `params` are
   `count` and the names (`dtos::admin::authors::has_posts_envelope`).
4. **The routes** (recipe 10): delete and restore with the resource's write
   permission, purge with `Requirement::AdminRole`, marked
   `.serving("<resource>", &[AccessAction::Delete])`, `Restore` and `Purge`.
   After them `POST /<resource>/delete` and `/restore`, the shared handlers
   `trash::delete_ids::<LabelTrash>` and `trash::restore_ids::<LabelTrash>`
   with the resource's own unit struct, with the requirement and the marking
   of the single delete and restore; a unit test of
   `controllers::admin::trash` fails for a type of `REGISTRY` without them.
   Add the three rules to the resource's access row, update the `access` of
   its cases in `tests/fixtures/authz_cases.json`, and add a case that
   allows and one that refuses each action, with every permission but no
   `admin` role refused the purge. Every new `ErrorCode` gets its Hungarian
   message (recipe 12 step 6).
5. **Tests**: implement `TrashEntity` and `PurgeEntity` of
   `tests/support/trash.rs` beside the entity's `SafetyNetEntity`,
   addressing the record by its id alone, and call `assert_trash` for a user
   and for the system
   (`tests/models/labels_trash.rs`). It checks the columns each step changes
   and no other, the one entry, that delete and restore write no revision,
   the revisions gone after the purge, each step in the wrong state, and the
   rollback when the entry is refused; `tests/models/trash.rs` proves it on
   `probe_notes`. Add the entity's own refusals, and a restore that meets
   the value in an uncommitted row. In the request tests
   (`tests/requests/admin_labels_trash.rs`) call `assert_trash_routes`,
   which checks who may call the three routes, their `404`s and answers, the
   list and the record route without the trashed record, the entries' request
   id, and the global trash: it lists the deleted record first, under its
   entry's label, and refuses its restore to an account with every
   permission but the resource's own, so the helper fails for a resource that
   has not joined `REGISTRY`. It also calls the two bulk routes: who may, one
   result per id, and one entry per record that moved. Then test each `409`
   and that it writes nothing.
   Users, whose purge keeps the row, implement only `TrashEntity` and call
   `assert_delete_and_restore` and `assert_delete_and_restore_routes`, the
   first part of each helper. `assert_delete_and_restore_routes` takes the
   status that the record route answers for a trashed record: `200` for the
   users, whose record route still answers a trashed account (recipe 11
   step 4), and `404` for every other resource, which `assert_trash_routes`
   passes itself. The accounts' anonymisation has tests of its own
   (`tests/models/users_anonymise.rs`,
   `tests/requests/admin_users_anonymise.rs`).
6. **The trash filter of the list** (ADR 0011 §8; `trashed=true`, the trash
   instead of the live rows, with the list's own paging, sorts and search):
   `FilterKey::trash()` in the resource's `ListSpec`;
   `Model::list_trashed_page`, which returns `models::trash::trashed_page`,
   the rows with when and by whom each was deleted; and
   `deleted: Option<DeletionResponse>` (`dtos::admin::trash`) in the
   resource's DTO, left out of every other answer. When `query.in_trash()`,
   the list handler first answers `403 forbidden` to an account that does not
   meet the write requirement, because the list's route may also let a picker
   in (the labels' `edit posts`), and a picker offers live rows only; then it
   answers that page (`controllers::admin::labels::list`). The accounts need
   no such check: their list and their write ask for the same permission. A
   finder named `live` filters the trash itself, so it never serves the
   filter.
   `assert_trash_routes` checks the list before and after the purge; add the
   picker's `403`, and the filter with a search and with paging.
7. **The admin** (`admin/src/resources/trash/`): read `deleted` in the
   resource's `parseRow` with `parseDeletion`, and spread
   `createTrashHandlers({ path, parseRow })` of
   `data-provider/trash-handlers.ts` beside its other handlers. The list
   gets `<TrashFilter source={TRASH_PARAM} alwaysOn />` in its `filters`, and
   a `TrashDataTable` instead of the kit's `DataTable`, with the live row's
   other buttons as `rowButtons` (`LabelList`). The table brings the tick
   boxes and „Törlés” for the selected rows (`DeleteSelectedButton`), after
   the resource's own buttons for them, its `bulkButtons` (the accounts'
   „Deaktiválás”, `UserList`). „Törlés” on the edit page comes with
   `ResourceEdit`; a screen with its own `actions`, or a show page, adds
   `<MoveToTrashButton leadsToList />`. A delete asks „Az elem a lomtárba
   kerül, onnan visszaállítható.”, and its notice offers „Visszavonás”;
   „Végleges törlés” has its own question. A resource whose delete does more
   says so in its question: its `DeleteConsequence`, passed to the table as
   `deleteConsequence` and to `MoveToTrashButton` as `consequence` (the
   accounts' `ACCOUNT_DELETE`: their sessions end). A resource whose purge
   keeps the record says what it does instead, as `purgeConsequence` of the
   table, a message with the record's `name` and `id` (the accounts'
   `ACCOUNT_PURGE`: the account stays as „Törölt felhasználó #<id>”); the
   global trash picks the same message for such rows (`purgeConsequence` of
   `GlobalTrashButtons.tsx`). A question about one record that needs a
   number of the moment, such as how many live posts use a label
   (`LABEL_DELETE` of `resources/labels/LabelUsage.tsx`, parity LBL-04),
   gives its `DeleteConsequence` a `Details` component: the dialog
   renders it only while it is open, so it reads the server then, through a
   provider method of its own (`getLabelUsage`, `GET
   /api/admin/labels/{id}/usage`, which asks what the delete asks), and a
   read that fails says so without stopping the delete. The question about
   several selected records shows its `DetailsMany` the same way, with their
   ids: for labels, how many live posts use at least one of them, each post
   once (`getLabelUsageOfMany`, `GET /api/admin/labels/usage?id=…&id=…`,
   which takes 1 to 100 ids as a list's `id` filter does). Such a read
   serves the delete's action in the route table, so the trash's route test
   lists it in `QUESTION_READS` of `controllers/admin/trash.rs`. The dialogs and
   notices name the record with ra-core's `recordRepresentation`, by default
   its `name` or `title`. The shared parts are tested in
   `resources/trash/trash.test.tsx` and, for the selected rows,
   `delete-selected.test.tsx`, over the labels; a resource tests its row
   reader and that its list and edit page offer the buttons, and in Playwright
   a delete, an undo, a restore and a purge, and the delete and undo of
   several rows, as an admin and as an editor (`e2e/label-trash.spec.ts`). The
   „Lomtár” screen of every type (`GlobalTrashList`) needs nothing more: it
   names a type with `resources.<name>.name`, and offers a row the steps that
   the access map has for its resource.
   A tree screen has no list to filter: its trash is a list of its own that
   `TreeWithDetails` shows at `<list>/trash` in the tree's place, from the
   screen's `trash` prop (`admin/CLAUDE.md`, "List screens"; the menu items'
   `MenuTrashList`).
   A record-level rule that the server asks of a delete or a restore is in
   `RECORD_RULES` for `delete` and `restore` too (the posts' writer lock), so
   that „Törlés” and „Visszaállítás” show only where they may, and the
   selection's „Törlés” only while every selected row may go; its `403` code
   goes into `FORBIDDING_CODES` of `use-bulk-trash-step.tsx`, so that a bulk
   step refused with it reads `/auth/me` again. The tick boxes are the
   table's first column: an E2E helper that read a row's first cell reads
   the second. The notices at the bottom stand above the toolbar of the
   selected rows by themselves (`components/notification-clearance/`,
   tested on two lists in `e2e/notices-above-toolbar.spec.ts`), so a list
   needs nothing for it.

---

## 14. Add an entity's history (the „Előzmények” panel)

Every record's history is read the same way, which the labels settled first
(parity NEW-06, NEW-07; ADR 0007 §4, ADR 0011 §4, §5, §8): its revisions and
its activity entries, newest first and a page at a time, and the fields of
one revision. The handlers are generic over the entity
(`src/controllers/admin/history.rs`), so a slice writes none.

1. **The routes** (recipe 10): `/<resource>/{id}/revisions` with
   `history::revisions::<models::<name>::Entity>`, `.../revisions/{no}` with
   `history::revision` and `.../activity` with `history::activity`; with a
   rich-text field (step 2) also `.../revisions/{no}/raw`. All of them
   ask for the requirement of the resource's `list` in `RESOURCE_ACCESS`,
   never for a picker's "or" (D153), and are marked
   `.serving("<resource>", &[AccessAction::History])`. Add the `history` rule
   to the access row and its cases (recipe 10 step 6). The history of a trashed
   record answers `404`, a trashed account's too, although its record route
   still answers it (recipe 11 step 4): only the edit page has the panel. The
   handlers take any `models::history::HistoryOwner`, whose `shows_history`
   says which records show their history; every other id answers `404`. An
   entity that joined the trash convention (recipe 13 step 1) is one through
   the trait's blanket impl over `Trashable`, which shows a record outside
   the trash (`models::trash::is_outside_trash`), so its slice writes
   nothing. An entity without a trash implements the trait itself, next to
   its model, with the rule of its own records: the site settings
   (`models::site_settings`), one record that cannot be deleted, show
   record 1 only, also before its first save, when it has no revision yet.
2. **A rich-text field** may not leave the server as stored: the panel shows
   only the server's sanitised display copy (ADR 0011 §4;
   `docs/design/editor.md` §12.3, §12.4). `domain::history::ordered_fields`
   hands the fields that the snapshot type names in `RICH_TEXT_FIELDS` over
   apart from the plain ones, and the revision route sends each as its
   display copy, `S(content)` or, for an `import_original` revision,
   `S(normalise(raw))`, made under the content write service's permits
   (`models::content_serve::ContentServing::display_copy`, `503
   server_busy` when none is free in time); a copy that the sanitiser
   refuses goes out as `""` with its reason in `refusal`, which the panel
   marks and asks about before a revert loads it (research: DECISIONS R70
   (D327)), and `null` stays `null`. So a slice that adds rich text to a
   snapshot type, also one whose history is already served, names the
   field there and writes nothing more on the server; the panel, where the
   mark and the question are, takes the field's name too (step 3).
   `check_snapshot_type`
   refuses a type that lists a column of `RICH_TEXT_COLUMNS` (`content`)
   without naming it; a rich-text column of another name joins that list.
   When an importer writes `import_original` revisions of the type, it also
   gets the route `.../revisions/{no}/raw` with `history::raw`, which sends
   the legacy bytes of such a revision, and of no other, as a text file
   (editor.md §12.3). It takes a type with one rich-text field: with several
   it does not compile, and what the file then holds is to be decided.
3. **The admin**: add `...createHistoryHandlers(<PATH>)` of
   `admin/src/data-provider/history-handlers.ts` to the resource's handlers.
   `ResourceEdit` already shows the panel to whoever is offered `history`.
   A rich-text field also joins `RICH_TEXT_FIELDS` of `HistoryPanel.tsx`,
   with the page of a public site that it stands on, so that the panel shows
   its versions as a site does and compares their text
   (`RichTextComparison.tsx`, editor.md §12.3); without it the display copy
   stands in the table as its HTML text. A resource with the raw route passes
   `{ hasRichText: true }` to `createHistoryHandlers`, which gives the link to
   the file and the panel's line that the original is not what it shows.
   Give every field of the revision snapshot type its label,
   `resources.<resource>.fields.<field>` in `hu.ts`, also one that no form
   shows: the panel and the activity log name the fields by it. A field that
   holds English identifiers, a list of them or one (a menu item's `kind`),
   joins `IDENTIFIER_FIELDS` of `HistoryPanel.tsx`, which names them in
   Hungarian; the map goes by the resource and the field's name, because
   two resources may give one name to different fields (an account's `roles`
   are identifiers, a colleague's free text). A field that holds a list of
   objects joins `FIELD_TEXTS` of the same file with a function that writes
   it as texts, as the site settings' phones do (`phone-texts.ts`). A new
   `Reason` or `Action` does not compile until `hu.ts` names it. The log of
   all records, „Tevékenységnapló” (`admin/src/resources/activity/`), needs nothing more
   from a resource that is registered under its `ENTITY_TYPE` (recipe 10
   step 6) with a `recordRepresentation`: it links an entry to the resource's
   edit page, or its show page when there is none, and its type filter offers
   the resource. Both views show an entry's `parent_change`, a menu item's
   move to another parent, in the column of the changed fields
   (`admin/src/resources/history/ParentChangeText.tsx`, ADR 0098).
4. **The revert**, „Visszaállítás erre a változatra” (ADR 0011 §4, ADR
   0063), comes with the panel and `createWriteHandlers`: the button sets
   each field of the revision, but those the form keeps (below), in the edit
   form (`admin/src/resources/history/LoadedRevision.tsx`) and writes nothing, and
   the next save of the form is an update with `revert_of`. Each value
   goes, as the snapshot holds it, to the input whose `source` is the
   snapshot field's name, so the two have one name and the same shape. A
   field that is stored in another shape than the record route sends is
   converted on the server, in `models::history::snapshot_fields`. It turns
   the columns of `FILE_OWNERS` into addresses, and the instants that the
   type names in `WALL_TIME_FIELDS` into the Budapest wall times that the
   record route sends (`EventWallTime`, ADR 0010; an event's `starts_at`
   and `ends_at`, and a notice's `visible_until`, ADR 0097 §3, research:
   DECISIONS R62 (D279)), which the admin's `HistoryPanel.tsx` shows in
   ADR 0021 §5's form by the field's name (a new name joins its
   `WALL_TIME_FIELDS` too); `check_snapshot_type` refuses a name in that
   list that `FIELDS` lacks. A rich-text field (step 2) loads its display
   copy, which the body's editor canonicalises before the save (editor.md
   §12.4); a form whose save does not send the field yet (the post form
   until its body editor comes) leaves the stored body as it is. An id
   that names no row any more is dropped, and the notice above the form
   names its field; that needs the type's `REFERENCES` (recipe 2
   step 6). A row in the trash keeps its id. A field that says who sees the
   record rather than what it holds may stay out of the revert: the form
   lists it in `keepOnRevert` of `ResourceForm`, with its input's `label`
   when that differs from `resources.<resource>.fields.<field>`, and the
   notice names it while the form holds another value than the revision.
   Only the post form does, for `published` and `featured` (ADR 0063;
   research: DECISIONS R49 (D209)), the page form, for `published`
   (ADR 0073; research: DECISIONS R51 (D223)), the partner banner form, for
   `visible`, the Diáktoll issue form, for `published` with the label
   „Közzétéve” (ADR 0092; research: DECISIONS R59 (D270)), and the notice
   form, for `visible_until` with its input's label „Látható eddig”, the
   end that decides until when the home page shows the notice (ADR 0097;
   research: DECISIONS R62 (D280)); keeping a field
   of another resource out needs the maintainer's answer and an ADR, since
   ADR 0011 §4 loads every field.
5. **Tests**: call `assert_history_routes` of `tests/support/history.rs` in
   the resource's request tests, or, for a single record without a trash,
   `assert_single_record_history_routes`, which checks the same of that
   record, with the next id's `404` in place of a trashed record's. Either
   checks who may read the three routes, their `404`s and the list
   contract's `422`s. What the answers hold is
   tested once, over the labels (`tests/requests/admin_history.rs`), and so is
   the revert in the admin (`LoadedRevision.test.tsx`). A resource with a list
   or a picker in its form tests that a revert fills it, in the list's order,
   and one with `keepOnRevert` tests that a revert leaves those fields as the
   form holds them and fills the others (`posts/PostForm.test.tsx`,
   `pages/PageForm.test.tsx`, `banners/BannerForm.test.tsx`,
   `diaktoll/DiaktollIssueForm.test.tsx`, `notices/NoticeForm.test.tsx`).
