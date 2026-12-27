# Agent guide for this Loco app

This is a [Loco](https://loco.rs) app — **Rails for Rust**. When you are unsure
how something should work here, the answer is almost always "the way Rails does
it." Where Loco diverges, it is because Rust forced it.

## What backend3 is

website_backend3 is the backend of the Verseghy Ferenc Gimnázium website. It
replaces the Laravel admin (website_backend) and the read-only GraphQL API
(website_backend2) with one Loco 1.4.0 application on PostgreSQL that serves:

- the admin API at `/api/admin`;
- the admin UI at `/admin`, a React app (ra-core with shadcn-admin-kit) built
  from `admin/` and served by backend3 from `admin/dist`;
- the public read API at `/api/v1`, which the public website uses.

The design is recorded before the code, in [`docs/design/`](docs/design/README.md):
the architecture overview, the ADRs in [`docs/design/adr/`](docs/design/adr/README.md),
the parity checklist, the public API contract and the data-migration rules.
Read the ADRs that cover your change before you write it. When code and an ADR
disagree, the ADR wins; changing a decision needs a new ADR. Project rules that
override generic Loco advice (for example `src/domain/`, below) are decided in
the ADRs and summarised in `CLAUDE.md`.

## Read this first

A complete Loco skill ships with this app at **`.claude/skills/loco/`**, matched
to the exact `loco-rs` version in `Cargo.toml`:

| File | What it gives you |
|---|---|
| `.claude/skills/loco/SKILL.md` | start here — the router, `AppContext`, project layout, CLI |
| `.claude/skills/loco/doctrine.md` | what good Loco code looks like; read before writing any |
| `.claude/skills/loco/api-index.md` | every public `loco_rs` symbol, generated from rustdoc — **check here before guessing an API name** |
| `.claude/skills/loco/recipes/` | how to add a model, endpoint, worker, task, mailer, middleware, auth, tests |

If your tool supports Agent Skills, it will load `SKILL.md` automatically. If
not, read it directly — it is a normal markdown file.

The skill is vendored verbatim from the locked `loco-rs` crate and is never
edited: `scripts/sync-loco-skill.sh` re-syncs it, and CI fails when it drifts
(ADR 0024 section 3). backend3's own recipes are in `.claude/skills/backend3/`.

## The three rules that prevent most mistakes

1. **Generate, then edit.** `cargo loco generate <thing>` writes the file *and*
   the wiring. Rust has no autoloading; hand-wiring is how "the handler exists
   but 404s" happens.
2. **Use the batteries.** This app already has an ORM, queue, scheduler, task
   runner, storage, cache, and test harness. Adding a crate for something Loco
   already does is the most common mistake. Loco's `mailer` feature is off,
   because backend3 sends no mail (ADR 0008).
3. **Fat model, slim controller.** Domain logic on the model; handlers parse,
   call a model method, and render.

## Layout

| Path | What lives there |
|---|---|
| `src/app.rs` | `Hooks`: routes, workers, tasks, initializers, the logger (`init_logger`: Loco's format and filter over `src/log_writer.rs`; below, "The log writer"), the `load_config` checks (the database guard, no log file, the typed settings, the session's `auth.jwt`, in production the refusal of every published key and, outside the local environments, that of a sitemap before the import, ADR 0136), and in the process of `db migrate` alone the bound on the migrations' lock wait in `database.uri` (`bound_migrations`, `with_migrator_uri`, ADR 0079), the app clock, the one source of "now" for the rules that compare with it (`clock(&ctx)`, recipe 7 of `.claude/skills/backend3/SKILL.md`; stored audit instants come from PostgreSQL's clock, its step 6), the metrics registry (`after_context`, `after_routes`), the layer that drops a client's `x-request-id` so that Loco makes every request's id (`after_routes`; research: DECISIONS R23 (D119)), the fallback `/storage` router (`after_routes`, when `settings.media.serve_storage` is on), the upload handles (`after_context`: the media settings, the one image optimiser permit per process and the upload metrics), the media library's handle (`after_context`: the media settings and the public site address), the post links' handle (`after_context`: the public site address of the posts' preview links and public addresses, ADR 0018 §1.5), the page links' handle (`after_context`: the public site address of the pages' public addresses, ADR 0018 §2.5), the public media handle (`after_context`: `media.public_base_url`, which every media URL of the public API starts with, public-api.md §2.3), the once-log of the row warnings (`after_context`: each stored value that a public answer, or the admin's post, colleague or author answer, cannot send as stored is logged once per row, kind and process; research: DECISIONS R77 (D358)), the handles of the `DeleteOwnedFiles` worker (`after_context`: the media settings and the checked file-owner registry), the handle of the `PurgeMediaTrash` worker (`after_context`: the media settings), the handle of the `GenerateSitemap` worker (`after_context`: the media settings, the public site address and `settings.sitemap.allow_without_import`), the handle of the `ScanMediaStorage` worker (`after_context`: the media settings and the process's one permit to scan), the session limits of the sliding refresh (`after_context`: the absolute limit of ADR 0006 §8), the sign-in rules (`after_context`: the short legacy password rule of ADR 0006 §6, §8 and the sign-in throttle of ADR 0023 §3), what the issued credentials take from the settings (`after_context`: the admin origin, `admin_auth.reset_link_ttl_secs` and `admin_auth.temp_password_ttl_secs`, ADR 0006 §5, §8), what two-factor sign-in takes from them (`after_context`: the key of `admin_auth.totp_encryption_key`, ADR 0006 §6, and, as built, the issuer, the admin origin's host), the permits under which passwords are hashed (`after_context`: counted from the CPUs the process may use, or `settings.password_hashing.permits`), the content sanitiser, its permits, the drift canary's metric and the key ring of the integrity tag (`after_context`: the policy's limits and the permits of `settings.rich_text` and the keys of `settings.content_integrity`, `models::content::ContentSanitising` with `CanaryMetrics`), the read path over the same sanitiser and permits with its metrics (`after_context`: `models::content_serve::ContentServing` with `ReadMetrics`), the sign-ins' share of the database pool (`after_context`: from `database.max_connections`), the public reads that this process counted and has not written yet, with the metric of the failed flushes (`after_context`: `models::public_read_counts::ReadCounts`; below, "The public read counts"), the layer that counts them by the final answer (`after_routes`), the admin origin (`after_context`: `settings.admin_auth.origin`, which the admin route table's guard compares with the `Origin` of a cookie-authenticated write, ADR 0044), the middleware stack (`middlewares`: Loco's default, with the `304` CORS middleware of `controllers::v1::caching` right outside `etag`, and the request log of `controllers::request_log` right outside `logger`, with `remote_ip` moved outside both, and, for ADR 0055, `controllers::compression` in the place of Loco's `compression`), and `serve`, which trims trailing slashes before routing and runs the `/metrics` listener and the loop that writes the public read counts next to the HTTP server |
| `src/bin/main.rs` | the `backend3-cli` binary (`cargo loco` runs it), with the CLI pre-check, which refuses the data-wiping `db` commands, every `db seed` and `doctor --config` in production, and the check that refuses a task argument that is not `key:value` in every environment (`src/domain/task_arguments.rs`); after a `db migrate` that Loco ran without an error, it sets up Loco's job queue table, `pg_loco_queue`, as a start does (`src/workers/queue_table.rs`, ADR 0075), waiting at most `settings.job_queue.setup_lock_timeout_ms` for its locks and exiting with 1 when it gave up (ADR 0076); `db migrate` itself runs through `src/workers/migration_locks.rs`, so that every migration waits at most `settings.migrations.lock_timeout_ms` for each lock, and one that gave up rolls back and the command exits with 1, naming the migration, the lock and its table (ADR 0079) |
| `src/controllers/` | thin HTTP handlers: `admin_ui.rs` (`/admin`, with the Brotli or gzip copy of a file that the admin build wrote; ADR 0055); `compression.rs`, Loco's compression of the other answers; `error.rs`, the handlers' result `HandlerResult`, whose answer to an error is Loco's and whose log line names a database failure by its kind and constraint (below, "Errors in the log"); `logger.rs`, Loco's logger of requests, which never gets a preview token, the query of a public search or any query of the admin (below, "The request log"); `metrics.rs` (`/metrics` on its own port and the HTTP request metrics) with `metrics/runtime.rs` (the pool, queue and process families), `metrics/uploads.rs` (the upload families) and `metrics/logins.rs` (the sign-in families); `not_found.rs`, the one answer for unknown paths; `request_id.rs`, the layer that drops a client's `x-request-id`; `request_log.rs`, one log line for each request with its client address, and that address on every line that the request logs (below, "The request log"); `row_warnings.rs`, the once-log of the warnings that answers log about a stored value they cannot send as stored, which both APIs share: the public answers' (an image value that names no file, a colleague's photo included, a gallery, a missing or trashed author, a menu item on a third level or whose link does not have the form that a save asks of its kind, a notice whose link has none of the forms that a save accepts or whose end is after the year 9999, a banner with such a link, without an alternative text or whose image names no file, a Diáktoll issue with a PDF or a cover that no save accepts) and the admin's post, colleague and author answers' (an image value that names no file, a post's gallery included, under a kind of its own, `ADMIN_IMAGE`), each once per row, kind and process within a bound, so that a repeated request or a list loaded again and again cannot fill the log (research: DECISIONS R77 (D358) for the admin's); `storage.rs`, the fallback `/storage` router of ADR 0015 §4 (`ServeDir` on `media.root` with the media contract's guards and headers, outside Loco's middleware), which `App::after_routes` mounts only when `settings.media.serve_storage` is on; `admin/` (`/api/admin`): `admin/routes.rs`, the admin route table, which declares every admin route with its requirement (a permission, any one of several permissions for an "or" of ADR 0007 §4 such as the label picker's, all of several for a request that needs each, such as the editor's image upload, the `admin` role, any active user, or public; ADR 0007 §5) and is the one builder of the admin router: its guard answers `403 origin_mismatch` to a write that carries the session cookie (or the two-factor cookie) without exactly the admin origin in its `Origin` header (`admin/origin.rs`, ADR 0044), then `401` and then `403 forbidden`, all before the handler runs, and adds the passive sliding refresh of the session cookie to the answer (ADR 0006 §1), every response is `Cache-Control: no-store`, and every route but an upload route is under the 4 MiB JSON body limit; `serving` marks the routes that each row of the access table stands for, which its tests hold to the row (recipe 10 of `.claude/skills/backend3/SKILL.md`); so far `admin/auth.rs` (the browser sign-in and the scripts' sign-in `/auth/token`, which answers a Bearer token that is never refreshed, both of which verify a legacy bcrypt hash once and store an Argon2id hash in its place, with the sign-in rules that `App::after_context` stores (`SignInRules`), behind the throttles per account and per client address (an IPv6 client counts by its /64 network, ADR 0050 §3), which answer `429 too_many_attempts` before any hash is verified (ADR 0023 §3), and both of which send an account that must change its password to the forced change (ADR 0006 §4: a `password_change` session for the browser, `403 password_change_required` for a script); the browser sign-in of an account with two-factor on answers the code step with the `__Host-admin_mfa` cookie for five minutes and opens no session, while the scripts' sign-in takes the code beside the password and checks it in the step that records the sign-in, which outlives a disconnect (ADR 0072; research: DECISIONS R54 (D239)), against the same last used step, answering a missing, wrong or used code like a wrong password (ADR 0006 §3); `/auth/me` and the logout, with their activity entries, the explicit refresh `/auth/refresh`, and the own password change `/auth/change-password`, whose current password goes through the same throttles), `admin/totp_step.rs`, the sign-in's TOTP step `/auth/totp`, a `Public` route that reads the `mfa` cookie itself and checks the code, or one of the account's recovery codes in its place, once, behind the same throttles, whose steps in the database run like the password step's, outliving a disconnect: a right code clears that cookie and opens the session that the password rules decided (ADR 0006 §4, §6, ADR 0067, and ADR 0074 for the steps of a recovery code; research: DECISIONS R51 (D229), R54 (D242, D243)), `admin/account.rs`, the own name and e-mail address („Fiókom”), where a new address takes the current password through the same throttles, `admin/two_factor.rs`, two-factor sign-in on the same page („Kétlépcsős azonosítás”): a new secret, shown once as an `otpauth://` URI and as base32 text, the password and the first code that turn it on and answer the first ten recovery codes, shown once, the password and a current code, or a recovery code in its place, that turn it off, and the password and a current code that give a new set of recovery codes in place of the old one, `/account/totp/recovery-codes`, each password through the same throttles (ADR 0006 §6, ADR 0065, ADR 0069), `admin/session.rs`, which opens the session for the guard, reading the account and the roles and extra grants it holds on every request, builds the renewed session cookie of the sliding refresh from the session limits that `App::after_context` stores (`SessionLimits`), and holds the `AdminSession` extractor that hands the session to every handler for a signed-in account, `admin/client_context.rs`, the `ClientContext` extractor of the request id and the client address that an account entry records in full (the sign-in throttle counts on that address too, for IPv6 on its /64 network), `admin/media.rs`, which holds what every upload endpoint shares (the upload handles with the upload metrics, the one-file-part reader, the storing of an entity's image and the answer to every upload error), and `admin/labels.rs`, the labels' list and record, the first list of the shared admin list contract (recipe 11), and their create and edit, the first writes of the shared write contract (recipe 12), and their delete, restore and purge and the list's trash filter, the first trash (recipe 13), whose purge alone removes a label's links to its posts, and the number of live posts that use a label, or at least one of the selected labels, which the question of a delete shows (parity LBL-04, ADR 0011 §3), `admin/history.rs`, a record's revisions and activity entries, generic over the entity and so far mounted for the labels, the authors, the posts, the pages, the menu items, the events, the notices, the dishes, the canteen days, the colleagues, the Diáktoll issues, the partner banners, the accounts and the site settings, whose record 1 alone shows one, also before its first save (`models::history::HistoryOwner`, recipe 14), and whose revision sends each rich-text field as its display copy, never the stored bytes (`ContentServing::display_copy`, editor.md §12.4), `""` with the refusal's reason (`refusal`) for a body that the sanitiser refuses, which the history panel marks and asks about before a revert loads it (research: DECISIONS R70 (D327)), and which gives the stored bytes only of the old admin's original of an imported post or page body, as a text file to save (`history::raw`, editor.md §12.3), `admin/trash.rs`, the global trash of every type: its list, and the bulk restore and permanent delete, which call each resource's own logic through the registry `REGISTRY` (ADR 0011 §6, §8, recipe 13), and the bulk delete of a resource's list with its undo, generic over the type and so far mounted for the labels, the authors, the posts, the pages, the menu items, the events, the dishes, the colleagues, the Diáktoll issues, the partner banners, the notices, the accounts and the canteen days (ADR 0056), `admin/activity.rs`, the activity log of all records with its filters, and the accounts that its actor filter offers (ADR 0011 §8), `admin/authors.rs`, the authors' list and record, their create and edit, the upload of an author's image, the first entity image (recipe 12 step 9), and their trash, whose delete and purge refuse an author that posts have and whose purge removes the image files (recipe 13 steps 2 and 3), `admin/posts.rs`, the posts' list and record, the create and edit of a post's properties with its labels and author, publishing and featuring included, and, on an edit, its body through the content write service (`models::content`): the sanitiser's output is stored, a refused body is a `422` on `content` with every finding in `problems` (ADR 0094), and a body that the sanitiser changed comes back as `normalized`, the drift canary (editor.md §7.7), and the body that the editor loads, `GET /posts/{id}/content`, through `serve_content` (`models::content_serve`): the stored bytes when their tag verifies under the current policy, otherwise the sanitiser's copy, empty with the refusal's reason (`refusal`) when it refuses the body, which the body editor warns of before a save replaces it (research: DECISIONS R69 (D325)), or `503 server_busy` when no permit is free in time (ADR 0013 §6, editor.md §8.2, ADR 0108), behind the writer lock (ADR 0018 §1.2: `check_post_save` of `domain::authz`), today's date from the app clock, which the post form fills in (ADR 0018 §1.3), and their trash, whose delete and restore of a published post are behind the writer lock too (`may_edit_post`), whose restore is refused while the post's author is in the trash (ADR 0011 §3), and whose purge removes the post's links to labels, its revisions and its image files, while the editor's uploads stay (ADR 0011 §6), `admin/post_links.rs`, a post's address outside the admin, which no list or record answer holds (a draft's preview link, none for a draft without an author, or a published post's public address), and a draft's new preview token, which ends its old link (ADR 0018 §1.5), `admin/pages.rs`, the information pages' list and record, and the create and edit of their properties, where the empty slug of a new page is made from the title, an edit states its slug, and a slug that a live page has is `409 page.slug_taken` (ADR 0018 §2), and, on an edit, the page's body through the content write service, as a post's (a create stores the empty body, tagged for the new page): an empty body is a body, a refused one is a `422` on `content` with every finding in `problems`, and a changed one comes back as `normalized` (editor.md §7.7), and the body that the page form's editor loads, `GET /pages/{id}/content`, through `serve_content`, with `edit pages`, which the menu form's page picker does not get (editor.md §8.2, ADR 0108), with each page's public address, which „Megnyitás a honlapon” opens (§2.5), and the copy of a page, a hidden page with the source's values, its body as every read of the source serves it, tagged for the copy's own id: the stored bytes of a source body whose tag verifies, without the sanitiser or a permit, and the sanitiser's output of any other (`ContentSanitising::copy_body`; such a body that the sanitiser refuses gives no copy and the same `422`, and one that gets no turn `503 server_busy`), and the source's slug with the first free number, made once more when other saves take it meanwhile (§2.4), whether a live menu item links each page, „Menüpont”, which „Nincs menüpontja” filters on, and the live menu items that link a page and those under them, which the page form names before the page is hidden (§2.5, §3.5), and their trash, whose delete is refused while a live menu item links the page and whose purge while any item, one in the trash included, refers to it, each naming the items (`409 page.has_live_menu_items`, `page.has_menu_items`), and whose restore is `409 page.restore_slug_taken`, which names the live page that has the slug (ADR 0011 §3, ADR 0018 §2.1), each step under `READ COMMITTED` (`models::pages::begin_trash_step`), `admin/menu_items.rs`, the Információk menü's items as a flat list, as the whole tree that the tree screen shows (one query, the top level first, then each parent's items in `position` order; ADR 0018 §3.4) and as a record, with each item's page and menücsoport, and their create, which appends the item last among the live items of its parent, and edit, which never moves it (ADR 0018 §3.3), and the move of an item, `POST /menu-items/{id}/move`: among its siblings, which renumbers its list under row locks on that list only (ADR 0080), or to another parent, which takes `LOCK TABLE menu_items IN EXCLUSIVE MODE` before it reads the menu, refuses a parent that is missing or in the trash (`field_unavailable_record`), the item itself or one under it (`menu.cycle`) and a third level (`menu.max_depth`), each on `parentId`, and renumbers both lists (ADR 0090); each in one transaction with a `reorder` entry, whose details name the old and the new parent of a move to another parent (`null` for the top level), which the activity log and the item's history show by name (ADR 0098), and no revision, leaving the item's `updated_at`, `updated_by` and version alone, and answering the whole tree, and their trash, whose delete is refused while live items are under the item (`menu.has_children`) and closes the gap it leaves in its list, leaving the audit columns of the items that it moves up alone (ADR 0099), whose restore brings the item back last among the live items of its parent and is refused while that parent is in the trash (`menu.restore_parent_trashed`), has moved under another item (`menu.restore_max_depth`) or the page that it links is in the trash (`menu.restore_page_trashed`), each naming that row, and whose purge, for the `admin` role, is refused while any item, one in the trash included, is under it (`menu.has_any_children`; ADR 0011 §3, §6, ADR 0018 §3.3), each step under the move's table lock and at `READ COMMITTED`, as are the create and the edit (`models::menu_items::begin_write`), under the table's name `menu_items` in the access map and the hyphenated `/menu-items` in the routes, `admin/colleagues.rs`, the colleagues' list and record, ordered by name as the public page orders them, without one exact leading „Dr. ” and in the Hungarian alphabet (ADR 0020 §4), and their create and edit, whose free texts keep their line breaks (parity COL-04: one award per line), and the upload of a colleague's image, as an author's (recipe 12 step 9), whose replaced or cleared file stays until the colleague's permanent delete, and their trash, which nothing refuses but a colleague's state, since no other record refers to a colleague, whose entries keep no name of the person (ADR 0011 §5), and whose purge removes the colleague's revisions and the files of its images that nothing else names (parity COL-05, recipe 13 steps 2 and 3), `admin/events.rs`, the events' list and record, by start, the latest first, with each start and end as the Budapest wall time of the stored instant (ADR 0010), and their create and edit, whose start and end come as Budapest wall times: one that the spring change skips is refused at its field (`field_invalid_time`), and an end before the start, compared as instants, at the end (`event.ends_before_start`; parity EVT-02, EVT-03), and their trash, which nothing refuses but an event's state, since no other record refers to an event, and whose purge removes the event's revisions (parity EVT-04, ADR 0011 §6), `admin/notices.rs`, the home page's notices, „értesítések” (parity NEW-01, ADR 0019 §5): their list, the newest first, and record, with the end of each one's visibility as the Budapest wall time of the stored instant, as an event's times (ADR 0010, as ADR 0097 §3 amends its "Wire formats"; research: DECISIONS R62 (D279)), their create and edit with `edit notices`, where a link must be a path of the site or an absolute `http` or `https` address (`field_invalid_link`) and the end comes as a Budapest wall time, one that the spring change skips refused at its field (`field_invalid_time`), and their trash, which nothing refuses, since no other record refers to a notice, `admin/dishes.rs`, the canteen's dishes, „ételek”: their list by name in the Hungarian alphabet with its search, record, create and edit, with `edit canteens` (ADR 0018 §4.1), where a name that another dish has is saved like any other (parity DSH-03), and their trash, whose delete is refused while a live canteen day uses the dish and whose purge, with the `admin` role, while any day does, one in the trash included, each giving the number of the days and the dates of the latest (`409 dish.has_live_days`, `dish.has_days`; parity DSH-04, ADR 0011 §3, ADR 0018 §4.1), each step under `READ COMMITTED` (`models::dishes::begin_trash_step`), and the dish picker of the canteen day form's slots (ADR 0018 §4.3; parity CAN-03, DSH-03), with `edit canteens` and served to that form's create and edit: `GET /dishes/picker?q=&course=`, at most 20 live dishes whose name contains the term through the shared folded search, grouped by course with the slot's course first, then by the number of live canteen days that use each (a day in the trash does not count), then by name in the Hungarian alphabet, each with that number, where its folded name is repeated in its course, the calendar day of its last live day, and whether its folded name is the folded term (`exact`), by which the admin offers „Új étel” unless a dish of the slot's course has the name (research: DECISIONS R66 (D306)), and its inline create, `POST /dishes/picker`, which takes a lock per course (`pg_advisory_xact_lock`, under `READ COMMITTED`: `models::dishes::begin_inline_create`) and refuses a name that a live dish of the course has after folding (`409 dish.name_taken`, with that dish's `id` and `name` in its params, the one the picker lists first), while the record route's create keeps duplicates, `admin/canteen_days.rs`, the canteen days, „menzanapok”: their list by date, the latest first, and record, with `edit canteens`, each day with its date as the calendar day of the stored Budapest midnight, its day of the week, its dishes by course and their ids in the order of the day's slots (ADR 0018 §4.6), and their create and edit, the single-day form (parity CAN-02; its slots pick the dishes by name, CAN-03): a calendar day that no other live day has (`409 canteen.date_taken`) and two or three dishes in three slots, each dish once (`422 canteen.dish_count`, `canteen.dish_repeated` at the later slot), every dish live, also one that the day had already (ADR 0018 §4.4, §4.5; unlike a post's labels, research: DECISIONS R48 (D208)), each locked against the trash until the save ends, stored in the slots' order with the empty slots skipped, in one transaction that deletes and inserts the day's join rows again, and their trash (parity CAN-04), with `edit canteens` and the purge with the `admin` role: a delete frees the day's date, a restore is refused while a live day has the date (`409 canteen.restore_date_taken`, which names it) and while a dish of the day is in the trash (`canteen.restore_dish_trashed`, which names the dishes), and otherwise brings the day back with the dishes it had, whatever their number, so that its next save meets the rule (research: DECISIONS R66 (D305)), and holds the day's dishes FOR SHARE against a dish's delete until it ends, and a purge removes the day, its links to its dishes and its revisions (ADR 0011 §3, §6, ADR 0018 §4.1), each step under `READ COMMITTED` (`models::canteen_days::begin_trash_step`), under the table's name `canteen_days` in the access map and the hyphenated `/canteen-days` in the routes, `admin/canteen_weeks.rs`, the canteen's week view, „Heti étlap” (ADR 0018 §4.2, parity NEW-11): one ISO week of live canteen days, `GET /canteen-weeks/{isoYear}/{isoWeek}`, its Monday to Friday each with its day or none and the Saturday and Sunday days that exist, every day as the single-day form's record route sends it, with its version, read by its Budapest calendar day in one statement, and the weeks before and after it, and the week that the page opens on, `GET /canteen-weeks/defaults`, the ISO week after today's by the app clock in Budapest, both with `edit canteens`; a path that names no week, one that its ISO year lacks (2027-W53) or one with a day after 2099-12-31 (ADR 0041 §2) included, is `404 not_found` before the database is asked; and the week save of §4.4, `PUT /canteen-weeks/{isoYear}/{isoWeek}` with `edit canteens`, which checks every row first (a Monday to Friday of the path's week, each date once: `422 canteen.date_outside_week`, `canteen.date_repeated` at `days.<row>.date`; an empty row, or 2 or 3 dishes in three slots, each once, as the single-day form's rule: `canteen.dish_count` at `days.<row>.dish_ids`, `canteen.dish_repeated` at the later slot, `days.<row>.dish_ids.<slot>`, but for a loaded day's row with a single dish, which waits for the stored day), then the `canteen_days` row's `create`, `edit` or `delete` for each row by what it does to its day, `edit` for a loaded day's row that holds dishes whether or not they change (`allows` of `domain::authz`, ADR 0007 §4: "each day is checked"), and then, in one `READ COMMITTED` transaction (`canteen_days::Model::save_week`), locks the loaded days `FOR NO KEY UPDATE` in id order and refuses the whole save with `409 record_changed`, without a field, when a row that had a day at load no longer carries its version, refuses the first loaded day's row whose single dish is not the day's stored one (`canteen.dish_count`), holds the dishes of the rows that it writes `FOR SHARE` and refuses one that is not live at its slot (`field_unavailable_record`), and then in date order creates a day for a new row and edits a changed one, each with its revision, refuses the whole save with the same `409` when a day was entered meanwhile on a row that was empty (the one-live-day index, which only that create meets), moves an emptied row's day to the trash through the canteen days' own trash step (a `delete` entry, no revision), and leaves alone a row with dishes that are its loaded day's stored ones in the same order, held to no rule of the dishes, so that an imported day with one dish or a day whose dish is in the trash now does not stop a save of the other weekdays (research: DECISIONS R73 (D343)), and the empty row of an imported day that stores no dish, which was loaded empty and so is no emptied row (R78 (D359)), every entry with the request's id, and answers the week as `GET` reads it then (`domain::canteen::week_save` plans it); under the screen's name `canteen_weeks` in the access map and the hyphenated `/canteen-weeks` in the routes, `admin/diaktoll.rs`, the issues of the student paper Diáktoll, „Diáktoll-számok”: their list by date, the latest first, with its search, record, create and edit, and their trash, with `edit diaktoll` and the purge with the `admin` role (ADR 0019 §5), where the PDF and the cover are paths of media-library files that the admin's picker hands over: the PDF one below `uploads/diaktoll` whose first bytes are a PDF's, read on a create and on an edit that picks another PDF (`field_missing_library_file`, `field_not_pdf`), and the cover an image or none; a purge removes the row and its revisions, never the files, which belong to the library (ADR 0011 §6), under the table's name `diaktoll_issues` in the access map and the hyphenated `/diaktoll-issues` in the routes, `admin/site_settings.rs`, the site settings („Oldalbeállítások”, parity NEW-03): the one record, read and saved at `/site-settings` with `edit site settings`, without an id, a create or a delete, whose first save creates it, under the table's name `site_settings` in the access map, as the menu items are, `admin/dashboard.rs`, the figures of the landing page, „Irányítópult” (`GET /dashboard`, parity NEW-12, ADR 0019 §6), open to every signed-in account, whose answer has one optional member per section and neither reads nor names a section that the account may not see: the drafts that wait for a publisher, the weekdays of the next two weeks without a canteen day, the published posts by month, author and label, the posts and the pages that the public API was asked for most, the edits per user, for the `admin` role alone, and the size and number of the uploaded files per folder, as the last daily scan measured them, `admin/authz.rs`, the read-only roles and permissions lists, two fixed lists that take no query (recipe 11, "Fixed lists"), `admin/users.rs`, the accounts' list with its role, permission and sign-in filters, the account's record, the create of a pending account, and the edit of its name, e-mail address, roles and extra grants, where one's own address (ADR 0006 §7) and what the guards of ADR 0007 §6 forbid are refused, the deactivation of one account or of the list's selected rows and the activation, under the same guards, and the trash, whose delete also deactivates the account and ends its sessions and whose restore brings back its earlier state, under the same guards and the last-admin rule, whose purge, for the `admin` role, anonymises the account instead of deleting it, under the restore's guards (ADR 0011 §6), and a trash filter that never shows an anonymised account (ADR 0006 §7), `admin/credentials.rs`, the one-time reset link issued for another account with no more rights than the issuer, which only its answer shows, the temporary password issued under the same guards, which only its answer shows too, whose hash is made under the hashing permits between two checks of the guards, which opens only the forced password change, until it expires and only while its issuer could still issue it, as every sign-in with it asks again, a script's with its code included, before the code (ADR 0006 §4, §5, ADR 0061, ADR 0070 §2), and whose issue ends the lock that failed sign-ins put on the account's e-mail address (ADR 0070 §3), and the use of a reset link, a public route behind the sign-in throttle whose steps in the database run like a sign-in's, outliving a disconnect, and which ends the lock that failed sign-ins put on its account's e-mail address (ADR 0006 §5, ADR 0062, ADR 0066; research: DECISIONS R50 (D219, D221)), `admin/sign_in_lock.rs`, the lock that failed sign-ins put on an account's e-mail address, which its page shows with its end, and „Zárolás feloldása”, which forgets the failures of that address with its `account_unlocked` entry and nothing else, never for one's own account, for an admin's only with the `admin` role, and only for an account none of whose permissions the account manager lacks, and leaves the lock of every client address (ADR 0006 §5, ADR 0007 §6, ADR 0023 §3, ADR 0071), `admin/totp_reset.rs`, the reset of another live account's two-factor sign-in for a person who lost the device and the recovery codes (ADR 0006 §6), which clears the secret and the codes, ends the account's sessions and writes `totp_reset`, never for one's own account, for an admin's only with the `admin` role, and only for one none of whose permissions the manager lacks, while it is on (a set-up that no code confirmed counts as off), and also for a deactivated account, which stays so (ADR 0006 §5, ADR 0007 §6, ADR 0078; `check_two_factor_reset` of `domain::authz`), `admin/editor_images.rs`, the images that the rich-text editor uploads into the body of a saved post or page (editor.md §10.1): both `manage media` and the permission to change that record, then the media library's own upload into `uploads/posts/<id>/` or `uploads/pages/<id>/`, which keeps every file that is there, and an answer with the address and the size that the body names, and `admin/media_library.rs`, the media library: one folder of `uploads/` listed, a new folder, an uploaded file, which never overwrites another unless the request says so, the rename of a file or a folder in its folder and its move into another folder, which never overwrites either, keep a file's extension, stay below `uploads/` and leave the Diáktoll issues' PDF folder where it is, and are refused while a Diáktoll issue (its PDF or cover) or a partner banner (its image), live or in the trash, names the file, or a file of the folder (`409 media.named_by_issues`, `media.named_by_banners`), and the records that name a file, or a file of a folder, live and in the trash, which the admin's rename, move and delete dialogs show before they act, for the ticked entries of a delete in one request (ADR 0110 §3): those issues and banners, and the posts, pages, menu items, notices, partner banners (their own link) and events that link to it, raw or percent-encoded, which only warn, since release 1 rewrites no link (ADR 0015 §5, §6; research: DECISIONS R68 (D314), R81 (D366)), and `admin/media_trash.rs`, the media trash: the delete of a file or a folder, one or up to 100 at once with one result each (ADR 0110), into `media.trash_dir` with one rename, a folder whole, refusing `uploads`, the Diáktoll issues' PDF folder and, as the rename does, a file that an issue or a banner names, the list of its items with their trash ids, their restore with `manage media`, which never replaces an entry (`409 media.restore_taken`) and never creates the folder that is gone (`409 media.restore_folder_missing`), and their permanent delete with the `admin` role, refused while an issue or a banner names a file that the item holds and the library has no file at that path (research: DECISIONS R70 (D332)), and the media trash's type in the global trash's `REGISTRY`, whose rows are „Fájl” items with the former path as label (ADR 0111); `v1/` (`/api/v1`), whose `routes()` in `v1/mod.rs` is the one builder of every public route and adds the CORS layer and the error caching headers, `v1/caching.rs`, the caching headers of every public answer (the `200` helpers with the weak `ETag`, and the middleware that keeps the CORS header on a `304`), and so far `v1/openapi.rs`, the OpenAPI document that every public endpoint joins; `v1/site_settings.rs`, `GET /api/v1/settings`, the site settings that the public footer shows (public-api.md §7.16): the one record through its live-row finder, the empty record before its first save; `v1/canteen.rs`, `GET /api/v1/canteen/{isoYear}/{isoWeek}`, one ISO week of the canteen's menus (public-api.md §7.8, parity CAN-05): the live days of its Monday to Sunday by date, each with its live dishes by course and then in slot order, through `canteen_days::Model::live_rows_with_live_dishes_between`, with no padding; a week that its ISO year lacks (2025-W53, week 0 or 54), a year outside 1 to 9999 or a segment that is not ASCII digits is `400 invalid_week` before the database is asked (`domain::v1_params::iso_week`, over the week view's arithmetic), while a week with a day after 2099-12-31, which the admin's week view refuses, is read like any other; and `GET /api/v1/canteen/current`, the ISO week that contains today in Budapest by the app clock and the one after it, always two, each with the days that the week's own path lists (public-api.md §7.9, parity PUB-08), from one reading of the clock and one query over the fourteen days (`domain::canteen::current`); `v1/media.rs`, the public media handle that `App::after_context` stores; `v1/read_count.rs`, no route but the layer around Loco's whole stack that counts the reads of one post and of one page by their final answers, and `AnsweredRecord`, the note of the record that the two handlers leave for it (public-api.md §15; below, "The public read counts"); `v1/posts.rs`, `GET /api/v1/posts`, the visible posts, the newest first, a page at a time (public-api.md §5, §7.1): `limit`, `before` and `featured`, checked in that order by `domain::v1_params`, the page through `posts::Model::find_live_visible_page`, the one paged read of every public post list, in three queries whatever its size, and each post as its card, made by the rules of the single post, its author without the introduction; `GET /api/v1/posts/search`, the visible posts whose title, description or body text (`content_text`) contains the term `q`, whatever its case and accents (public-api.md §7.2, ADR 0020; parity PUB-02): the list's items, order and paging, the page info computed within the matches (`VisibleList::Search`, through the one predicate of `models/search.rs`), where a missing, empty or too long `q` or one with U+0000 is `400 invalid_query` before the database is asked (`domain::v1_params::search`); and `GET /api/v1/posts/{id}`, one published post (public-api.md §6.2, §7.3): a visible post only (`posts::Model::find_live_visible`, over the rule of `domain::public_posts`), its body through `serve_content` (`""` for none or a refused one, `503 server_busy` with `Retry-After` when no permit is free in time), its live labels by id, the highest first, its live author or `null`, and its images as absolute URLs; with `token` present, also an empty one, the same handler answers the draft's preview and never a published post (`posts::Model::find_live_preview_by_id`, the id and the token's bytes in one query): `no-store` without an `ETag`, today's Budapest date for an undated draft, `null` for no author or index image, and the one `404` of a missing post for every token that opens nothing; `v1/authors.rs`, the public authors (public-api.md §6.4, §7.4; parity AUT-05, PUB-04): `GET /api/v1/authors/{id}`, a live author's id, name, introduction and picture URL and no other column, and `GET /api/v1/authors/{id}/posts`, the author's visible posts as the post list's items, a page at a time with `limit` and `before` and no `featured`, the page info computed within the author (`VisibleList::Author`, through the `PostPages` of `v1/posts.rs`); both ask for the live author first, so an author in the trash and an id that no author has get the same `404`, also while posts still name the trashed one, and a live author without a visible post gets the empty page; `v1/labels.rs`, the public labels (public-api.md §6.4, §7.5; parity LBL-05, PUB-05): `GET /api/v1/labels/{id}`, a live label's id, name and colour and no other column, and `GET /api/v1/labels/{id}/posts`, the visible posts that carry the label, each once whatever other labels it has (`VisibleList::Label`), by the rules and the code of the author's list; a label in the trash, which its posts still carry, and an id that the import merged away (D8) get the `404` of an id that no label has; `v1/archive.rs`, the archive of the published posts (public-api.md §6.5, §7.6, §7.7; parity POS-H03, PUB-06, PUB-07): `GET /api/v1/archive`, the Europe/Budapest months that have visible posts with the number of each, the newest first, counted in one query (`posts::Model::count_live_visible_by_month`), and `GET /api/v1/archive/{year}/{month}`, the visible posts of one month as the post list's items, by date and then id, both descending, not paged, between the month's two Budapest midnights (`posts::Model::find_live_visible_between`), where a year outside 1 to 9999 or a month outside 1 to 12 is `400 invalid_date` before the database is asked (`domain::v1_params::year_month`) and a month without posts is `[]`; `v1/pages.rs`, `GET /api/v1/pages/{slug}`, one published information page (public-api.md §6.9, §7.12): the visible page with exactly that slug (`pages::Model::find_live_visible`, over the rule of `domain::public_pages`), its body through `serve_content`, its title as `name` too, and never the internal note; `v1/menu.rs`, `GET /api/v1/menu`, the whole two-level menu of the information pages (public-api.md §6.8, §7.11; parity PUB-10): every live item with the slug of its visible page from one query (`menu_items::Model::live_public_menu`), made into the menu by `domain::public_menu`; `v1/events.rs`, `GET /api/v1/events/{year}/{month}`, the live events that touch a month's calendar grid (public-api.md §6.7, §7.10; parity EVT-05, PUB-09), from one query (`events::Model::find_live_touching`), with their start and end as Budapest wall times; `v1/colleagues.rs`, `GET /api/v1/colleagues`, the school's staff in one flat list (public-api.md §6.10, §7.13; parity COL-06, PUB-12): every live colleague by name, sorted by PostgreSQL with the admin list's own expression and equal names by id ascending (`colleagues::Model::live_in_public_order`), with the texts as stored, the photo as an absolute URL and the category's code, and no other column; `v1/notices.rs`, `GET /api/v1/notices`, the home page's notices that are visible now (public-api.md §6.11, §7.14; parity NEW-01): the live ones whose end is later than one reading of the app clock, or that have none, from one query (`notices::Model::live_public_notices`), ordered by `domain::public_notices`; `v1/banners.rs`, `GET /api/v1/banners`, the home page's partner banners (public-api.md §6.12, §7.15; parity NEW-02): the live ones that the editors show, from one query (`banners::Model::live_public_banners`), in the editors' order and each with the absolute URL of its image, by `domain::public_banners`; `v1/diaktoll.rs`, `GET /api/v1/diaktoll`, the published issues of the student paper Diáktoll (public-api.md §6.14, §7.17; parity NEW-04): the latest date first and at most the 100 newest, from one query that holds the rule, the order and the cap (`diaktoll_issues::Model::live_public_issues`), with the PDF and the cover as absolute URLs; and the other admin and public endpoints as the slices add them |
| `src/dtos/` | wire types (serde, ts-rs, utoipa); the API contract (ADR 0005). `admin/` and `v1/` per API; `shared.rs` holds what both APIs send, the calendar day `CalendarDate` (`YYYY-MM-DD`) and the event wall time `EventWallTime` (`YYYY-MM-DD HH:MM:SS`), which convert to and from the stored instant through `domain::budapest` (ADR 0010), and the OpenAPI schemas of both, a string with the form's pattern and a description of its own for API users (`v1/canteen.rs`, the canteen's days, sends the first and `v1/events.rs` the second); `admin/write.rs` is the wire side of the write contract: request DTOs read from a JSON object with only their declared members, the `revert_of` that every update takes beside its DTO (ADR 0011 §4), the `version` (and `overwrite`) that it states beside them and the `VersionRequest` of an upload or a single state step (ADR 0064), and the `422` envelope of a refused field |
| `src/models/` | fat Active Record models; `_entities/` is generated by `cargo loco db entities` and never edited; `media.rs` is the uploads volume (ADR 0015 §6, §7), a model module without an entity: an upload streamed into `media.tmp_dir`, optimised one at a time and renamed into place under `media.root`; `sitemap.rs`, also without an entity, reads the visible posts and pages and replaces `sitemap.xml` under one lock (below, "Queue workers"); `media_library.rs`, also without an entity, lists the folders of `uploads/` and creates one with its `media_folder_create` entry, or neither, without following a symbolic link (ADR 0015 §5, ADR 0053), and reads the first bytes of one of its regular files for a field that names it (`file_head`, a Diáktoll issue's PDF), and `media_library/upload.rs` stores an uploaded file there with its `media_upload` entry, or neither (§6), and moves the file that „Csere” replaces into the media trash with its `media_delete` entry in the same transaction (ADR 0109 §1); `media_library/shipped.rs` puts an image that backend3 brings along there byte for byte, never over anything else, for the release-1 seed (ADR 0142); `media_library/relocate.rs` renames or moves a file or a folder with one `renameat2` with `RENAME_NOREPLACE`, which never replaces an entry and never copies across file systems, with its `media_rename` or `media_move` entry, which holds the old and the new path, or neither (§5); `media_library/references.rs` is the one read of the records that name an entry, which the rename, the move, the delete, the permanent delete and the admin's list share, and which reads each text once for all entries of a question (`references_of_each`, ADR 0110 §3): the Diáktoll issues and partner banners that keep it where it is, and, for the list alone, the posts, pages, menu items, notices, partner banners (their own link) and events that link to it (§5; research: DECISIONS R68 (D314), R70 (D332), R81 (D366)); `media_library/trash.rs` is the media trash (ADR 0111): it moves a file or a whole folder into `media.trash_dir` under a random trash id with one `renameat2` with `RENAME_NOREPLACE`, restores it to its former path the same way, never over another entry and never into a folder that is gone, and removes it for good, each step with its `media_delete`, `media_restore` or `media_purge` entry, which names the item by its trash id, or none; the trash has no table: an item is in it while its latest such entry is the delete (`trashed_rows`, which the global trash lists); `media_library/trash/clean_up.rs` is one run of its 30-day clean-up (`clean_up_trash`; below, "Queue workers"); `owned_files.rs`, also without an entity, tells whether a row or a revision still refers to an owned file, removes the files nothing refers to, and lets an update name only an image that its record has or had (ADR 0011 §6); `list_page.rs`, also without an entity, reads one page of an admin list and its total in one snapshot, for every entity's `list_live_page` (recipe 11); `history.rs`, also without an entity, reads one record's revisions and activity entries with the names of their actors, and one revision's fields with the ids in them whose rows were purged since (recipe 14), of a record that its entity's `HistoryOwner` shows (one outside the trash, for an entity with a trash), and the activity log of all records, with where each entry's record is now, and the parents of a menu item's move to another parent with their names: a row's, live or in the trash, or for a purged parent the label of its newest labelled entry (ADR 0098); `search.rs`, also without an entity, is the one place that writes the accent- and case-insensitive search predicate of ADR 0020 §3, for the admin lists' `q`, for the public post search and for type-aheads, which return at most 20 rows (`type_ahead`, or `type_ahead_rows` for a type-ahead that reads more than its entity's columns, as the dish picker does), and the fold itself, `folded`, with which `same_folded` compares a column with a text, as the dish picker's inline create compares names and its answer marks a dish whose name is the term; `unique_index.rs`, also without an entity, tells which unique index refused a write, so that a uniqueness rule over live rows answers `409` (recipe 12); `dashboard.rs`, also without an entity, reads the dashboard's sections through Loco's cache, each for three minutes and never per account, and what is not cached one request at a time, on one connection beside the application's pool (`DashboardReads`), over the counts that `posts/dashboard.rs`, `activity_log.rs` (`edits_per_user`) and `public_read_counts.rs` (`most_read`) make in SQL, the days that `canteen_days.rs` reads (`live_dates_between`) and the figures that `media_storage.rs` reads (ADR 0019 §6, ADR 0016 §2); `media_storage.rs`, also without an entity, is the daily scan of the uploads volume (`media_storage/walk.rs` walks it without following a symbolic link), and stores what it measured, or that it failed, in `media_storage_folders` and `media_storage_scans` (ADR 0019 §6; below, "Queue workers"); `database_failure.rs`, also without an entity, reads what a failed statement was from the error that Sea-ORM, its driver or Loco returned: its kind, its SQLSTATE and the names of its constraint, table and column, for the log line of `controllers::error`; `stale_save.rs`, also without an entity, locks an edited record's row and compares the version that a save is based on with it, `409 record_changed` (ADR 0064, recipe 12 step 10); `trash.rs`, also without an entity, is the delete, restore and purge that every entity with a trash shares, with the other columns that a step changes in the same statement and what else a row must meet to be in the trash, and the page of its trash that the list's trash filter shows (ADR 0011 §6, §8, recipe 13); `global_trash.rs`, also without an entity, reads one page of the trashed records of every type (recipe 13); `login_throttle.rs`, also without an entity, is the sign-in throttle that every check of a secret goes through (ADR 0023 §3), over the counters of `login_throttle_accounts` and the failures per client address, per /64 network for IPv6, of `login_throttle_addresses`, and ends the lock of an account's e-mail address when a reset link gives it a new password or an `edit users` holder a temporary one (`end_lock`, ADR 0066 §3, ADR 0070 §3), and reads that lock and ends it for „Zárolás feloldása” (`account_lock`, `clear_account_lock`, ADR 0006 §5, ADR 0023 §3); `password_hashing.rs`, also without an entity, runs every password hash on a blocking thread under one of a few permits, and answers busy (`503 server_busy`) when none is free in time (recipe 10 step 1); `content.rs`, also without an entity, is the content write service, the one way a rich-text body reaches a table (ADR 0013 §5, editor.md §7.7): it sanitises and checks an admin write's body on a blocking thread under one of a few permits, before the write's transaction, answering busy (`503 server_busy`) when none is free in time, counts the drift canary (`CanaryMetrics`), and hands the save a `StoredContent`, which sets `content`, `content_text`, `content_policy` and `content_mac`, the body's integrity tag for that row under the current key of `settings.content_integrity` (ADR 0013 §6, editor.md §8.1), made with the search text on the sanitiser's thread for the row that an admin write names (`StoredContent::for_row`), in the record's one `UPDATE` (`StoredContent::post_columns`, and `StoredContent::page_columns` for a page, which has no search text, which a page's edit and the `content_normalize` task use), and `ContentSanitising::copy_body` makes the body of a page's copy, tagged for the copy's reserved id (ADR 0018 §2.4): the source's stored bytes when their tag verifies, without the sanitiser or a permit, otherwise their sanitiser's output, without the admin checks, and `ContentSanitising::empty_body` tags a new page's empty body for its reserved id, which a create and the seed store, so that its first read is verbatim, and `rebuild_post_search_text` recomputes the search text of every post (ADR 0020 §2), and `ContentSanitising::renormalise` makes `S(normalise(content))` of a stored body for the `content_normalize` task under the same permits, with its tag for the row and, for a changed body, the diff of the run report (editor.md §8.3), and refuses a body with an inline `data:` image, while `ContentSanitising::renormalise_legacy`, for the import, also plans the files that such images of a legacy body become (data-migration.md §7.4, N4); `content_normalize.rs`, also without an entity, reads every stored body of the posts and pages in batches bounded by rows and bytes, and writes the `content_normalize` task's new tag alone or new body with its revision and entry by the system, each a compare-and-set on the `updated_at` and the bytes that it read, and the run's entry for each table that counts its new tags, an `update` by the system about that table (editor.md §8.3), and it has the read of every row, those without a body too, for `export_rich_text_bodies`; `private_dir.rs`, also without an entity, is the private directory that an operator names for the files of those two tasks and for the reports of `smoke_public_api` and `export_activity`: resolved for the comparison with `media.root`, created for the owner only or taken while empty, with files of mode `0600`; `content_serve.rs`, also without an entity, is the read path of a stored body, `serve_content` (ADR 0013 §6, editor.md §8.2, ADR 0108): a body whose tag verifies under the current policy goes out verbatim, any other as the sanitiser's copy, made under the content write service's permits (`503 server_busy` when none is free in time) and kept in Loco's cache for 60 seconds when its value is at most 32 KiB, or as the empty body when the sanitiser refuses it (D97), each fallback counted in `backend3_rich_text_read_resanitized_total{entity}` and logged once per row and process, and the display copy of a revision's rich text, `S(normalise(raw))` for an `import_original` (editor.md §12.4), which is never cached when the legacy body has an inline `data:` image, because it names the files of its own record (ADR 0108 §1); `credentials.rs`, also without an entity, reads the operating system's random source for the credentials that backend3 issues, the token of a reset link and a temporary password, which the credentials controller and the `create_account` task share (ADR 0006 §5, ADR 0008 rule 5); `sign_in_connections.rs`, also without an entity, runs each step in the database of a sign-in, its TOTP step included, of an own password or e-mail address change, of the other password checks of the own account page and of the use of a reset link under one of a few places, so that they leave connections of the pool to the readiness probe and the other requests, with the same `503` when none is free in time, and a step that has started runs to its end after a disconnect (ADR 0057, ADR 0060, ADR 0065, ADR 0066, ADR 0067, ADR 0072; research: DECISIONS R50 (D219), R51 (D229), R54 (D239); recipe 10 step 1); `search_connections.rs`, without an entity too, does the same for the public searches, under one or two places of their own and with a shorter wait (ADR 0130), and both do it through `connection_places.rs`; `public_read_counts.rs` keeps the public reads that this process counted in one map in memory, `ReadCounts`, whose `count_read` waits for no I/O, and adds them to the table, `flush`, in batches of at most 1,000 rows in the order of the primary key, each a transaction of its own with a `statement_timeout`, putting back into memory what it could not write (ADR 0019 §6); `users.rs` also creates and edits an account and saves the own one, each with its revision, moves it to the trash and restores it (ADR 0006 §7), and anonymises it, its permanent delete (`users/anonymise.rs`: the row stays as „Törölt felhasználó #<id>” without its address, credentials, roles, grants, recovery codes, reset links and own revisions, and its own sign-in and account entries and the failed sign-ins and locks about it lose their client address, in one permanent-delete transaction, ADR 0011 §5, §6, ADR 0050 §4), whose snapshot type `domain::users::UserRevision` every write of an account uses, issues the one-time reset links, which `password_reset_tokens.rs` stores as hashes, gives an account a temporary password (`issue_temporary_password`: its hash with `must_change_password`, the expiry and its issuer, its unused reset links voided, its sessions ended and the lock on its e-mail address ended, ADR 0070), and records a sign-in's password step with one only while its issuer could still issue it, asking `domain::authz::credential_still_stands` again on the locked row (`require_password_change`, `record_password_step`, which a script's sign-in with its code takes first too; ADR 0070 §2), and redeems a reset link, which `password_reset_tokens.rs` finds while it is open and marks used, once `domain::authz::credential_still_stands` has asked the issue's guard again, ending the lock on the account's e-mail address in the same transaction (ADR 0006 §5, §7, ADR 0066 §3; research: DECISIONS R50 (D221)), and `users/two_factor.rs` stores a new TOTP secret encrypted and turns two-factor sign-in on and off, each with its activity entry and without a revision (ADR 0006 §6, ADR 0011 §4), resets it for an account manager on the row that the caller locked, without reading the secret (`reset_two_factor`, with the `totp_reset` entry), and completes a sign-in at its TOTP step on the locked row, which stores the code's step so that it never signs in again (§4, §6), or which marks a recovery code used with its `recovery_code_used` entry, or a script's sign-in that sends the code with the password, both steps on one transaction (§3), and replaces the recovery codes with a new set (`recovery_codes_regenerated`), and `users/sign_in_lock.rs` reads an account's sign-in lock and ends it with its `account_unlocked` entry (ADR 0006 §5, ADR 0023 §3); `user_recovery_codes.rs` stores those codes as Argon2id hashes, reads an account's unused ones, marks one used once and deletes a set, and `users.rs` compares a typed code with every unused one in a hashing permit, at the cost of ten verifications whatever it finds |
| `src/domain/` | pure logic only: no I/O, no `AppContext`, no `async fn`, no clock or randomness (ADR 0008); `staging_seed.rs` holds the guards of the `staging_seed` task that need no database, the list of the tables that must be empty and the task's messages, and `staging_seed/` its invented content and the pictures of its posts (ADR 0113); `release1_seed.rs` holds the rules of the `seed_release1` task: its arguments, its seed file, the import's entries that it asks for, how it tells its own untouched rows from anybody else's (`plan`), and its report (ADR 0142); `content_normalize/` holds the rules of the `content_normalize` task: its arguments, `mode` and `report`, which rows it selects and what it writes for each (`plan`), `S(normalise(content))` of a stored body (`renormalise`), the details of its entries, never a byte of a body (`rewrite_details`, and `retag_details` per table), and the lines, the summary with the images without alt text and the wide ones and, in `content_normalize/diff.rs`, the unified diff of its report, with a bound on the work of a large body and every control character escaped (editor.md §8.3); `rich_text_export.rs` holds the argument, the file's form and the messages of the `export_rich_text_bodies` task (editor.md §13.4); `queue_setup.rs` holds the bound on the queue set-up's lock wait, checked, and adds it to the queue's URI as libpq's `options` parameter (ADR 0076); `migration_locks.rs` holds the bound on the lock wait of the migrations that `db migrate` applies, checked, the migrator's URI with it and the migrator's `application_name`, and the words of the error of a migration that gave up (ADR 0079); `dashboard.rs` holds the dashboard's sections with what each asks of an account (`Section`), which actions of the activity log are edits (`counts_as_edit`, one `match` over every action), the twelve Budapest months that its post statistics count (`StatisticsWindow`), how many rows a section names, and its cache keys and expiry, and `dashboard/days.rs` the Budapest days that the edits, the reads and the canteen coverage are about (ADR 0019 §6); `media_storage.rs` says which entries of the uploads volume the daily scan counts, how long it may take and how it pauses, and puts its figures in the order of the page (ADR 0019 §6); `database_failure.rs` holds the kinds of a database failure with their names in the log, and keeps a SQLSTATE or a name from the server's report only when it has the form of one (below, "Errors in the log"); `authz.rs` holds the 16 permissions, the 4 roles and the role-to-permission mapping, which no table stores (ADR 0007 §3), the `Requirement` of an admin route (§5), and the access table `RESOURCE_ACCESS` (§4), one row per ra-core resource, from which `access_map` and `session_access_map` compute the access map that `/auth/me` sends (§7), and the record-level rules, among them `check_grant_change`, the guards on a change of an account's roles and extra grants (§6), and `check_credential_issue`, those on issuing a credential for an account (§6, ADR 0006 §5, ADR 0062: never for one's own account, and only for one none of whose permissions the issuer lacks), which `credential_still_stands` asks again, with the current grants, when a reset link is used and when a temporary password signs in (ADR 0070 §2), and `check_unlock`, the guards on clearing an account's sign-in lock (§6, ADR 0071: those of a credential's issue in their order, never one's own, an admin's only with the `admin` role, and only for an account none of whose permissions the account manager lacks), and `check_two_factor_reset`, those on resetting an account's two-factor sign-in (ADR 0006 §6, ADR 0078: those of a credential's issue in their order, never one's own, an admin's only with the `admin` role, and only for an account none of whose permissions the actor lacks); all three compare two accounts' rights with `AccountGrants::holds_every_permission_of`, never with a copy of it; `list_query.rs` reads and checks the query of every admin list (paging, sort over a per-resource allow-list with the `id` tie-break and `hu_icu` on text, filters, the search term `q` over the resource's searched columns) against a resource's `ListSpec`, such as `labels::LIST`, and refuses every parameter of a fixed list (recipe 11); `media_paths.rs` checks every path and every new folder or file name of the media library, which never leaves `uploads/`, and the new path of a rename or a move, which keeps a file's extension and leaves `uploads` and the Diáktoll issues' PDF folder where they are (`FIXED_FOLDERS`), which a delete leaves too (`trashable_parent`, ADR 0111 §1) (ADR 0015 §5, §6); `media_trash.rs` makes the media trash's trash id from random bytes that the caller passes in, names an item on the volume and while it is being removed, reads the former path and size that an item's `media_delete` entry holds (ADR 0111 §2), and decides for the 30-day clean-up what is due, which name in the trash folder is an item's, and what becomes of one that a cut-off step left (`leftover_step`); `media_references.rs` writes every spelling of a library file's address that a body may hold (raw, as the admin and the browser percent-encode it, in either case of hex digits, with the sanitiser's attribute escapes), or the link of a menu item, a notice or a partner banner, or the plain text of an event, and tells which of the asked entries a text names, in one look at it for one entry or for a hundred (`EntryFinder`), and whether a record's stored path names an entry, and names the issues and banners of a refusal (ADR 0015 §5); `library_types.rs` holds the library's allow-list of file types and tells whether a document's content is what its extension says; `trash.rs` holds the list contract of the global trash and how many records one bulk request takes; `slug.rs` makes a page's slug from its title and skips the taken ones, makes a copy's slug, the source's with the first free number (`clone_slug`, ADR 0018 §2.4, ADR 0077 §1), and tells a typed slug that the `pages` table may store (`is_slug`; ADR 0018 §2.1, §2.3); `colleagues.rs` holds the five categories of a colleague, stored as the codes 0 to 4 in the order of the public page's headings, the „Dr. ” that the name order leaves out, the one name sort of the admin's and the public list (`NAME_SORT`, a `SortKey::text_without_prefix` of `list_query.rs`), the colleagues' list contract, the check of a colleague's fields and its revision snapshot, and the image column's place in the file-owner registry (`IMAGE_OWNER`); `events.rs` holds the events' list contract, by start, the latest first (parity EVT-01), with the trash filter, the input rules of their create and edit (EVT-02: the end not before the start, compared as instants) and their revision snapshot, which stores the start and the end as instants and lists them in `WALL_TIME_FIELDS`, so that a revision's fields show them as Budapest wall times (recipe 14); `events_tz_report.rs` writes what the `events_tz_report` task prints: the cut, today's Budapest midnight (the maintainer's reading, DECISIONS R60 (D275)), and one line per event with its start and end as Budapest wall times, by id, or the line of a skipped run (ADR 0041 §3 step 5); `notices.rs` holds the notices' list contract, the newest first, their three priorities with their stored names, the input rules of their create and edit (a link that is a path of the site or an absolute `http` or `https` address, with the menu's link checks, and an end of the visibility that converts from the Budapest wall time that the admin sends by ADR 0010 point 6, as an event's times, `stored_visible_until`) and their revision snapshot, which stores the end as an instant and lists it in `WALL_TIME_FIELDS`, so that a revision's fields show it as the Budapest wall time that the record route sends (recipe 14); `menu.rs` checks a menu item's name, kind and target, the page it links and the parent it goes under, within `MENU_MAX_DEPTH` levels (ADR 0018 §3.2, ADR 0077 §2), and holds its revision snapshot and list contract, and the move's refusals of a parent (`MenuMoveError::of_tree`) and the `details` of its `reorder` entry, the ids of the old and the new parent of a move to another parent, `null` for the top level, and none for a move among the siblings (`move_entry_details`, ADR 0090 §2), and their reading back from that entry alone, for the history and the activity log (`moved_parents`, ADR 0098), and whether the menu takes a trashed item back under the parent that it kept (`check_restore`: a parent in the trash, a parent that moved under another item, or a page in the trash, ADR 0011 §3, ADR 0090 "Follow-up work"); `tree.rs` holds the generic tree functions of ADR 0018 §3.2 for any tree: the depth, the height and the records below a record, the check of a new parent (`check_new_parent`: missing, a cycle, over the cap), and the plan of a move among the siblings or to another parent (`plan_move`, `plan_tree_move`), the check and the plan to another parent taking the cap as `max_depth: Option<u8>` (`None` for any depth): the index clamped to the list, the new order of each list that it touches, and each changed position with the two steps of ADR 0018 §3.3, `-(position + 1)` and then the final value, the new parent set in the second, so that a non-deferrable unique index of the positions never refuses a step; `dishes.rs` checks a dish's name and course, the three courses and their stored codes (ADR 0018 §4.1), holds its revision snapshot and list contract, with the trash filter, and names a canteen day in the refusal of a dish's delete or purge by its date, as ADR 0021 §5 writes one (`day_label`, `listed_days`); `dish_picker.rs` reads and checks the dish picker's query (`q`, the search term, and `course`, the slot's course, each at most once, every other parameter refused), orders the courses with the slot's first (`course_order`), keys the lock of its inline create per course (`inline_create_lock_key`, a class of its own beside the task locks), and groups the rows that the model read by course, keeping the last day only beside a name that is repeated in its course and each dish's mark of the term's name (`picker_groups`; ADR 0018 §4.3); `banners.rs` checks a partner banner's image, the path of an image file of the media library below `uploads/` (with `library_refs.rs`), its alternative text, its link, a path of the site or an absolute `http(s)` address, and its height, 1 to 1000 pixels or none, and holds its revision snapshot, without the place, and its list contract, by place (ADR 0019 §5, ADR 0082); `canteen.rs` holds the canteen days' list contract, by date, the latest first (parity CAN-01), lists a day's stored dishes by course, two of one course in their slot order (ADR 0018 §4.6), checks the single-day form's input, a day with a stored midnight and two or three dishes in at most three slots, each once, an empty slot skipped and the others at positions 0 to n-1 (parity CAN-02), and holds the day's revision snapshot, its date and its dish ids in their slots' order (ADR 0011 §4, parity NEW-06), the list's trash filter, and the refusal of a restore that the day's dishes give, the dishes in the trash in slot order, whatever their number (`check_restore`, parity CAN-04; research: DECISIONS R66 (D305)); `canteen/week.rs` holds the ISO week arithmetic of the week view (ADR 0018 §4.2, §4.7): a week of an ISO year from 1 to 9999 that the year has and whose days can all be stored, so 0001-W01 to 2099-W52 (ADR 0041 §2), read from a path's ASCII digits, its Monday to Friday and its Sunday, the weeks before and after it, the week after the one that holds a given day, which the page opens on, and the placing of a week's days on its weekdays and its weekend, which refuses a day outside the week or a date twice, and the public API's check of `{isoYear}` and `{isoWeek}` (`v1_params::iso_week`, public-api.md §2.5) reads a path with it, but takes every week of the years 1 to 9999, those after 2099-W52 included; `canteen/current.rs` holds the two weeks of the public `/canteen/current` (public-api.md §7.9): the ISO week that contains the Budapest day of a given instant and the next, with the first and the last of their fourteen days, and deals the days that were read out to the two; `canteen/week_save.rs` checks the rows of a week save (ADR 0018 §4.4: a Monday to Friday of the week, each date once, an empty row or the single-day form's dish rule, which a row whose dishes are its loaded day's stored ones in the same order, the empty slots skipped, is not held to: research: DECISIONS R73 (D343)), names a refused row by its path in the request (`days.<row>.date`, `days.<row>.dish_ids` or a slot's `days.<row>.dish_ids.<slot>`), tells the loaded days that the save must lock, and plans its steps from the stored days that the model read under their locks, reading nothing else: the whole save refused for a loaded day that is gone or carries another version (`WeekChanged`), then for a loaded day's row whose single dish is not the day's stored one (`canteen.dish_count`), and otherwise, in date order, a create, an edit or a trash step for each row that changes, and nothing for one that keeps its stored dishes, the empty row of a day that stores none included (R78 (D359)), with the dishes of the creates and edits, which the save locks and which must be live (`WeekPlan`); `diaktoll.rs` holds the Diáktoll issues' list contract, by date, the latest first, the check of an issue's fields, the folder of its PDFs (`PDF_FOLDER`, `uploads/diaktoll`), the judgement of the PDF's first bytes and its revision snapshot (ADR 0019 §5); `library_refs.rs` checks a field that names a file of the media library by its path below `media.root`, kept byte for byte: an image, such as a Diáktoll issue's cover or a partner banner's image, or a PDF of one folder, and whether a file's first bytes are a PDF's, and gives the root-relative address of such a file that the admin API answers (`file_src`; ADR 0015 §3, §5), only for a stored path that names a file (`stored_file`, which the public banners ask too); `site_settings.rs` checks the site settings' fields (parity SHR-13: the address, at most ten phones in their order, each a number of digits, spaces and `+ ( ) / -`, at least one of them a digit, with an optional label, two optional e-mail addresses and the six-digit OM identifier with its leading zeros), holds their revision snapshot, the one record's id and the version of a record that was never saved, which a first save states (ADR 0064); `public_media.rs` builds the public API's absolute media URLs, `{media.public_base_url}/{disk}/{stored path}` with each segment percent-encoded as an RFC 3986 path segment, and never one for a stored value that names no file (public-api.md §2.3, DEC-5d); `public_menu.rs` makes the public menu of the live menu items: an item that is not shown, such as a `page_link` without a visible page, hides everything under it, there are two levels, siblings go by position and then by id, and a stored link that does not have the form that a save asks of the item's kind never reaches an answer (public-api.md §7.11, DEC-4b); `public_notices.rs` puts the visible notices into their order, by priority from `high` to `low` and then the newest first, and leaves out one whose link has none of the forms that a save accepts or whose end is after the year 9999 (public-api.md §7.14); `public_banners.rs` puts the visible partner banners into the editors' order, by position and then by id, makes the absolute URL of each one's image, and leaves out one with such a link, without an alternative text or whose image names no file of the media library (public-api.md §7.15); `public_diaktoll.rs` turns the stored paths of the published Diáktoll issues into their absolute URLs, leaves out an issue whose PDF no save accepts, and holds the cap of the list (`MAX_ISSUES`, public-api.md §7.17); `public_pages.rs` holds the one rule of a visible page, published and not in the trash (`VISIBLE`, public-api.md §3); `public_posts.rs` holds the one rule of a visible post, published and not in the trash (`VISIBLE`, public-api.md §3), and of a post that its preview token opens, a draft and not in the trash (`PREVIEWABLE`, §7.3), the public description of a post, an author or an event (`""` is `null`) and the gallery of a public post, `[]` with a problem for a stored value that is not an array of strings and an entry that names no file left out with its problem (§6.2, DEC-5f); `read_count.rs` holds the one rule of what counts as a public read (`counted`), the Budapest day that a read belongs to (`ReadDay`), and the counts that wait in memory, up to a bound (`PendingReads`, `MAX_KEYS`; ADR 0019 §6, public-api.md §15); `calendar_month.rs` holds one month of the Europe/Budapest calendar in the years 1 to 9999, as a public path names it, and its bounds, the Budapest midnights of its first day and of the next month's, which the public archive compares the stored dates with, and its calendar grid's, those of the first Monday of the whole weeks that hold the month and of the Monday after them, which the public events are found by (public-api.md §2.5, §7.7, §7.10; ADR 0010); `cursor.rs` holds the keyset cursor of the public post lists, `YYYY-MM-DD#<id>` (public-api.md §5.2): its text both ways, with backend2's three refusals, and the stored instant and id that a page starts below (§5.3); `post_links.rs` decides which address the admin offers for a post (a draft's preview link only once the draft has an author: research: DECISIONS R9 (D14)) and that only a draft's preview token may be replaced (ADR 0018 §1.5), over the URL builders of `public_urls.rs`; `search_term.rs` checks a search term (ADR 0020 §3: trimmed, empty means no filter in the admin and a refusal in the public search, at most 200 characters, no NUL); `stale_save.rs` decides whether a save may replace the stored record, given the version that it is based on (ADR 0064: equality only, or on purpose); `input.rs` holds the input rules that every admin create and update shares (the write contract, recipe 12): text trimmed as the admin trims it (`String.prototype.trim`'s code points, which the rich-text alt text check shares), an empty optional text `None` (stored as NULL), every column limit checked before the write, and the `FieldError` a refused field gives; `throttle.rs` holds the rules of the two sign-in throttles, per account and per client address (ADR 0023 §3: when failures lock an address, for how long, and the `Retry-After` value; ADR 0050 §3: an IPv6 client counts by its /64 network, `client_network`), and the keys of their counters, `ThrottleKey`: an e-mail address, or the token hash of a reset link (`ThrottleKey::reset_link`); `hashing_limits.rs` holds how many passwords are hashed at once and how long a request waits for its turn; `connection_share.rs` holds how many sign-ins and how many public searches use the database pool at once, and how long a search waits for its turn (ADR 0057, ADR 0130); `password_hash.rs` tells an Argon2id hash from a legacy bcrypt one, holds the two dummy hashes of a failed sign-in, and decides which legacy passwords must change first (ADR 0006 §6, §8); `password_rule.rs` holds the one length rule of a new password, 12 to 128 characters after NFC (§6), and the rule that a forced change needs a password other than the current one (ADR 0061 §1); `password_step.rs` decides whether a right password opens the full session, only the forced password change, or, once a temporary password has expired, nothing (§4, §5); `credentials.rs` makes the token of a reset link, its link and its stored SHA-256, and a temporary password of 16 characters without look-alikes, from random bytes that the caller passes in (§5); `create_account.rs` reads the arguments of the `create_account` task, holds its pre-import guard, `ImportGuard`, and writes the notice that shows its password once (below, "The first account"); `sitemap.rs` chooses the sitemap's addresses, by the visibility rules of `public_posts.rs` and `public_pages.rs`, writes its XML within the protocol's limits, and says when it may be written, by the sweep's own check per table (`ImportGate`; ADR 0136); `orphan_sweep.rs` reads the one argument of the `orphan_sweep` task, holds its import guard per folder (`sweep_plan`: a folder is listed only once the activity log holds the `import` entry of each of its owner tables, the tables that the file-owner registry registers for it, `owner_tables`; research: DECISIONS R65 (D298)), the folders it takes up (those that the file-owner registry gives an owner), what it makes of each entry of a folder, the minimum age of a file it takes, `MIN_AGE`, 24 hours counted from the later of the file's modification and status-change times, and the lines it prints (below, "Queue workers"; research: DECISIONS R31 (D141)); `origin.rs` holds the `Origin` rule of cookie-authenticated admin writes (ADR 0006 §3, ADR 0044); `session.rs` holds the admin session check and the sliding refresh's expiry arithmetic (ADR 0006 §1, §8: the passive threshold, the two-hour renewal, the absolute limit); `rich_text/integrity.rs` makes the integrity tag of a stored body and verifies it over the key ring that it is given, each key's id derived from the key itself, and gives the one verdict on a stored row that the read path and `content_normalize` share (`verify`, ADR 0013 §6, editor.md §8.1, §8.2); `rich_text/serve.rs` decides what a read serves of a stored body (`plan`), makes the copy of one that does not verify or its refusal (`make_copy`), names it in the cache and bounds what is kept there (`cache_key`, `fits_cache`, ADR 0108), and remembers the rows already logged up to a bound (`OnceLog`); `totp.rs` holds the TOTP codes and their check (ADR 0006 §6: RFC 6238, the clock skew and the replay rule), `totp_secret.rs` the encryption of a secret at rest, `totp_enrolment.rs` the base32 text and the `otpauth://` URI of a new secret, its issuer, and the reading of a typed code, and `recovery_codes.rs` the recovery codes: ten of ten characters of Crockford's base32 alphabet from random bytes that the caller passes in, and the reading of a typed one, in either case and with any white space or hyphens, and the comparison of a typed one with the hashes of the unused ones, which gives the verification that it takes as an argument ten hashes whatever it finds, so that a test counts them (`find_open_code`); `smoke/` holds the rules of the `smoke_public_api` task: its arguments, the names of its checks, the routes that it asks for, the comparison with the OpenAPI document and its schemas, what the lists must add up to, and its report, which holds no value of an answer |
| `src/workers/`, `src/tasks/` | background workers and tasks (ADR 0016); `src/workers/delete_owned_files.rs` is the `DeleteOwnedFiles` worker, which removes the owned files that a purge left unreferenced (below, "Queue workers"); `src/workers/purge_media_trash.rs` is the `PurgeMediaTrash` worker, which deletes for good what has been in the media trash for more than 30 days, and `src/tasks/enqueue_media_trash_purge.rs` the task that only queues it, for a daily `CronJob` (below, "Queue workers"; ADR 0015 §5); `src/workers/generate_sitemap.rs` is the `GenerateSitemap` worker, which brings `/storage/sitemap.xml` up to date, with the one helper that a write of a post or a page commits with, so that a change of the sitemap queues it, and `src/tasks/enqueue_sitemap.rs` the task that only queues it, for a daily `CronJob` (below, "Queue workers"; ADR 0019 §4, ADR 0136); `src/workers/scan_media_storage.rs` is the `ScanMediaStorage` worker, which measures the uploads volume for the dashboard, and `src/tasks/enqueue_media_storage_scan.rs` the task that only queues it, for a daily `CronJob` (below, "Queue workers"; ADR 0019 §6); `src/workers/read_only_queue.rs` is the job queue of a server that starts on a read-only database (ADR 0003), whose worker waits, ever longer, until the database takes writes, because Loco's own loop would write an error line at every poll; `src/workers/queue_table.rs` sets up the job queue's table with Loco's own set-up after `db migrate` (ADR 0075), on a pool of its own whose sessions carry `lock_timeout`, so that it gives up rather than hold up the readers of the table (ADR 0076); `src/workers/migration_locks.rs` runs Loco's `db migrate` with the bound on every migration's lock wait, on the pool that Loco applies them on and no other, and watches `pg_locks` meanwhile, so that a migration that gave up is named with its lock, its table and the sessions that held it (ADR 0079); `src/workers/read_count_flush.rs` is no worker of the queue but the loop beside the two servers of `App::serve` that writes the public read counts every 60 seconds and once more at the end, with its log lines and its metric (below, "The public read counts"; ADR 0019 §6); `src/tasks/purge_login_throttle.rs` removes the rows of the sign-in throttle that no longer count (ADR 0023 §3); `src/tasks/rebuild_search_text.rs` recomputes every post's search text, `content_text`, from its stored body, by hand when `html_to_search_text` changes, rewriting only the rows whose copy is out of step and only while their body is the one it read, with no revision or activity entry, in batches bounded by posts and by bytes (ADR 0020 §2); `src/tasks/create_account.rs` makes the first admin of a fresh development or staging database, with a temporary password that it prints once, and refuses in production until the cut-over import has run (below, "The first account"; parity AUTH-09); `src/tasks/staging_seed.rs` fills an empty staging database with invented content, by hand after the go-live step, in one transaction and as the system, and never on production (below, "The staging seed"; ADR 0113); `src/tasks/orphan_sweep.rs` lists the files directly inside every registered entity image folder, without following a symbolic link, and queues `DeleteOwnedFiles` for those a day old or older, or, in a dry run, its default, reports those that the worker would remove; in every environment it lists a folder only once the import has written each of the folder's owner tables, and skips and names every other folder and then fails, and an operator runs it by hand in a backend3 pod (below, "Queue workers"; research: DECISIONS R31 (D141), R65 (D298)); `src/tasks/export_rich_text_bodies.rs` writes the stored body of every post and page, drafts, trashed rows and rows without a body included, as JSON lines into a new or empty private directory outside `media.root`, for the editor's round trip over them (`admin/scripts/editor-corpus/`, editor.md §13.4, data-migration.md V13): one `REPEATABLE READ`, `READ ONLY` transaction in bounded batches, a file of mode `0600` that gets its name only when it is whole, nothing left after a failure, and no part of a body in a message or a log line; `src/tasks/export_activity.rs` lists what people changed since an instant, content and media operations, for the person who redoes it by hand in the old admin after a reverse move, on the read-only database that the move makes: `summary.md` in the order of the work and `changes.jsonl` by time, into a new or empty private directory outside `media.root`, in one `REPEATABLE READ`, `READ ONLY` transaction and bounded batches, with no title or other content of a record in the report, a message or a log line (docs/design/cutover.md §9.2; its rules are `src/domain/activity_export.rs`'s, its reads `src/models/activity_export.rs`'s): a new resource with a history gets its place in `REDO_ORDER` there, or a test fails; `src/tasks/content_normalize.rs` brings every stored body of the posts and pages, live or in the trash, back to `S(normalise(content))` under the current policy and key (editor.md §8.3, data-migration.md §7.3): it selects a row whose tag does not verify with the current key, whose policy is older, or whose bytes are off the fixed point, writes only the policy and the tag of one at the fixed point, with no revision and, for each table with such a row, one `update` entry by the system about that table that counts those rows, which the activity log's type filter finds (research: DECISIONS R71 (D339)), and the new body of one off it, with its search text, a revision of reason `update` by the system and its entry, whose details hold the SHA-256 of the replaced bytes and the rule counts, each write a compare-and-set on the `updated_at` and the bytes that it read, so a save that came in between wins; a refused body keeps its bytes and its tag and fails the run after the other rows; `mode:dry-run`, the default, writes nothing to the database, and every run writes the replaced bytes and a diff of each body that it rewrites, or would rewrite, and `summary.json`, with the images without alt text and the wide ones of each selected row (editor.md §7.6, data-migration.md §7.2), into its report directory, the required `report` argument, a new or empty directory never inside `settings.media.root`, which the operator puts on a volume of the operator's choice that outlives the pod, for example the uploads volume, copies on the server afterwards, over the volume's mount there and not out of the pod, and then removes from that volume (research: DECISIONS R71 (D337); the maintainer answered its six readings, editor.md §8.3, "As built"); an operator runs it by hand after a policy change, a key rotation, a lost key or a restored backup, and a run that changes nothing writes no entry; `src/tasks/events_tz_report.rs` prints the Europe/Budapest wall times of the events that end on or after today's Budapest midnight, trashed ones marked (this cut and the trashed events are the maintainer's reading of "future events", DECISIONS R60 (D275)), one tab-separated line per event by id, for the two-sided tz-data procedure of ADR 0041 §3 step 5, on production after go-live, just before and right after the deploy (ADR 0118); it only reads, in a `READ ONLY` transaction, logs nothing of its own at `info`, because the log shares stdout with the report, is run with `LOG_LEVEL=warn` so that stdout holds the report alone, prints a `#` line that says it was skipped when another run holds its lock, and its output's form is `src/domain/events_tz_report.rs`'s; `src/tasks/compare_import_reports.rs` compares the `summary.json` of two runs of the legacy import for the nightly rehearsal and gate G3, reads those two files and nothing else, and names every row that differs, never a value, and fails when another run holds its lock, as only `smoke_public_api` does too (data-migration.md §11.4, ADR 0123); `src/tasks/seed_release1.rs` writes the release-1 seed once, right after the legacy import (below, "The release-1 seed"; ADR 0142); `src/tasks/smoke_public_api/` checks a running server's public API from outside, for the nightly rehearsal and gate G8 (below, "The smoke suite"): `client.rs` is its HTTP client, which can only send `GET`, `tls.rs` its connections, whose certificate checks cannot be switched off, and `suite/` the checks; `src/tasks/import_mysql/` is the legacy import (ADR 0017, `docs/design/data-migration.md`), built only with the default Cargo feature `import-mysql`, which also brings its MySQL driver; its pure parts, in `src/domain/import_mysql/`, are built in every build |
| `migration/` | Sea-ORM migrations (ADR 0009) |
| `config/` | `development`, `test`, `e2e` and `production` configuration; typed settings under `settings:`, among them `settings.staging_seed.enabled` (ADR 0113 §2: the switch of the `staging_seed` task, `false` in every file, `STAGING_SEED_ENABLED` in production's, which only staging's manifests set), `settings.sitemap.allow_without_import` (ADR 0136 §3: whether the sitemap may be written before the import, `true` only in `development`, `test` and `e2e`, `false` when missing, and refused as `true` at every other boot), `settings.admin_auth` (ADR 0006 §3, §6, §8: the TOTP key, the absolute session limit, the credential lifetimes and the admin origin, written out in every file; the admin origin is what a cookie-authenticated admin write must carry in its `Origin` header, `http://localhost:5150` locally, with development's port following `PORT`, and `HOST` in production, ADR 0044), `settings.login_throttle` (ADR 0023 §3: `account`, the failures that lock an e-mail address, the lock and its longest, and when failures are forgotten; `address`, the failures that fill the window of a client address, for IPv6 of its /64 network, and its length), `settings.password_hashing` (how many passwords are hashed at once, `auto` or a number, each up to 19 MiB of memory, which the process gives back after each hash only with the `MALLOC_MMAP_THRESHOLD_` that the `Containerfile` sets and `tests/image_data/` checks, and how long a request waits for its turn; `PASSWORD_HASHING_PERMITS` in production), `settings.rich_text` (the sanitiser's limits `max_input_bytes`, `max_nesting_depth` and `max_output_bytes`, checked at boot against the ranges of editor.md §7.2, how many bodies are sanitised at once, `permits`, 1 to 8, and how long a write waits for its turn, `wait_secs`, 1 to 20; the same values in every file), `settings.content_integrity` (the key ring of the integrity tag of every stored body, ADR 0013 §6, editor.md §8.1: `key`, base64 of at least 32 random bytes, `CONTENT_MAC_KEY` in production with no default, and `previous_key`, the key that was current before a rotation, `CONTENT_MAC_PREVIOUS_KEY` in production, empty for none; the local files hold a public throwaway key, which production refuses as either key, ADR 0034 §3), `settings.job_queue.setup_lock_timeout_ms` (how long the queue's set-up after `db migrate` waits for a lock, 2000 in every file, from 100 to 10000; ADR 0076), `settings.migrations.lock_timeout_ms` (how long each migration that `db migrate` applies waits for a lock, 2000 in every file, from 100 to 10000; ADR 0079), `settings.media` (ADR 0015 §3), whose local directories are under the git-ignored `target/media/<env>/`, and whose `serve_storage` is on only in `e2e`, and `settings.public_site_url`, the public website's address, which every link to it starts with (`src/domain/public_urls.rs`), `PUBLIC_SITE_URL` in production, with no default |
| `data/` | versioned data that tasks read in the pod; the image ships it as `/app/data/` (ADR 0045: the `Containerfile`'s runtime stage, which `tests/image_data/` checks, since GitHub Actions never builds the image). `data/import/` (`/app/data/import/`) holds the legacy import's defect resolution list, `resolutions.toml`, the default of the task's `resolutions` argument (data-migration.md §8.2; schema and validation in `src/domain/import_mysql/resolutions.rs`), and a README that says what may be committed there: ids, dates, choices and source values only, never names or content. `data/seed/release1/` (`/app/data/seed/release1/`) holds the release-1 seed: `seed.toml` and the three banners' pictures, which are other organisations' marks (`THIRD_PARTY.md`), the default of the `seed` argument of `seed_release1` (below, "The release-1 seed"; schema and validation in `src/domain/release1_seed.rs`), with a README of its own |
| `tests/` | integration, request and architecture tests (`tests/architecture.rs`, with the SQL date lint of ADR 0010 point 10 in `tests/architecture/sql_dates.rs`, the lint of ADR 0007 §5 that only the admin route table builds `/api/admin` routes in `tests/architecture/admin_mounts.rs`, the lint that the normaliser and the sanitiser walk a parsed body only through the helpers that count for their cost tests in `tests/architecture/tree_walks.rs`, the lint of ADR 0018 §1.6 that nothing reads or writes `posts.publish_at` in `tests/architecture/publish_at.rs`, and the lint that async code hashes passwords only inside `PasswordHashing::run_with`, with the hasher that it gives, in `tests/architecture/password_hashing.rs`, and the lint that a handler returns `controllers::error::HandlerResult` in `tests/architecture/handler_results.rs`, and the lint that only `row::source_rows` of the legacy import builds what the source session read of a table, which V1 and V2 compare with (data-migration.md §10), in `tests/architecture/source_reads.rs`, and the lint of ADR 0008's allowed dependencies that `src/models/`, `src/dtos/`, `src/workers/`, `src/tasks/` and, once it exists, `src/initializers/` never name `crate::controllers` in `tests/architecture/layer_imports.rs`, and the lint of ADR 0019 §4 that every function that writes a post or a page has a decision about the sitemap in `tests/architecture/sitemap_writes.rs`), the sanitiser's black-box tests (`tests/rich_text/`, a test binary of its own, because the `E2E` job and the nightly run build it alone), the `/storage` media contract suite (`tests/media_contract/`), the schema snapshot (`tests/schema/`, ADR 0009), the tz-data parity test of backend3's and PostgreSQL's Budapest midnights, with the snapshot of backend3's (`tests/tz_parity/`, ADR 0041), the expected DDL of the legacy MySQL database (`tests/fixtures/legacy/schema.sql`), which compose.yaml's MySQL source loads, the access case table `tests/fixtures/authz_cases.json` (ADR 0007 §7), which `tests/domain/authz_cases.rs` and the admin's `src/auth/authz-cases.test.ts` both run, the move case table `tests/fixtures/menu_move_cases.json` (ADR 0018 §3.4), which `tests/domain/menu_move_cases.rs` and the admin's `src/components/tree/tree-moves.test.ts` both run, the table of the fields that each admin form requires, `tests/fixtures/form_fields.json` (parity SHR-07), which `tests/requests/admin_form_rules.rs` proves on the server and the admin's `src/resources/form-fields.test.tsx` and `e2e/form-conventions.spec.ts` compare the forms with, the embed case table `tests/fixtures/embed_cases.json` (data-migration.md §7.4, N1 and N2: legacy iframes and the bytes that content-v1 stores for each), which `tests/domain/embed_cases.rs` runs on the import normaliser and the admin's `src/rich-text/embed-cases.test.ts` on the editor, the structure case table `tests/fixtures/structure_cases.json` (data-migration.md §7.4, N5b: legacy tables, paragraphs, lists, marks and white space and the bytes that content-v1 stores for each), which `tests/domain/structure_cases.rs` and the admin's `src/rich-text/structure-cases.test.ts` run in the same way, and the shared helpers of `tests/support/`, among them the safety-net checks that every admin-editable entity runs on its write methods (`tests/support/safety_net.rs`, ADR 0011; recipe 2 step 9 of the project skill), the checks that every entity with a trash runs on its delete, restore and purge and on their routes (`tests/support/trash.rs`, recipe 13), those of its history routes, or of a single record's without a trash (`tests/support/history.rs`, recipe 14) and the probe tables, accounts and session tokens of the admin route table's tests (`tests/support/admin_probe.rs`; the table's own test is `tests/requests/admin_routes.rs`, recipe 10, and its `Origin` check's is `tests/requests/admin_origin.rs`), with `ADMIN_ORIGIN`, the `Origin` that a request test sends with every write that carries the session cookie, and the session tokens placed on the app clock's timeline for the tests of the sliding refresh (`tests/support/session_refresh.rs`, recipe 7 step 4); the second pool and lock wait of the model tests that run two saves at the same time (`tests/support/concurrent.rs`); the stored version that a request test's update states, and an answer without it (`tests/support/stale_save.rs`, ADR 0064); the caches of the tests of what Loco's cache keeps, the `Null` one, the in-memory one and one that records its inserts or fails (`tests/support/caches.rs`); the role matrix harness (`tests/support/authz_matrix.rs`), which `tests/requests/authz_matrix.rs` runs over the whole admin route table: every route as each role, no role, each single grant and each all-but-one set, against its requirement and ADR 0007 §5's rule for the user editor; and the harness of the shared form and validation rules (`tests/support/form_rules.rs`; parity SHR-07, SHR-09, SHR-10, SHR-13), which `tests/requests/admin_form_rules.rs` runs over every write of that table with the registry `tests/requests/admin_form_rules/registry.rs`, and which fails on a route, a field, a column or a CHECK without an entry (recipe 12 step 11); and the registry of ADR 0011's record types (`tests/support/record_types.rs`; parity NEW-05, NEW-06, NEW-08), which fails on a type, a table, an admin route that writes or a public endpoint without a line: `tests/requests/safety_net.rs` takes a record of each through its whole life with it (`tests/support/safety_net_run.rs`), `tests/schema/audit_columns.rs` reads the audit columns, and the admin's `src/resources/safety-net.test.tsx` opens each type's trash and history (recipe 2 step 10). `tests/support/` also holds the `/api/v1` test harness (public-api.md §16, §17): the named fixtures with their soft-deleted twins (`fixtures.rs`, each fixture in a module of `fixtures/` named after its table), the response check against the served OpenAPI document (`openapi_schema.rs`), and the route samples (`public_samples.rs`), what bounds each route's list (`public_sizes.rs`) and the rules (`public_rules.rs`) of the global suite `tests/requests/public_global.rs`; recipe 3 of `.claude/skills/backend3/SKILL.md` says what each endpoint adds to them |
| `examples/media_contract.rs` | runs that suite from the command line against a running server (ADR 0015 §3, the co-mount test) |
| `deploy/media/` | the media server: its nginx configuration, which website_k8s copies without its comment lines (Verseghy/website_k8s#83), and its pinned image (`deploy/media/README.md`, ADR 0015 §1) |
| `admin/` | the admin UI: an npm project (ADR 0004, ADR 0021) |
| `docs/design/` | the design: overview, ADRs, specs |
| `docs/runbook.md` | recurring work in the admin, such as the start of the school year |
| `Containerfile`, `Containerfile.editor-check` | the two images that `.tekton/push.yaml` builds for each commit of master: backend3's, and after it the small one of the editor's check (`npm run editor-corpus`, below), with Node.js and one program file (ADR 0145) |
| `about.toml`, `about.hbs` | cargo-about's configuration and template for the licence notices of the crates in the binary, which `scripts/crate-notices.sh` writes into the image's `/app/licenses/` and checks on every PR (ADR 0042) |
| `scripts/` | repository scripts; their tests are `scripts/tests/test-*.sh`. `scripts/ci/sanitiser-outputs.sh` writes what the sanitiser makes of generated HTML to a directory, for the test of the live sink chain (`admin/e2e/sink-chain.spec.ts`, editor.md §13.6 P6) |
| `.github/workflows/` | the PR checks (`ci.yml`, `cargo-deny.yml`, `pr.yml`; ADR 0022 §3), and two workflows that only a schedule or a person starts: `rich-text-nightly.yml`, 20,000 generated bodies of each kind through the sanitiser and the live sink chain (editor.md §13.6), and `site-drift.yml`, the weekly comparison of the live site with the preview's copy of it, on the page of the one article whose number it gives (editor.md §13.7) |

## Commands

The throwaway local PostgreSQL 18 runs from `compose.yaml` on `127.0.0.1:5432`
(user `loco`, password `loco`; local values, not secrets). Its data lives in a
tmpfs, so every start begins empty. CI starts the same file, so CI, compose
and production share the image family, the major and the locale: the official
`postgres` image at PostgreSQL 18
(website_k8s@f0286dc:verseghy-website/postgres/kustomization.yaml), which is
what ADR 0020 asks of the tests, initialised with the builtin `C.UTF-8` locale
(`--locale-provider=builtin --locale=C.UTF-8`,
website_k8s@f0286dc:verseghy-website/postgres/deployment.yaml; research:
DECISIONS R13). `compose.yaml` passes those arguments in
`POSTGRES_INITDB_ARGS`, and the CI `Test` job fails unless `template1` reports
that locale. The minor may differ: production's Argo CD Image Updater follows
the 18 minor releases by itself, while `compose.yaml` pins its tag and digest
and nothing bumps them automatically, so a compose bump is a manual change.
The image also brings PostgreSQL's tz data, which the tz-data parity test
compares with backend3's: a compose bump records the image's tz data version
in the comment of `compose.yaml`, states it in its PR and passes that test,
and before production moves to an image whose tz data differs from
compose.yaml's, compose.yaml follows it to that tag (ADR 0041 §3). The test
reads the version from the image's tzdata.zi with
`pg_read_file`, which needs a superuser or a member of `pg_read_server_files`;
compose's `loco` is the image's bootstrap superuser, so a local database
with a lesser test role fails that check.

A container keeps the environment it was created with. Run in the checkout that
created it, `podman-compose up -d postgres` (or `docker compose up -d
postgres`) sees that `compose.yaml` changed the service and recreates the
container, so it picks up a change such as the locale arguments on its own;
`podman-compose up -d --force-recreate postgres` recreates it in any case.
`podman start`, `podman-compose start` or `restart`, and `up --no-recreate`
reuse the old container: one created before the locale arguments keeps the
image's default `en_US.utf8`, although the tmpfs makes initdb run again at
every start.

```sh
podman-compose up -d postgres     # local PostgreSQL with backend3_test, backend3_development and backend3_e2e
podman-compose --profile import up -d mysql  # the legacy import's MySQL source (below); the tests need it
cargo loco db migrate             # LOCO_ENV defaults to development
cargo loco start                  # http://localhost:5150; health check: GET /_ping
curl http://127.0.0.1:9464/metrics  # the metrics port of the running server (below)
cargo loco generate <thing> ...   # generate, then edit (the Loco skill lists the generators)
cargo loco db entities            # after a migration: regenerate src/models/_entities/
```

`cargo loco db entities` and `cargo loco generate model` run `sea-orm-cli`,
which the build does not install. Install the version that matches the locked
`sea-orm` (2.0.4 in `Cargo.lock`) once: `cargo install sea-orm-cli@2.0.4 --locked`.
The guardrail hook checks `sea-orm-cli` commands like the other database
commands (ADR 0024 section 4).

Do not run `cargo loco db create`: loco-rs 1.4.0 connects to the configured
database before it runs any subcommand, so `db create` fails with "database
... does not exist". compose.yaml creates all three databases instead.

Local database URLs: `postgres://loco:loco@localhost:5432/backend3_development`,
`.../backend3_test` and `.../backend3_e2e`. Tests, development and E2E refuse
any database that is not local, and a `PGHOSTADDR` in the environment that
holds an IP address other than 127.0.0.1 and ::1, which the PostgreSQL driver
may connect to instead of the URL's host (ADR 0051). Unset it in the shell; an
agent puts an empty value before the command (`PGHOSTADDR= cargo test`) or is
started without the variable, because the guardrail hook does not read `unset`
or `env -u`.

The legacy import (`import_mysql`, data-migration.md) reads a MySQL source.
Locally and in the CI `Test` job that is the `mysql` service of
`compose.yaml`, under the profile `import` (so a plain `podman-compose up -d`
leaves it out): production's MySQL 8.4 image, pinned like the PostgreSQL one,
loaded at every start with the legacy schema of
`tests/fixtures/legacy/schema.sql` and no rows, on `127.0.0.1:3306`. Its
account `loco`/`loco` (throwaway values, not secrets) has exactly the
cut-over source account's grants, `SELECT` and `LOCK TABLES` on `verseghy`.
The import refuses that database, because it has no roles
(data-migration.md §6.13). A test whose run goes through, or that needs
legacy rows, makes a database of its own in that server with
`with_legacy_rows` (`tests/tasks/legacy_rows.rs`), which also loads the
legacy roles and permissions of `tests/fixtures/legacy/access.sql`, through
the second account `loco_rows` (no password), which may write only
databases named `verseghy_test_...`. A container made before that account
existed refuses those tests; `podman-compose --profile import up -d mysql`
makes it again from the changed `compose.yaml`.
The import_mysql tests read it, so the test suite needs it running; a test
that cannot reach it fails and says how to start it. Its URL is
`mysql://loco:loco@127.0.0.1:3306/verseghy`. For a local
`cargo loco task import_mysql` that goes through, load `schema.sql` and
`access.sql` into a database `verseghy_test_<name>` of your own with the
container's own client, from the checkout that started it (or with
`docker compose`):

```sh
{ echo 'CREATE DATABASE verseghy_test_local; USE verseghy_test_local;'
  cat tests/fixtures/legacy/schema.sql tests/fixtures/legacy/access.sql; } \
  | podman-compose --profile import exec -T mysql mysql -h 127.0.0.1 -u loco_rows
```

Then set
`IMPORT_SOURCE_DATABASE_URL=mysql://loco_rows@127.0.0.1:3306/verseghy_test_local`.
Add your own legacy rows the same way; the next start of the container
empties the server, or drop the database with
`DROP DATABASE verseghy_test_local` through the same client.
In `test`, `development` and `e2e` the task refuses a source that is not
local (localhost, 127.0.0.1, ::1 or a Unix socket), the container-network
name `mysql` included (ADR 0024 §4, layer 3), and it reads only the legacy
tables of its allow-list, never the newsletter's subscriber list
(`src/domain/import_mysql/source_tables.rs`, NWS-01). It reads them in one
locked session (`src/tasks/import_mysql/session.rs`, data-migration.md
§3.3): `LOCK TABLES ... READ` over the allow-list only, the schema
fingerprint against `src/tasks/import_mysql/expected_schema.rs`, every
table's `AUTO_INCREMENT` and the refusal of a `snapshot_at` earlier than
the latest timestamp in the source. The whole run is one transaction on
the target, which `dry-run` rolls back and `apply` commits, and it first
refuses a target whose `roles` or `user_permissions` CHECK differ from the
code, or in which a table it writes holds a row (`src/tasks/import_mysql/target.rs`,
data-migration.md §4.2; the invariant below). Before any of that, and before
the task lock, it reads the resolution file of its `resolutions` argument
(by default `/app/data/import/resolutions.toml`, the image's copy of
`data/import/resolutions.toml`; give `resolutions:data/import/resolutions.toml`
for a local run) and refuses one that fails validation, naming the entry and
the field of every problem (`src/domain/import_mysql/resolutions.rs`,
data-migration.md §8.2). Each table step detects its defects from the
source rows on every run with the generic `DefectDetector`
(`src/domain/import_mysql/defects.rs`, ADR 0017 §3, ADR 0047): `apply`
stops at the first instance that the list does not cover or whose entry's
precondition does not hold, while a dry run lists every one, goes on with
the defect's proposed default and exits non-zero at its end. How a
defect's entries work is fixed per defect (`DefectId::entry_policy`, ADR
0047 §4): D10's are optional (an unlisted page is published), a D3
entry pins the index image that editors set in the source, and an N7
entry whose unchanged body no longer has an unplanned removal is listed
as no longer needed, not a problem (research: DECISIONS R38 (D161)).
The steps write their tables through one writer
(`src/tasks/import_mysql/writer.rs`): `users`, `user_roles` and
`user_permissions` from the legacy accounts, `authors` from `posts_authors`
(and, when D2 gives a post the generic author `Szerkesztőség` and the source
has no author of exactly that name, that one row more, the only row that the
import creates: `EntityTable::create`, which V1 and V2 expect through
`DOCUMENTED_CREATIONS`), `labels` from `posts_labels`, whose duplicate names
D8 merges as the resolution list says, `posts` from `posts_data`
(`src/tasks/import_mysql/posts.rs`: object galleries become arrays in
numeric key order, legacy preview tokens stay byte for byte, one of another
form than data-migration.md §6.1's refuses its row, as a title with an HTML
tag does, and a missing one is generated; D1 and D5, the post dates one day
early and the 1970 sentinel (which a draft loses, while a published post
gets the date that its entry gives), are resolved first by
`src/domain/import_mysql/post_dates.rs`; D2 and D3, a published post without
an author or an index image, by `src/domain/import_mysql/published_posts.rs`,
D2 before `authors` is written, and D3 only by the editors, in the source:
`apply` stops at such a post and a dry run leaves it out; every body goes
through the content write service, `ContentSanitising`, which normalises,
sanitises and tags it, a NULL one stays NULL (D4), and `src/domain/import_mysql/bodies.rs`
judges them before a row is written (`src/tasks/import_mysql/bodies.rs` runs
both for the posts and the pages alike): a body with an unplanned removal needs
an `[[N7-accept]]` entry, and one that the normaliser refuses refuses its
row; a changed body gets an `import_original` revision before its `import`
one, and neither can be amended later, so the label ids after D8 are handed
in first; the inline `data:` images of the bodies, which the normaliser
plans as files, are written by `src/tasks/import_mysql/inline_images.rs`
below `storage_root`, before the first row and never over another file, and
a dry run writes them into a temporary folder of its report directory
instead), `post_labels` from `posts_pivot_labels_data`
(`src/tasks/import_mysql/post_labels.rs`), `dishes`, `canteen_days` and
`canteen_day_dishes` from `canteen_menus`, `canteen_data` and
`canteen_pivot_menus_data` (`src/tasks/import_mysql/canteen.rs`: a day's
date becomes its Budapest
midnight, its audit values are Budapest wall time before the run's
`canteen_audit_local_before` and UTC from it on, a day's dishes take the
positions 0 to 2 by course, then dish id, D6's duplicate dates keep the
day that their `[[canteen_duplicate]]` entry names and drop the others
with their links, their menus side by side on the sign-off sheet only, and
D7's days, with fewer than two dishes, are listed on the sign-off sheet
with their dates and imported unchanged as exempted rows), `events` from `events_data` (`src/tasks/import_mysql/events.rs`:
the start and the end, Budapest wall times in the legacy table, become
their instants by ADR 0010 point 6, the repeated autumn hour taking summer
time and a time that the spring change skips refusing its row on its
field), `colleagues` from `colleagues_data`, whose category code
outside 0 to 4 refuses its row (`src/tasks/import_mysql/colleagues.rs`),
`pages` from the legacy `pages` (`src/tasks/import_mysql/pages.rs`: a
value in one of the three columns that the import drops stops both modes
before the first table, the name becomes the internal note where it differs
from the title, slugs stay byte for byte, one that is no address or that
several pages have refusing its rows, the bodies go the way of the posts',
and D10's pages, those that neither the legacy menu nor the website's own
templates link, are listed on the sign-off sheet and imported as published
unless their `[[page_hidden]]` entry hides them), and `menu_items` from the
legacy `menu_items` (`src/tasks/import_mysql/menu_items.rs`: the items stand
in the order that the live site serves, D9's items, those without `lft`,
first in their level and in the order in which the source stores them, so the
session reads that one table without an `ORDER BY` and nothing may sort its
rows on the way to the rule; `apply` goes on only while a
`[[menu_unpositioned]]` entry pins exactly their order; a row that breaks a
rule about the shape of the menu, such as a third level or the place number of
a sibling, stops both modes before the first table; a parent or a page that
does not exist, or a link beside the page, stops `apply` there too, and in a
dry run refuses only its row (ADR 0139), as an unknown kind or a link that a
save refuses does in both modes, and with it the items under it; `page_id`
stays on a `page_link` alone; and V9 compares the stored menu with the entries
and the source's rows):
bulk inserts with every value explicit, an `import`
revision per row, one `import` activity entry per table, also for an empty
one, the identity sequence above every id MySQL issued, the checks V1 to V3
of data-migration.md §10 (V1 and V2 against the rows that the session read
of the legacy table, less the deltas that §10 documents for it, so that a
row that a step loses fails them), V4 for every table, which compares every
column of the rows read back with the cells that the step computed from the
legacy rows and fails at once
(`src/domain/import_mysql/digests.rs`; the writer takes no row without
those cells and refuses a step that leaves a column out), V11 for a step
that hands over the legacy values of its times (a `TimesPlan`, for `users`,
`posts`, `dishes`, `canteen_days`, `events`, `pages` and `menu_items`), which
reads every stored start, end, day and audit instant back
and fails at once unless it gives back the legacy value to the second, or,
for a post whose date D1 or D5 changes, the signed day
(`src/domain/import_mysql/times.rs`), and V7, which looks below
`storage_root` for every file that a row names in a column of `FILE_OWNERS`
and fails either mode after the last table, naming every missing one. A
save-time rule that an imported row may break is a named `Exemption`
(`src/domain/import_mysql/tables.rs`, data-migration.md §4.3): the row is
imported and listed in the report. A join table gets its rows, its activity
entry, V1 and V4. Once the posts and once the pages
are written, V5 and V6 read every body of the table back and compare it with
the legacy one (`src/domain/import_mysql/body_checks.rs`): its bytes, its
DOM, its text with the exceptions that §10 names, its character references and
no-break spaces, and none of the legacy markup of
`src/domain/import_mysql/legacy_markup.rs` left. They have a reader of their
own and never call a rule of the normaliser, and a failure, which stops
`apply` right there, names the row and the kind of difference, never a word
of the body. After the last table, V8 asks the target for the rows that
break one of six invariants (`src/domain/import_mysql/invariants.rs`), and a
broken one fails either mode at the end of the run, and so does V15
(`src/domain/import_mysql/media_addresses.rs`), which holds the address that the
public API makes of every stored picture and file to the one that backend2 made
of the legacy row: backend2's rule is written out a second time there on
purpose, so never replace it by a call of `domain::public_media`. The foreign
keys, unique indexes and checks need no query, because PostgreSQL checks each
as a row is written: `tests/tasks/import_invariants.rs` fails on a constraint
of an imported table that is `NOT VALID`, `NOT ENFORCED` or deferrable. The
accounts step
(`src/tasks/import_mysql/accounts.rs`) first checks the legacy accounts,
roles and permissions as a whole, which stops both modes, and ends with V10
and V3 of the sequence of `roles`;
no message or report shows an account's name, address or hash, or a digest
of one account. A row that a
constraint or a kept field rule refuses, a NULL for a `NOT NULL` target
column included, stops `apply` with its table, id and rule; a dry run leaves
it out, lists it and fails at its end. A legacy value that cannot be read
(§5.3: invalid UTF-8, U+0000, a `tinyint(1)` other than 0 or 1, a row id out
of range), and a post's gallery of a shape that §6.1 does not know, stop
both, once the rows of every table are decoded (`row::Unread`), so that one
run names every such row: the first 50, then a count. A value of a form that
§6 does not describe and no other rule refuses, so far an index image that is no `index/<32 hex>.<ext>`, stops
`apply` before its first table and is collected by a dry run
(`UnknownShape` in `src/domain/import_mysql/shapes.rs`).
Every run writes `report.md`, the editors' sign-off sheet `signoff.md`
(in Hungarian; ids, live-site paths and proposed resolutions only, for
D1 and D5 the post's current date, for D7 the day's date, and D6's menus
side by side, the dish names that the live site shows; then, by id, live-site
path and number only, the posts and the pages whose body still names the dead
host and those with images without alternative text (ADR 0114, ADR 0138);
`src/domain/import_mysql/signoff.rs`) and `summary.json` into the report
directory, and beside them `posts.diff` and `pages.diff`, a unified diff of
every body that the normaliser changed
(`src/domain/import_mysql/body_diffs.rs`). These two hold the text of drafts:
nobody copies them out of the pod, and no line of them may reach the report,
stdout or a log line.
`summary.json` also holds the digest of every row by its id, but for the
accounts, whose tables are sealed (data-migration.md §11.3), the result of
every check V1 to V12 and V15 in one list, where one that did not run never
looks like one that passed (`src/domain/import_mysql/checks.rs`), and the Shapes
part (`src/domain/import_mysql/shapes.rs`): how often each data shape of ADR
0019 §2 occurs in the source, and the legacy ids of the rows that took a
fallback branch of a transform. A row added to that table of the ADR needs a
`ShapeClass` with a counter, a row with the shape in
`tests/tasks/import_determinism.rs`, and a fixture and a test in the second
table of public-api.md §17.2, or `tests/domain/legacy_shape_table.rs` fails.
What the public API answers for an imported shape is
`tests/tasks/import_public_api.rs`: it imports one source with every row of
§17.2 once and asks for the exact answers, so a new row in either table of
§17.2 that names this test gets its legacy row, its question and its expected
answer there. The
`compare_import_reports` task
(`src/tasks/compare_import_reports.rs`, rules in
`src/domain/import_mysql/compare.rs`; in every build) compares the reports
of two runs and names the rows that differ (§11.4):
`cargo loco task compare_import_reports a:<report directory> b:<report directory>`
exits with 0 and prints a line that starts with `EQUAL` for an equal pair
only. A run that finds its lock held prints `SKIPPED` and fails, unlike
every other task but `smoke_public_api` (ADR 0123). A value that two runs
over one source may store differently, such as a new random token, needs a
line in `RUN_COLUMNS` (`src/domain/import_mysql/digests.rs`) and in §11.2,
or `tests/tasks/import_determinism.rs` fails.

Uploaded media go below `settings.media` (ADR 0015 §3): locally
`target/media/<env>/public` (the served tree), `tmp` (upload staging) and
`trash`, all git-ignored. Create the root once,
`mkdir -p target/media/development/public` (or `e2e`): without it every
upload is refused before its body is read and the media library answers
`500`, as in production before the volume is mounted; the staging directory
and the entity image folders are created on the first upload.
Tests make a media volume of their own below `target/tmp`
(`tests/support::TempMedia`). Request bodies may be 128 MiB
(`server.middlewares.limit_payload`), the admin API's JSON bodies 4 MiB.

To start the development database over, recreate it: `podman-compose down`,
then `podman-compose up -d postgres`, which starts all three databases empty
(the tmpfs), then `cargo loco db migrate`. Never use `db truncate` or
`db reset` for this; the guardrail hook blocks both. `App::truncate` never
empties `users`, `activity_log` or `revisions`: the two history tables are
append-only and reject `TRUNCATE` (ADR 0011 §5), and they reference
`users`, so none of the three can be truncated on its own. It leaves the
accounts' `user_roles` and `user_permissions` with them, and `roles`, which
only the migration seeds.

The admin UI (`admin/`, Node.js LTS major in `admin/.node-version`):

```sh
cd admin
npm ci                 # install exactly what package-lock.json pins
npm run dev            # Vite dev server; proxies /api to http://localhost:5150
npm run build          # writes admin/dist, which backend3 serves at /admin, with its licence notices (licenses.txt, ADR 0038) and a .br and .gz copy of each text file (ADR 0055)
npm run lint           # ESLint
npm run format:check   # Prettier; `npm run format` rewrites what it names
npm run typecheck      # tsc -b --noEmit, which also checks the generated bindings
npm test               # Vitest unit tests (vitest run)
npm run test:browser   # the paste and editing surface tests and the round trip of the import's outputs in Chromium, Firefox and WebKit (Vitest browser mode; Playwright's browsers first)
npm run editor-corpus -- <directory>  # the editor over the bodies that the task export_rich_text_bodies wrote there (editor.md §13.4)
npm run licenses       # licence check of the production dependencies and of the packages in the editor check's program (ADR 0145)
npm run clean-room     # no @react-admin/ (Enterprise) package in package.json or the lockfile
npm run e2e            # Playwright against http://localhost:5150: the admin in Chromium, /storage, the body preview and the sanitiser's output in the public site's page in three engines
npm run site-drift -- --site ORIGIN --article NUMBER  # compares one article's page of a public site with the preview's copy of it (editor.md §13.7); scheduled weekly, no part of the gate
```

`npm run e2e` expects backend3 to be running already with `LOCO_ENV=e2e`,
serving the built `admin/dist`
(`VITE_REPORT_MISSING_KEYS=1 VITE_CLIPBOARD_RECORDER=1 npm run build`, as in
CI: the first makes any missing Hungarian string fail the run, the second adds
the development-only clipboard recorder that its E2E test drives; then, from
the repository root, `LOCO_ENV=e2e cargo loco start`, which migrates backend3_e2e
on boot, and `LOCO_ENV=e2e cargo loco db seed`, which creates the seed account,
the seed labels, authors, posts, pages, colleagues, events and canteen days below). Every admin page
but the sign-in screen needs a session, so the E2E tests sign in with that
account (`signIn` in `admin/e2e/fixtures.ts`). The password tests of `admin/e2e/sign-out.spec.ts`,
the refused version of `admin/e2e/revision-refusal.spec.ts`, the old admin's
body of `admin/e2e/revision-view.spec.ts` and the imported
body of `admin/e2e/image-alt-and-canary.spec.ts` write a state
that no admin route makes, so they also need the PostgreSQL client (`psql`)
on the PATH. They write the database that the server runs on: the
`DATABASE_URL` of the environment that `npm run e2e` runs in, which must then
be the server's, or, while it is not set, `config/e2e.yaml`'s default,
`backend3_e2e` on `localhost:5432` (`admin/e2e/database.ts`, which refuses a
`DATABASE_URL` that is not local, as the server does). So a run on a database
of its own sets the same `DATABASE_URL` for the server and for `npm run e2e`.

The E2E server also serves `/storage`, from `target/media/e2e/public`, with
the fallback router (`config/e2e.yaml`): it stands in for the backend3 host,
which has no media server beside it here. `admin/e2e/authors.spec.ts`,
`admin/e2e/posts.spec.ts`, `admin/e2e/colleagues.spec.ts`,
`admin/e2e/colleague-forms.spec.ts` and `admin/e2e/colleague-trash.spec.ts`
write their images into that directory,
and `admin/e2e/media.spec.ts`, `admin/e2e/media-rename-move.spec.ts` and `admin/e2e/media-trash.spec.ts`, the media library's tests, each in a folder of its own below `uploads/`, and `admin/e2e/diaktoll.spec.ts`, which picks an issue's PDF and cover from the library, their files.
`admin/e2e/image-alt-and-canary.spec.ts` copies an image into the folder of
its post below `uploads/posts/`.
`admin/e2e/editor-library.spec.ts` picks its PDF and its image from a folder of
its own below `uploads/`.
`admin/e2e/banners.spec.ts` writes the one image that its banners name, which
it never removes, so that a banner left by an interrupted run keeps it.
`admin/e2e/dashboard.spec.ts` makes a folder of its own there, which
`backend3-cli task enqueue_media_storage_scan` then measures: the test runs the
debug build that the server was started from (`admin/e2e/backend3-cli.ts`).
`admin/e2e/storage.spec.ts` writes its files there too and opens them in
Chromium, Firefox and WebKit (editor.md §13 P9, §16.1), and
`admin/e2e/body-preview-engines.spec.ts` shows hostile bodies in the body
editor's preview in the same three (editor.md §12.2), as
`admin/e2e/revision-view-engines.spec.ts` does in the history panel (§12.3;
its images are in a folder of its own below `uploads/`), so the browsers come
first:
`npx playwright install --with-deps chromium firefox webkit` (CI's jobs run it
through `scripts/ci/install-browsers.sh`, which puts a time limit on a slow
Ubuntu mirror). Playwright's WebKit needs Ubuntu's libraries; on another
distribution, run the `engine-webkit` project inside the official Playwright
image of the locked version (`mcr.microsoft.com/playwright:v<version>-noble`)
with the host network.

### The seed account

`cargo loco db seed` (`Hooks::seed` in `src/app.rs`) creates one invented
account, `SEED_ACCOUNT` in `src/domain/seed.rs`: „Próba Adminisztrátor”,
`seed-admin@example.org`, password `public-throwaway-seed-password`, with the
`admin` role and so every permission (ADR 0007 §2). To sign in locally, run
`cargo loco db seed` once against the development database, then
`cargo loco start` and `npm run dev`, and sign in with it. The password is
published on purpose and protects nothing: no hash of it is committed (the
seed hashes it with Argon2id when it runs), and only the local development,
test and e2e databases ever hold the account. A second seed leaves an
existing account with that address exactly as it is, its roles included, so
an account seeded before the roles existed keeps none; to start over,
recreate the database. `admin/e2e/seed-account.ts` holds the same values for
the E2E suite, and `tests/seed/mod.rs` fails when the two differ.

The seed also creates 30 invented labels, `SEED_LABELS` in the same file,
which the E2E suite pages through and sorts (`admin/e2e/labels.spec.ts`):
more than one page of 25, colours that six labels share, and ADR 0020's ten
words. A label whose name a live label already has, but for case, is left
out, so a second seed adds nothing. They carry no revision and no activity
entry, as the account carries none: only the local databases ever hold
them. `admin/e2e/seed-labels.ts` holds the same list, which
`tests/seed/mod.rs` checks too.

The seed's six invented authors, `SEED_AUTHORS`, come the same way, for
`admin/e2e/authors.spec.ts`, with `admin/e2e/seed-authors.ts` as their copy.
One of them names an image that the seed does not write, so a development
list shows it as a missing image; the E2E test writes the file itself. The
seed's five invented posts, `SEED_POSTS`, come the same way, for
`admin/e2e/posts.spec.ts`, with `admin/e2e/seed-posts.ts` as their copy; the
published ones share one such image. The four invented pages, `SEED_PAGES`,
are for `admin/e2e/pages.spec.ts`, with `admin/e2e/seed-pages.ts` as their
copy, which also holds the slug that the server makes from each title.
The seven invented colleagues, `SEED_COLLEAGUES`, are for
`admin/e2e/colleagues.spec.ts`, with `admin/e2e/seed-colleagues.ts` as their
copy: two names start with the exact „Dr. ” that the name order leaves out,
one with a „dr. ” that it keeps, and one colleague names such an image,
`SEED_COLLEAGUE_IMAGE`.
The six invented events, `SEED_EVENTS`, are for `admin/e2e/events.spec.ts`,
with `admin/e2e/seed-events.ts` as their copy, which holds their starts and
ends as the Budapest wall times that the admin API sends: two start at the
same time, some in summer time and some in winter time, and one is a
whole-day event, 00:00 to 23:59.
The five invented canteen days, `SEED_CANTEEN_DAYS`, with the invented dishes
they name, are for `admin/e2e/canteen-days.spec.ts`, with
`admin/e2e/seed-canteen-days.ts` as their copy, which holds their dates and
days of the week as the admin API sends them: their dates are in neither the
date order nor its reverse, some in summer time and some in winter time, one
is a Saturday, one has only two dishes, and one has two main dishes with the
soup between them in its slots, the later of which an earlier day created,
so that its lower id cannot pass for the slot order. A day whose date a live
day already has is left out, and a dish is the live one with its name and
course when there is one. The week view's test,
`admin/e2e/canteen-weeks.spec.ts`, reads three weeks of them: 2026-W53
holds no seeded day, 2027-W01 only its Monday, 2027-01-04, and 2026-W43
the Saturday 2026-10-24 with exactly its soup and main dish, and its save
writes its own days only in a random week of 2030 to 2039. The week
editor's keyboard test, `admin/e2e/canteen-week-keyboard.spec.ts`, writes
its days in a random week of 2028 or 2029. A seed day added in one of those
weeks changes what these tests expect.

Public-safety rule 1 allows the password in three files only: this one,
`src/domain/seed.rs` and `admin/e2e/seed-account.ts` (ADR 0040 §5, which
amends ADR 0034 §2; research: DECISIONS R24 (D120)). Anywhere else, a test or
a design doc included, name it by `SEED_ACCOUNT` and do not copy it. The
exception holds only while production refuses every seed, through the two
refusals below: a change that would let a seed reach production or staging
needs the maintainer's answer first.

The seed never reaches production or staging, which both run
`LOCO_ENV=production`. Production holds no account before the cut-over
import, which refuses to run once `users` holds a row (data-migration.md
§4.2), and its first accounts come only from that import (ADR 0006 §4). A
production seed would leave a known account there and block the import
(ADR 0040; research: DECISIONS R9 (D10)). Two refusals keep it out:

- the CLI pre-check (`src/domain/cli_guard.rs`) refuses every `db seed` in
  production, with or without `--reset`, `--from`, `--dump` or
  `--dump-tables`, before anything loads or connects (`--dump` would write
  every table, password hashes included, to files);
- `Hooks::seed` itself refuses every environment but development, test and
  e2e (`domain::seed::check_environment`), whatever started it.

### The first account

The `create_account` task (`src/tasks/create_account.rs`, parity AUTH-09)
makes the first admin on a fresh development or staging database, where no
account yet holds `edit users` to create one in the admin („Felhasználók”).
Production's first accounts come only from the cut-over import (ADR 0006
§4); before it, the task refuses there (below).

```sh
cargo loco task create_account email:<e-mail address> "name:<name>" role:<writer|secretary|supervisor|admin>
```

It creates an active account with that one role and a temporary password,
16 characters without look-alikes, which it prints once, to stdout, and
never into a log line. The password opens only the forced password change,
and only until `admin_auth.temp_password_ttl_secs` after the run (72 hours
in every committed configuration). The task writes the account's
revision 1, which holds the role, its `create` entry and its
`temporary_password_issued` entry, all by the system. The system has no
account, so the temporary password has no issuer: the sign-in asks nothing
of an issuer's rights, only what it asks of every account and the expiry
(ADR 0070 §1, §2). The task runs under its task lock (ADR 0016 §4) and
never changes an existing account. It refuses an address that an account
already has (one in the trash included), a role other than the four, a name
or an address that the user editor would refuse, an argument given twice
and any other argument, and each refusal names its argument and writes
nothing (`src/domain/create_account.rs`). If the password expires unused,
recreate the database and run the task again, or have another admin issue
a new one. If the task says that its commit was not confirmed, run it again
with the same arguments: when it refuses the address as taken, the account
exists and the password that the first run printed is its password.

In production, which staging also runs as, the task refuses while the
activity log holds no `import` entry, because an account made before the
cut-over import makes that import refuse (data-migration.md §4.2; the
invariant below). On a staging database that will not get its rehearsal
import before it is recreated, add `before_import:yes`: the account then
stands in the import's way until the database is recreated. On a staging
that gets made-up content, run it after the `staging_seed` task ("The
staging seed", below), which refuses a database with an account. Every other
environment but development, test and e2e is held to the same guard. Once
the import has run, the task creates an account in production as anywhere
else, though an `edit users` holder in the admin stays the usual way. Run
the task in a backend3 pod by hand, in an interactive `oc exec` session
rather than as a Job, so that the password reaches that terminal only and
no pod log holds it.

### The smoke suite

The `smoke_public_api` task (`src/tasks/smoke_public_api/`) checks a running
backend3 from outside, through `/_readiness` and `/api/v1` alone
(docs/design/cutover.md §5.2 has its arguments, its checks and what it asks
of the server). The nightly rehearsal runs it on staging, and gate G8 once on
production; agents run it against local servers only:

```sh
cargo loco task smoke_public_api base_url:http://localhost:5150 \
  media_base_url:http://localhost:5150/storage report:<a new directory>
```

It exits with 0 when every check passed, and for nothing else: a check that
had nothing to look at is `NOT RUN` and fails the run, as a run does that
finds its lock held (ADR 0143). It can send `GET` only, follows no
redirect and cannot be told to accept a bad certificate. Its output, its log and its
report hold names of checks, counts, routes, status codes and ids of posts,
never a value of an answer: a new line of it keeps that rule
(`src/domain/smoke/report.rs`), and
`tests/tasks/smoke_public_api/mod.rs` looks for every text of the fixtures in
the output of a run in which most checks fail. A new public route gets
its smoke check (recipe 3 of `.claude/skills/backend3/SKILL.md`).

### The staging seed

The `staging_seed` task (`src/tasks/staging_seed.rs`, ADR 0113) fills an
empty, migrated staging database with invented Hungarian content, so that
the admin and the website can be clicked through there after the go-live
step has removed the rehearsal's real data (docs/design/cutover.md §5.2).
An operator runs it by hand in staging's backend3 pod, and nothing else runs
it. It is never for production, and it has nothing to do with `db seed`,
which stays refused there (above).

```sh
backend3-cli task staging_seed confirm:<the host name of this backend3's own address>
```

Four guards refuse, each by itself, and each refusal says what to fix and
writes nothing (ADR 0113 §2):

- `settings.staging_seed.enabled` is off. It is off in every committed
  configuration; only staging's manifests set `STAGING_SEED_ENABLED=true`.
- One of the configured addresses (`HOST`, the admin origin,
  `PUBLIC_SITE_URL`, `MEDIA_PUBLIC_BASE_URL`) holds production's name, or is
  one that cannot be told from production's, such as an IP address.
- `confirm` is missing or names another host. The refusal does not print the
  right one.
- A table that the import writes, or that holds release-1 content, holds a
  row or does not exist. The task looks under a lock, in the transaction that
  writes.

Never weaken one of them because the others are there. The compared name is
`PRODUCTION_NAME` in `src/domain/staging_seed.rs`, the one host name in the
code. Never write staging's name into this repository.

The content is in `src/domain/staging_seed/content.rs`. It is invented and
says so: no real person, no text of the live site or of the legacy database,
and links to `example.org` only. It goes through the models and the
sanitiser of an editor's save, so every record has its revisions and its
activity entries, all by the system. A run is one transaction, and one that
fails leaves neither a row nor a picture (ADR 0113 §4 has the exceptions).
Events, partner banners, Diáktoll issues, the site settings and the media
library stay empty. To fill staging again, recreate and migrate its database
and empty its uploads volume: the pictures of the run before stay there
otherwise, and no row names them. It creates no account: run
`create_account` afterwards with `before_import:yes` (above). A new content
table belongs on `RELEASE_1_TABLES`, or on the list of exceptions in
`tests/tasks/staging_seed.rs` with a reason; that test fails until it is on
one of them.

### The pre-import invariant

Nothing writes a row into production's `users`, `activity_log`,
`revisions` or any other table that the cut-over import or the cut-over
seed writes before the cut-over import runs; staging, which also runs
`LOCO_ENV=production`, holds the same until its rehearsal import. The
cut-over seed is the release-1 seed of ADR 0019 §5 (the partner banners,
the site settings and one Diáktoll issue), which the `seed_release1` task
writes after the import (below, "The release-1 seed"). The maintainer
accepted this invariant on 2026-10-25 (research: DECISIONS R9 (D10)).

The import relies on it for the tables it writes: it never merges into
existing data, so it refuses a target in which any of them holds a row,
and names the first (data-migration.md §4.2; `IMPORT_TARGET_TABLES` in
`src/domain/import_mysql/target.rs`, which lists them with the entity
tables of data-migration.md §6). `roles` is the one exception: its
migration seeds it, and the import only reads it. The seed's own tables
are not on that list, because the import does not write them; the
invariant keeps them empty all the same. `public_read_counts` is not on it
either and needs no guard: neither the import nor the seed writes it, and
before the import there is no post and no page that a read could count for.

So code that could write such a row in production refuses to before the
import, or never runs there: every `db seed` is refused in production (the
two refusals above), the `create_account` task refuses there until the
activity log holds an `import` entry, unless its operator passes
`before_import:yes` (above, "The first account"; `ImportGuard` in
`src/domain/create_account.rs`), the 30-day clean-up of the media trash
leaves an item that no entry lists alone until then (its other entries are
about an item that already has one; `leftover_step` in
`src/domain/media_trash.rs`), the `staging_seed` task never runs in
production (above, "The staging seed"), the `seed_release1` task refuses in
every environment until the activity log holds the import's entry of every
table that the import writes (below, "The release-1 seed"), and a change
that would let anything else write one there (an account, an activity
entry, a revision, a seed record) needs a guard of its own in the same PR.
The `content_normalize` task writes an entry or a revision only when it
changes a row of `posts` or `pages`, two tables of the import that the
invariant keeps empty until the import has run (its entry for the new tags of
a table is about that table, not a record, but it is written only after the
run gave at least one row of that table a new tag), so before the import it
reads no row and writes nothing; `tests/tasks/content_normalize.rs` runs it on
an empty database. A run without its `report` argument is refused before it
reads anything. To start a database over, recreate it (the commands above);
never empty these tables in place.

The uploads volume's served tree, `media.root`, has a rule of the same kind:
until the cut-over window freezes the old admin, the old admin still writes
that tree and the old site still links its paths, so backend3 writes nothing
there: no entity image, none of the media library's writes (an upload, a
new folder, a rename, a move, and the delete into the media trash and the
restore from it) and no sitemap; release 1 rewrites no link, and before the
import the reference check finds no record to warn about or to refuse for
(cutover.md §2, "backend3 writes nothing into the served tree before the
freeze"). In production it follows from the invariant for the entity images
and the media library, because each of their writes needs a signed-in
account; code that would write files there without one (a task, or a worker
that a CronJob queues, such as the sitemap's, which writes nothing until the
activity log holds the `import` entries of `posts` and `pages`: ADR 0136;
research: DECISIONS R9 (D54)) needs a
guard of its own in the same PR. `staging_seed` is such a task, because it
stores the pictures of its posts; its guards are the four of ADR 0113 §2.
`seed_release1` is another, because it stores the partner banners' pictures;
it stores them only after its proof of the import.

### The release-1 seed

The `seed_release1` task (`src/tasks/seed_release1.rs`, ADR 0142) puts what
the public site has in its code today into the release-1 tables: three
partner banners with their pictures, the site settings and one Diáktoll
issue, and no notice (ADR 0019 §5). It runs in the cut-over window and in
each nightly rehearsal, right after the import, by `oc exec` in the running
backend3 pod (docs/design/cutover.md P14, §5.2, phase 4):

```sh
backend3-cli task seed_release1 report:<the import's report directory>
```

`seed:<directory>` names other seed files than the image's
`/app/data/seed/release1`. The task writes `release1-seed.json` into the
report directory, with counts only, after its commit; it is what tells a
finished run from one that found the task lock held, since both exit with 0.
It never touches the import's `summary.json`, but reads it: a directory
without the report of an `apply` run that ended well, such as the dry run's,
is refused before anything is written.

- **After the import only**, in every environment: the activity log must hold
  the import's entry of every table that the import writes. The seed writes
  `import` entries itself, so one of its own must never pass for the import's.
  Keep its tables apart from those that another guard names.
- **Once, and over nobody's work.** Its tables must hold neither a row, the
  trash included, nor an entry in the activity log. Its own untouched rows
  are left as they are, with nothing written. Anything else, and any notice,
  refuses and names the table.
- **As the importer.** The rows go through the checks and the models of an
  editor's save by `Actor::Import`: one `import` revision each, and one
  `import` entry per table instead of one per record
  (`revisions::record_save_or_seed`).
- **All or nothing.** One transaction under the task lock. The pictures are
  stored before the rows, byte for byte and never over another file
  (`src/models/media_library/shipped.rs`), so a run that fails can leave
  pictures that no row names; run it again, and it goes on with them.

What may be in the seed files is in `data/seed/release1/README.md`;
`tests/image_data/` holds the directory to that list, the values to the
task's own validation and the pictures to their checksums. After the go-live
the editors change this content in the admin, and nobody runs the task again:
the PR that removes the importer removes it too (data-migration.md §13 item 9).

## Rust dependencies

Every requirement of the workspace is declared once, in
`[workspace.dependencies]` of the root `Cargo.toml`, with a comment that says
why it is there. The crate that uses it inherits it with
`<crate> = { workspace = true }`, adding only the `features` or the
`optional = true` that this crate alone needs. Dependabot rewrites no other
table of the root manifest, so a requirement in backend3's own dependency
tables would get every update beyond it as a Cargo.lock-only PR that fails
every `--locked` job. `migration/` inherits as well, so that each requirement
and its reason live in one place and the two crates cannot drift apart. Write
the workspace entry with bare keys, `<crate> = "<requirement>"` or
`<crate> = { version = "<requirement>", ... }`: Dependabot does not find a
dotted or quoted key. `scripts/ci/check-workspace-deps.sh` (the `Toolchain`
job) rejects a requirement declared anywhere else, or written in a form that
Dependabot does not find, and says how to fix it. The steps are recipe 5 of
`.claude/skills/backend3/SKILL.md`.

`.cargo/config.toml` passes `--cfg ammonia_unstable` to the compiler in every
build; the sanitiser needs it to read ammonia's tree (editor.md §7.4). A
`RUSTFLAGS` variable replaces that flag, and the build then fails in
`src/domain/rich_text/sanitize.rs`: leave the variable unset, or add the flag
to it. Cargo reads the file from the working directory, so run it inside the
repository.

Every image ships the licence notices of the crates in the binary
(`/app/licenses/`, ADR 0042). `scripts/crate-notices.sh` writes them with
cargo-about in the Containerfile's rust stage, and the required
`cargo-deny check bans licenses sources` job runs it on every PR, so a
dependency change can fail it: when a crate's own licence file would give
way to the standard text of its licence, or a file that `about.toml`
clarifies has changed, the script prints the file's SHA-256 for its
clarification there; read the file before you add or renew one. Run it
locally with `bash scripts/crate-notices.sh --out target/licenses` (into a
missing or empty directory). It needs the cargo-about version that the
Containerfile pins (`ARG CARGO_ABOUT_VERSION`): its Linux musl release
binary, or `cargo install cargo-about@<version> --locked --features cli`.

## Migrations

Schema changes are forward migrations in `migration/` (ADR 0009), which
production's migrate Job applies with `backend3-cli db migrate` before every
sync. sea-orm-migration runs each one in a transaction of its own, with its
row in `seaql_migrations`, so do not turn that off with `use_transaction`
until a decision on online schema changes allows it (ADR 0079 §5 and its
follow-up work; `tests/workers/migration_locks.rs` fails on it, and is the
test to change then). Until a rollout has ended,
the old pods serve on the migrated schema, so a migration keeps the previous
image working.

A migration asks for locks on the tables it changes (`SHARE ROW EXCLUSIVE`
on a table that a new foreign key points at, `ACCESS EXCLUSIVE` for most
forms of `ALTER TABLE`), and every statement that conflicts with its request
waits behind it. So every migration that `db migrate` applies waits at most
`settings.migrations.lock_timeout_ms` (2000 in every configuration) for each
lock (ADR 0079): `src/bin/main.rs` runs the command through
`src/workers/migration_locks.rs`, which marks the process, so that
`App::load_config` adds `lock_timeout` and the migrator's own
`application_name`, with the process id, to `database.uri` in that process
only (`src/domain/migration_locks.rs`). A
migration that waited in vain rolls back, the ones before it stay applied,
and the command exits with 1 and an error that names the migration, the lock,
its table and the sessions that held it, which the module reads from
`pg_locks` while the migrations run; the next `db migrate` applies it. Never
put a `lock_timeout` or a `statement_timeout` into a configured URI: the
server's and the queue's pools would get it too (ADR 0076). `db down`, a
start's `auto_migrate` and a migration that holds its locks for long (a table
rewrite, an index built without `CONCURRENTLY`, a large backfill) are not
bounded (ADR 0079 §5); a rollback of the schema runs the newer image's
`db down` in production, so it runs only while no `pg_dump`, backup or other
long transaction holds the tables it changes (ADR 0079 §4). The tests of the
bound hold a table as the queue's
tests do, with `tests/support::wait_for_lock_request` and
`LockRequest::Table`.

Autovacuum and a plain `VACUUM` never truncate `activity_log`, `revisions`,
`login_throttle_accounts` and `login_throttle_addresses`, nor their TOAST
tables; only an operator's `VACUUM (TRUNCATE true)` does. They carry
`vacuum_truncate = false` and `toast.vacuum_truncate = false`
(`migration/src/m20261221_090000_no_vacuum_truncate.rs`, whose module
documentation gives the reasons per table and for the tables left alone). A
truncation holds an `ACCESS EXCLUSIVE` lock on the table, which every
sign-in or every write would wait behind for as long as the truncation
takes, and each of these tables empties its last pages in normal use,
through inserts that roll back and the throttle's deletes. A TOAST table
reads only its own `toast.` parameter, and PostgreSQL keeps that parameter
only on a table that has a TOAST table: on one without, `ALTER TABLE ...
SET` drops it without an error, and a TOAST table that a later
`ADD COLUMN` creates starts without it, so a migration that gives such a
table its first column of a variable-length type sets
`toast.vacuum_truncate = false` again. Setting or resetting either
parameter takes a `SHARE UPDATE EXCLUSIVE` lock, which no reader or writer
waits for, so a migration that gives a new table on the same path both
parameters stays within the bound above.

## Queue workers

Background jobs run on Loco's Postgres queue, inside the web process
(`start --server-and-worker`, the image's default command), never with
`tokio::spawn`. The test and e2e configurations run them inline
(`workers.mode: ForegroundBlocking`), so `perform_later` returns the job's
own outcome (ADR 0016 §3). Every worker keeps the rules of ADR 0016 §3:
idempotent, small arguments, a failure returned as an error and never a
retry loop. Recipe 9 of `.claude/skills/backend3/SKILL.md` adds one.

The development configuration queues jobs as production does
(`workers.mode: BackgroundQueue`), and a plain `cargo loco start` serves
HTTP only: its jobs wait in `pg_loco_queue` and never run, so a local
purge leaves its files in place. Run `cargo loco start --server-and-worker`
locally to serve and run jobs in one process, as the image does, or run
`cargo loco start --worker` beside the server; `cargo loco jobs dump
--status queued --folder target/jobs` shows what waits.

Loco creates the queue's table, `pg_loco_queue`, with its own set-up, which
every start runs and which `backend3-cli` runs right after a `db migrate`
that Loco ran without an error (`src/workers/queue_table.rs`, ADR 0075): a
recreated and migrated database has the table before any start, so a
running server's `/_readiness` and the `jobs` commands work again without a
restart. No migration creates or changes the table, and nothing else copies
its DDL. The configuration decides, as for a start: one without a queue
(test, e2e) gets no table, and the set-up never empties the queue, whatever
`queue.dangerously_flush` says. A second `db migrate` changes nothing. When
the set-up fails, the migrations stay applied, the command exits with 1 and
says why, and the next `db migrate` or start sets the table up once the
cause is fixed.

Loco's set-up takes an `ACCESS EXCLUSIVE` lock on `pg_loco_queue` every time,
even when it changes nothing, and while it waits for that lock every reader
of the table, `/_readiness` among them, waits behind it. So the set-up after
`db migrate` waits at most `settings.job_queue.setup_lock_timeout_ms` (2000
in every configuration) for its locks, the advisory lock of another
process's set-up included, and then gives up once, with an error that names
the lock and who may hold it (ADR 0076). The bound goes into the
URI of the set-up's own pool as libpq's `options` parameter
(`src/domain/queue_setup.rs`), never into `queue.uri` of a configuration:
that pool is the workers' and the readiness ping's too, and their
statements must not fail on a lock wait. A start's set-up stays Loco's. A
test that holds the table to show this reads `pg_locks` to act while the
set-up waits (`tests/support::wait_for_lock_request`), racing the set-up or
the read that it watches in a `tokio::select!`, so that one that ends before
it is seen fails with its own message rather than on a timeout. A test that
must bring another session in before the bound runs out stages that again
when a busy machine was too late for it (`tests/support/staged.rs`).

- **File jobs.** ADR 0016 §3 has a job record its outcome on the row it
  works on. A job whose work is files has no such row: `DeleteOwnedFiles`
  runs after a purge removed its row, and `PurgeMediaTrash` and
  `GenerateSitemap` work on files that no row describes. Their
  outcome is the state of the files: the unreferenced files are gone, the
  trash keeps nothing older than 30 days but what a record still needs, the
  sitemap is up to date. (`ScanMediaStorage` only reads the files, and its
  outcome is a row: "The media storage" below.) A failed `DeleteOwnedFiles`
  or `PurgeMediaTrash` leaves orphans, files that nothing refers to, which
  ADR 0011 §6 counts as harmless, and never a row that refers to a missing
  file. A failed `GenerateSitemap` leaves the last whole sitemap, which may be
  out of date until the next job or `jobs retry`; one that could not be queued
  after a save leaves the same, and the daily `enqueue_sitemap` repairs both.
  A failed file job
  returns an error, Loco 1.4.0 marks the job `failed` with that text
  (`jobs dump --status failed`), and the recovery is the second one that
  ADR 0016 §3 names: once the cause is fixed (the volume mounted, a folder
  that is a symbolic link replaced), an operator runs `backend3-cli jobs
  retry` (or `jobs retry --id <job id>`) in a backend3 pod, which mounts the
  volume. That is an operator procedure of the private operations
  runbook, never an automatic step. The job is idempotent, so the retry is
  safe. A job that could not be enqueued at all leaves no row to retry,
  only a log line that names its files; the orphan sweep below finds them.
- **Owned files.** An owned file is an entity image: an author's or a
  colleague's photo, a post's index or gallery image. Its entity's row
  stores its value, and only that row, live or trashed, and the entity's
  revisions refer to it; media-library files under `uploads/` are never
  owned (ADR 0011 §6). `DeleteOwnedFiles` (`src/workers/delete_owned_files.rs`)
  takes the files' paths below `media.root` and nothing else, and removes a
  file only when no row and no revision snapshot holds its stored value. A
  replaced or cleared image therefore stays while a revision shows it, and
  goes with its record's purge (parity SHR-15, MEDIA-01). An update names an
  image by its address, and only one that its record has or had
  (`models::owned_files::kept_image`, and `kept_images` for a post's gallery),
  so a file never gets a second owner or a new reference while it is being
  removed. The worker checks a file against the columns of the file-owner
  registry, `FILE_OWNERS` in `src/domain/owned_files.rs`, which every slice
  that adds such a column joins with one line, and it refuses a path whose
  folder has no registered owner. A purge collects its record's files from the
  row and from every revision with `models::owned_files::files_of_record::<S>`,
  where `S` is the entity's revision snapshot type: it reads each registered
  column from the row and from the snapshot member of the same name, so
  `S::FIELDS` lists every registered column under its own name, and it refuses
  a type that does not. It enqueues the job with `commit_then_enqueue`, which
  commits the purge's transaction first (recipe 2 step 7 of the project skill).
- **The orphan sweep.** Owned files that nothing refers to and that no job
  names stay on the volume in three cases: a purge whose `DeleteOwnedFiles`
  could not be enqueued after its commit (`AfterCommit::NotEnqueued`), an
  upload whose request was dropped after its file had been renamed into its
  folder (`src/models/media.rs`), and the legacy files that no backend1 row
  names. The `orphan_sweep` task removes them (research: DECISIONS R31
  (D141); ADR 0016 §3 names such a reconciliation task as a recovery path,
  and ADR 0011 §6 counts these files as orphans). It lists the regular
  files directly inside every folder that `FILE_OWNERS` registers
  (`posts_images/`, `posts_images/index/`, `authors_images/`,
  `colleagues_images/`), and nothing else on the volume: not `uploads/`,
  not the media trash, not the sitemap. It opens each folder without
  following a symbolic link, as the worker does, and skips and names in its
  output every directory (`posts_images/index/` inside `posts_images/`, which
  it lists as a folder of its own), symbolic link, other entry that is not a
  regular file and name that `OwnedPath::parse` refuses. Without an
  argument it is a dry run: it asks the worker's read-only check,
  `models::owned_files::is_referenced`, which files it would remove, and
  queues nothing. `apply:yes` queues `DeleteOwnedFiles` for the files in
  jobs of at most `MAX_PATHS_PER_JOB` paths, so that the worker's own check
  decides what goes; the task itself removes nothing, writes no activity
  entry, because it changes no row, and refuses every other argument or
  value by name. Its two guards: in every environment it lists a folder
  only once the activity log holds the `import` entry of each of the
  folder's owner tables, the tables whose columns `FILE_OWNERS` registers
  for it (`authors` for `authors_images/`, `colleagues` for
  `colleagues_images/`, `posts` for both posts folders), as the sitemap
  waits for the import (research: DECISIONS R9 (D54)), because until the
  import has written a table, every legacy image of its folder on the
  production volume, which backend3 mounts read-write from the media
  server's cut-over on, would look unreferenced. The import's table writer
  records that entry for every table it writes, also for one without rows
  (action `import`, the `import` actor, the table's name as `entity_type`
  and no `entity_id`; data-migration.md §5.4), and
  `models::activity_log::imported_tables` reads, in one statement, which
  owner tables have it. A folder that waits for a table is not opened: the
  output names it with the tables it waits for, and the run exits non-zero
  at its end, after the folders that it could sweep, so a database that an
  importer without the step of an owner table filled (a rehearsal from
  before that step) loses none of that folder's files. Before any import
  every folder waits. The maintainer chose this check per table over the
  first guard, which any `import` entry lifted, on 2026-12-19 (research:
  DECISIONS R65 (D298)); the `create_account` task keeps its own guard,
  which any `import` entry lifts. The owner tables come from `FILE_OWNERS`
  alone (`domain::orphan_sweep::owner_tables`), so a slice that registers a
  column joins this guard with its one line. A column of a table whose
  `import` entry no import writes would keep its folder from ever being
  swept, and two tests catch one: `domain::orphan_sweep`'s
  `every_owner_table_is_a_table_that_the_import_may_write` fails on a
  table that is not on `IMPORT_TARGET_TABLES`, and `tests/tasks/import_mysql.rs`'s
  `a_dry_run_leaves_the_target_empty_and_apply_its_activity_entries` on one
  whose step the importer does not have yet, because an `apply` commits the
  entry of every owner table. Nothing lifts the guard: tests and local runs
  write the owner tables' `import` entries first. And it leaves alone, and
  counts, every file younger
  than `domain::orphan_sweep::MIN_AGE`, 24 hours, counted from the later of
  the file's modification and status-change times against the app clock,
  because an upload's file is renamed into its folder before the endpoint's
  transaction names it. Its output gives, per folder, the tables it waits
  for, or the entries listed, those too young, those skipped with the
  reason, and then the paths that the worker would remove (dry run) or the
  jobs and paths queued (apply); a folder that it cannot list (a symbolic
  link in a folder's place) fails the run once the other folders are done,
  as a folder that waits does. An operator runs it by hand,
  `backend3-cli task orphan_sweep` and then `... apply:yes`, in a backend3
  pod (`oc exec`), which mounts the volume, and only after the cut-over
  import. A run that names a folder as waiting has not swept it and exits
  non-zero, and its error says what to do, depending on whether the
  activity log holds any `import` entry
  (`domain::orphan_sweep::ImportHistory`): before any import, run this
  release's import, which writes every owner table, then the task again.
  After an import whose importer had no step for the folder's tables (a
  rehearsal database that an older release filled), the import never runs
  again on that database (data-migration.md §4.2): recreate it and import
  it again with this release's import, then run the task, or leave the
  folder unswept, whose files stay as harmless orphans (ADR 0011 §6) while
  every run names it and fails. The procedure is the private operations
  runbook's. It has no `CronJob`: a `CronJob` pod never mounts the volume
  (ADR 0015 §3), so a
  schedule needs a slice that moves the listing into a worker first.
- **The sitemap.** `GenerateSitemap` (`src/workers/generate_sitemap.rs`)
  writes `sitemap.xml` at the root of `media.root`: the public site's fixed
  pages, the visible pages and the published posts, by the visibility rules of
  `domain::public_pages` and `domain::public_posts` that `/api/v1` reads by, so
  a change of a rule changes both (`tests/workers/generate_sitemap.rs`
  compares them over every fixture). **A write of a post or a page that can
  change the file commits with `generate_sitemap::commit_then_enqueue(ctx,
  txn, effect)`**, never with a bare `commit`, where `effect` is
  `SitemapEffect::of_post` or `of_page` of the row before and after the
  write: it queues the job after the commit when the file would say something
  else, an edit that only moves the `lastmod` included, and never fails the
  save. A write that can never change it, a purge or a new preview token,
  keeps the commit that it has; a post's purge commits with the helper that
  queues the removal of its files. public-api.md §3 lists every write with its
  answer, and `tests/architecture/sitemap_writes.rs` lists every function that
  writes one of the two tables with its decision, and with the reason where it
  never queues, and fails for one that it finds and that is not on its list. A
  run of many writes queues once at its end (`content_normalize`); the import
  queues none, and the first job after it writes the file. The task
  `enqueue_sitemap` queues the same job (`backend3-cli task enqueue_sitemap`),
  for a daily `CronJob`, as the backstop of a job that was lost. All of them
  go through `generate_sitemap::enqueue`, Loco's unique job under one key:
  while one waits, no second one is added, and a change that commits while one
  runs gets one of its own, because a running job is no waiting one
  (`tests/workers/generate_sitemap.rs` holds a run to prove it).
  Until the activity log holds the `import` entries of `posts` and `pages`, or
  `settings.sitemap.allow_without_import` is on, it logs that it waits and
  succeeds (ADR 0136), so a database that `staging_seed` filled gets no
  sitemap. `models::sitemap` reads the content and replaces the file inside
  one transaction-level advisory lock, `domain::sitemap::WRITE_LOCK`: keep
  the reads after the lock and the rename before its end, or a run that read
  an older state could write last. The file is staged in `media.tmp_dir` as
  `sitemap-<32 hex>.part`, `0644`, and renamed over the old one, a symbolic
  link included, which is never followed; the next run removes what a killed
  one staged. A file that is up to date is left alone, so that its
  `Last-Modified` and `ETag` stay. Above 50,000 addresses or 50 MiB, the limits
  of the sitemap protocol, the job fails and the last file stays; then a
  sitemap index is due.
- **The media trash's clean-up.** `enqueue_media_trash_purge` queues one
  `PurgeMediaTrash` job and touches no file, so its daily `CronJob` needs no
  volume (ADR 0016 §4). The job runs `clean_up_trash`
  (`src/models/media_library/trash/clean_up.rs`), which deletes through the
  permanent delete's own code (`trash::take_unneeded` and
  `trash::remove_purged`): the same reference check, the same order of rename,
  entry and removal. A second rule for what may go would let the two drift
  apart, so what the clean-up must not delete is refused there. An item that a
  Diáktoll issue or a partner banner still needs stays, with one warning per
  run that names its trash id and the records' ids (research: DECISIONS R81
  (D367)); it fails no job. Whatever else is in the trash folder is told by
  its name, its kind and the log (`domain::media_trash::leftover_step`; ADR
  0111, the note of 2026-12-22): what a cut-off or failed step left is
  settled, at once where the log alone tells what to do, and otherwise only
  once it is too old to be a step under way; an entry that is no item is
  logged and never removed. What a run failed on is due again on the next run,
  however soon, because `jobs retry` would otherwise end well over files that
  are still there; keep that so for every new step. Loco logs a failed job at
  `DEBUG` only, so the job's own line tells how the run ended by its level:
  `ERROR` for one that stopped early, as without the volume, `WARN` for one
  with failed items. A step that renames an item in the trash in another way
  than today's three adds its cut-off states to that function and to
  `tests/models/media_library_trash_clean_up.rs`. "Now" is the app clock,
  while the `media_delete` entries carry PostgreSQL's time and the volume the
  kernel's, so a test counts from the one that it is about. The job writes
  only in `media.trash_dir`, which the old site never served, so the rule of
  the served tree (above) asks no guard of it, while the pre-import invariant
  does, for the entry of an item that no entry lists.

## The public read counts

backend3 counts the public reads of each post and page per Europe/Budapest
day, without any personal data (ADR 0019 §6, public-api.md §15, parity
NEW-13). Four modules share the work, and each says why in its own
documentation:

- **What counts** is decided by one pure function, `counted` in
  `src/domain/read_count.rs`: a `GET` of `/api/v1/posts/{id}` that is no
  preview, or of `/api/v1/pages/{slug}`, whose final answer is `200` or `304`.
  No handler and no layer decides it again.
- **Counting** is a layer around Loco's whole middleware stack
  (`src/controllers/v1/read_count.rs`), because only there the final status is
  known: the `etag` middleware makes the `304` after the handler. The handler
  takes the `AnsweredRecord` extractor and notes the id of the row that it
  found. No header, no body and no error of an answer depends on it.
- **The counts wait in memory** (`ReadCounts` in
  `src/models/public_read_counts.rs`), one map per process behind a lock that
  is never held for I/O, bounded by `MAX_KEYS`.
- **The loop** (`src/workers/read_count_flush.rs`) runs beside the two servers
  in `serve_until`, in the same task and never with `tokio::spawn`, and adds
  the counts to the table every 60 seconds and once more when both servers have
  answered their open requests. It never ends the server, not even by a panic,
  and it adds at most two flushes of 4 seconds to the server's end. A flush
  that fails keeps its counts for the next one, logs a cause once and counts in
  `backend3_read_count_flush_failures_total`. The worker alone, a task and a
  `db` command run no loop and count nothing.

A new public route of one record is counted only when the maintainer asks for
it: it needs a `Route` and a `Resource` in `src/domain/read_count.rs`, the
resource's name in the CHECK `public_read_counts_resource_known`, its row in
the tables of public-api.md §15, and the note in its handler. A list, a search
or an archive never is. A reader of `public_read_counts` copes with an id
whose record is gone or no longer public (public-api.md §15): there is no
foreign key, and a permanently deleted record keeps its counts. The one reader
is the dashboard (`most_read` in `src/models/public_read_counts.rs`), which
starts from the records that the website shows now, so such an id is never
named. Nothing deletes
its rows today, and nothing but the flush writes them. A Rust test reads the
counts with `tests/support/read_counts.rs`, which flushes the application's
own; none waits for the interval, which is an argument of the loop. Only
`admin/e2e/dashboard.spec.ts` waits for a real flush, up to a minute.
- **The media storage.** `enqueue_media_storage_scan` queues one
  `ScanMediaStorage` job and touches no file, so its daily `CronJob`, which
  website_k8s does not have yet, needs no volume. The job
  (`models::media_storage::scan`) adds up the regular files of each folder at
  the top of `media.root`, of the files beside them and of the media trash, for
  the dashboard's section (ADR 0019 §6, the note of 2026-12-25, says what
  counts and why). It opens every folder relative to the folder that lists it,
  with `media_library`'s `FOLDER_FLAGS`, so a link is never followed, not even
  one that takes an entry's place while the scan runs: keep that, and never
  walk the volume by paths. It reads only, so neither the rule of the served
  tree nor the pre-import invariant asks a guard of it. **A sum that is not
  whole is a failure, never a figure**: a volume that is not mounted, a folder
  that cannot be read, a scan over its time bound
  (`domain::media_storage::SCAN_LIMIT`). A failed scan writes when it began,
  leaves the last good figures, and logs one line at `ERROR`; the next day's
  job or `jobs retry` measures again. `models::media_storage::store` replaces
  the figures and their time in one transaction, and never those of a scan that
  began later. One permit per process (`MediaScan`, in the shared store) keeps
  a second job waiting; two processes are kept apart by the row alone.

## Metrics

backend3 serves `/metrics`, in the OpenMetrics text format, on a port of its
own: `settings.metrics` (`binding`, an IP address, and `port`, which is never
`server.port`; 9464 in every committed configuration, `METRICS_PORT` in
development). `App::serve` runs that listener and the HTTP server together
with `tokio::try_join!`, never with `tokio::spawn`, and stops both on one
signal (ADR 0023 §9, ADR 0008). The loop of the public read counts (above)
runs beside them in the same task and stops after them.

- **The metrics port is never routed.** No Route, Ingress or proxy rule
  targets it, in any environment, and the application router has no
  `/metrics` route: on the HTTP port the path is an unknown path like any
  other. Only the hub's monitoring may reach the port, by the path that
  ADR 0112 §1 designs: the edge API server's service proxy, with a token
  whose grant names only the metrics ports (ADR 0014, ADR 0023 §9).
  `tests/requests/metrics.rs` asserts the HTTP-port side.
- **One registry per application context, never a global one.**
  `App::after_context` creates the `prometheus_client` registry, registers
  every metric family on it and stores `controllers::metrics::Metrics` in
  the shared store. Code that records a metric gets its family handle
  passed down from there. A new family is registered in that hook.
- **Scrape-time families.** Values that are read rather than recorded (the
  database pool, the job queue in `pg_loco_queue`, the process from
  `/proc/self`) are sampled by `RuntimeMetrics::refresh` at the start of
  every scrape and written by a collector on the same registry
  (`src/controllers/metrics/runtime.rs`). A source that cannot be read
  leaves its families out of that scrape and never fails it, so a missing
  family means "could not be read". A database read uses the application's
  pool, so it gets a server-side `statement_timeout` shorter than the
  scrape's own timeout (a dropped query keeps its connection until the
  server answers), and only one runs at a time.
  The queue query lives in `src/models/job_queue.rs`, because raw queries
  stay out of controllers (ADR 0008 rule 4).
- **Uploads.** An upload handler starts an `UploadRecord` with
  `media_uploads(&ctx)?.metrics.start()` and ends it with its outcome. It
  starts it before it reads the request, or, in a create that brings its
  record's image (a post's), once the fields are accepted. An upload whose
  client closed the connection counts as `abandoned`: while the body arrives,
  that is `UploadError::Disconnected`; later, the request and its record are
  dropped (`src/controllers/metrics/uploads.rs`, ADR 0023 §9:
  `media_uploads_total{outcome}`, `media_upload_bytes_total{stage}` and
  `media_image_optimisation_seconds`).
- **Sign-ins.** A handler that checks a secret behind the sign-in throttle
  takes `login_metrics(&ctx)?`, passes what `users::record_failed_sign_in`
  returned to `LoginMetrics::failure`, and refuses with
  `too_many_attempts_response`, which counts the refusal
  (`src/controllers/metrics/logins.rs`: `backend3_login_failures_total`,
  `backend3_login_locks_total{target}` and
  `backend3_login_throttled_total`). An address without an account counts
  like any other, and a reset link's lock counts as the target `account`.
- **Rich text.** The content write service counts the drift canary of
  ADR 0013 §5 itself: `ContentSanitising::check_admin_write` passes the
  report of a body that the sanitiser changed to its `CanaryMetrics`
  (`src/models/content.rs`: `backend3_rich_text_normalized_total{rule}`),
  once for each rule that removed something, or once as `unrecorded`. A
  write that sends a body through the service needs nothing more. The read
  path counts in its own families (`src/models/content_serve.rs`,
  `ReadMetrics`): `backend3_rich_text_read_resanitized_total{entity}`, every
  read of a body whose tag does not verify under the current policy, and
  `backend3_rich_text_sanitize_failed_total{reason}`, every copy that the
  sanitiser or the normaliser refused, served empty (editor.md §7.7, §8.2).
  A handler that reads a body goes through `ContentServing`, which counts
  them itself.
- **The read counts.** `workers::read_count_flush` counts every flush that did
  not write everything in `backend3_read_count_flush_failures_total`, which has
  no label. The reads themselves are in the table and never in `/metrics`,
  where each post would be a series.
- **Bounded labels.** Label values come from sets the code bounds, never
  from raw client input: the matched route template, not the request path;
  the nine standard methods or `other`; the status code, or 499 when the
  connection closed first (`src/domain/http_metrics.rs`); the five job
  states Loco writes or `other` (`src/domain/runtime_metrics.rs`); the six
  upload outcomes; `account` or `address`, the target of a sign-in lock; the
  19 removal rules of `RemovalRule::ALL` or `unrecorded`, the rule of a
  drift canary; `posts` or `pages`, the table of a read fallback
  (`ContentEntity::ALL`); the four reasons of a refused copy
  (`ReadRefusal::ALL`).
- **The names and the port are settled.** Asked to confirm the metric
  names (`http_server_request_duration_seconds` with 499,
  `db_client_connections{state}`, `loco_queue_jobs{state}`,
  `loco_queue_oldest_queued_job_age_seconds` and the standard `process_*`
  names) and port 9464, the maintainer answered "Confirm as built" on
  2026-10-25 (research: DECISIONS R15, D85). Asked to confirm the names
  of the sign-in metrics, then without a prefix, the maintainer answered
  "Prefix them with backend3_" on 2026-12-08 (research: DECISIONS R43
  (D195)). So a new family that only backend3 has takes the prefix
  `backend3_`; the names confirmed in D85 stay, and that answer did not
  rename the `media_*` families either. The hub monitoring of ADR 0112,
  which ADR 0023 planned (follow-up 5), builds its alerts on these names
  (its §4), so a rename or another port is the maintainer's decision.
- **The snapshot.** A PR that adds or renames a family updates the
  metric-name snapshot in `tests/requests/metrics.rs`, and a rename also
  updates ADR 0112 §4 (its "What must be true in code and tests").

## The request log

`controllers::request_log` writes one `info` line, "request answered", for
each request: `method`, `route` (the template or `unmatched`), `status`,
`remote_ip` and `request_id` (ADR 0023 §2, §9). `remote_ip` is the client
address of the activity log and the sign-in throttle: the rightmost
`X-Forwarded-For` value where `server.middlewares.remote_ip` is on (production
and the tests). Every other line of a request carries it in the `client` span.
The admin's static files have a line too, because the router's limits, which
the lines help to size, count those requests as well (ADR 0023 §7).
A successful health check that did not come through the router is logged at
`debug`. Never add the URI, its query or a header to the line: a token is
never logged. `tests/requests/request_log.rs` checks the line as Loco's JSON
format writes it.

Loco's own `http-request` span holds the whole URI of the request, the query
included, and is on every other line that the request logs. What a person
types into a search box, public or in the admin, reaches no log (ADR 0141), and
neither does a preview token (ADR 0023 §9), so `controllers::logger` stands in
the place of Loco's `logger` and gives it another address; the handler reads
the one that was sent:

- **The whole query is logged as `redacted`**, whatever is in it, for
  `GET /api/v1/posts/search`, for every route under `/api/admin` and for every
  address of the admin UI under `/admin`, where ra-core keeps the search of a
  list. The route decides, so a new admin list needs nothing. The path stays:
  the log says which list failed, when and with which error, and a fault that
  only one search, page or filter causes is found with the editor's help.
- **On every other path**, a query with a draft's preview `token` is logged as
  `token=redacted`. A new public parameter that carries a secret or a visitor's
  own text belongs there too.

A page's address also reaches the servers that the page asks, in the header
`Referer`. So `/admin` is served with `Referrer-Policy: strict-origin`
(`ADMIN_SECURITY_HEADERS` in `src/controllers/admin_ui.rs`; never
`no-referrer`, ADR 0044), and the access log of the media server
(`deploy/media/nginx.conf`) has no referrer.
`tests/media_contract/nginx/config.rs` fails on a format that names it.

A warning or an error of your own names the list, a row's id or the parameter,
never the words. `tests/requests/public_post_preview.rs` checks every line of a
preview that warns, is busy or fails, `tests/requests/public_search_log.rs`
every line of a public search, and `tests/requests/admin_search_log.rs` those of
the admin's searches and, from Loco's route table, every `/api/admin` route.

## Errors in the log

Every handler, admin and public, returns `controllers::error::HandlerResult`,
and `?` turns every error into its `HandlerError`. Its answer is Loco's own,
and so is its log line, `controller_error` at `ERROR`, but for one kind of
error: one that holds a database failure. The driver's report of a failed
statement can quote a row that PostgreSQL refused (the `DETAIL` of a CHECK or
NOT NULL violation quotes it whole, that of a unique or foreign key violation
its key), and Loco's own line would carry that report as the error's `Debug`
form. So backend3 logs a database failure by what failed, and nothing of the
row (ADR 0023 §9, "Logs"):

- `error.kind`: PostgreSQL's condition name for an integrity violation
  (`check_violation`, `not_null_violation`, `unique_violation`,
  `foreign_key_violation`, ...), `server_error` for another error that the
  server reported, and otherwise what failed (`connection_timeout`,
  `decode`, `record_not_found`, ...). `FailureKind` in
  `src/domain/database_failure.rs` lists them; a name never changes, because
  a log search matches on it.
- `error.sqlstate`, `error.constraint`, `error.table` and `error.column`:
  the SQLSTATE and the names that the server's report gives, each only when
  the server gave it and it has the form of one
  (`src/models/database_failure.rs` reads them).

The line never holds the report's message, detail or hint, the text of the
ORM's or the driver's own errors, which can quote a value that did not
convert, or Loco's `error.msg` and `error.details`. Code that turns a
`loco_rs::Error` into an answer outside a handler (the admin route table's
guard, its `Origin` check, the session's refusal and its extractor) calls
`controllers::error::loco_error_response`, never `.into_response()`.
`tests/architecture/handler_results.rs` fails, in `src/controllers/`, on a
`Result` of an answer (`Response`, `impl IntoResponse`, `Json<T>`,
`StatusCode`, ...) with Loco's error, and on a `#[debug_handler]` function
that returns another `Result` than `HandlerResult`; a handler that the
attribute does not take, a generic one, is held to the rule by review.
`tests/requests/error_log.rs` checks the line as Loco's JSON format writes it.

## The log writer

`src/log_writer.rs` writes the log lines to stdout, in Loco's format and with
its filter (`App::init_logger`). While the server answers requests, the lines
go through a queue in memory to a thread of their own, so that a request never
waits for whoever reads stdout (ADR 0023 §9). In every other case (a task, a
`db` command, a start that fails) each line is written at once, as Loco's own
logger does.

- **The limit.** The queued lines take at most 4 MiB. When the queue is full,
  new lines are dropped. `backend3_log_lines_dropped_total` counts them, and
  once lines can be written again, a warning with their number (`lines`)
  stands in their place. The audit trail is the activity log in the database,
  not these lines (ADR 0011 §5).
- **The end.** `App::serve` waits up to 5 seconds until the queued lines are
  written, also when it fails or panics.
- **Log with `tracing`.** Code that a request reaches never uses `println!` or
  `eprintln!`, which write at once. `logger.file_appender` is refused at the
  start: backend3 logs to stdout only.

## The log lines of a test

A test that reads what its code logged, or checks that something is *not* in
the log, takes the lines with `requests::request_log::Log` (`Log::capture()`,
as Loco's JSON format writes them in production) or, with a subscriber of its
own, with `support::log_capture::capture`; the library's unit tests call the
same function as `crate::log_capture::capture`. The capture ends when the
returned guard drops. `clippy.toml` refuses the functions of `tracing` and
`tracing-subscriber` that set a subscriber (`set_default`, `with_default`,
`with_subscriber`, `try_init` and the like; only the capture and
`App::init_logger` call one): one that counts only for the test's own thread
loses lines without a sign, and a test that expects no line then passes
although the line was written.

- **After another thread.** A thread without a subscriber that logs from a place
  first could switch that place off for everyone, the test's own thread
  included. In `cargo test`, which runs the tests of a program in one process,
  that can be another test's thread. In `cargo nextest`, and so in CI, each test
  has a process of its own, but a blocking thread of the same test can still
  do it.
- **On blocking threads.** backend3 logs there too, for example when the media
  library cannot remove a file. The capture holds these lines, and those of no
  other test. It does not hold the lines of a thread that the code starts
  without tokio.

Let a new test that expects no line also find one that is written in any case,
such as "request answered", so that an empty capture cannot pass for a clean
one. `tests/support/log_capture.rs` says how lines get lost, and its tests
force each loss.

## Before you call it done

Run the same gate as CI, from the repository root:

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
podman-compose up -d postgres
podman-compose --profile import up -d mysql  # the import's MySQL source
TZ=UTC cargo nextest run --locked --workspace --all-targets
TZ=Pacific/Chatham cargo nextest run --locked --workspace --all-targets  # a second process TZ (ADR 0010)
# without the import-mysql feature (data-migration.md §3.3): no MySQL driver in the build, and the rest passes
cargo tree --locked --workspace --no-default-features --target all --edges normal,build,dev --invert sqlx-mysql  # prints nothing
TZ=UTC cargo nextest run --locked --workspace --all-targets --no-default-features
cargo test --locked --workspace --doc     # nextest does not run doctests
# the media contract against deploy/media/nginx.conf in its pinned image (docker or podman):
cargo nextest run --locked --workspace --all-targets --run-ignored only -E 'test(/^media_contract::nginx::/)'
bash scripts/tests/run-all.sh             # the shell-script tests
bash scripts/sync-loco-skill.sh --check   # the vendored Loco skill is unchanged
rm -rf target/licenses && bash scripts/crate-notices.sh --out target/licenses  # the crates' licence notices (ADR 0042)
(cd admin && npm run lint && npm run format:check && npm run typecheck && npm test && npm run licenses && npm run clean-room)
(cd admin && npx playwright install --with-deps chromium firefox webkit && npm run test:browser)  # the paste and editing surface tests and the round trip of the import's outputs in three engines (editor.md §13.4, §13.5)
# the editor returns every body that the export task writes (editor.md §13.4): the importer's fixtures, exported by one test, then checked
cargo test --locked --workspace --all-targets -- the_editor_corpus_of_the_importer_s_fixtures_is_exported
(cd admin && npm run editor-corpus -- ../target/editor-corpus/fixtures)
```

Some Rust tests fail when something takes too long: the cost tests of the
resolution file (`tests/domain/import_resolutions.rs`), one of which tells
linear code from quadratic code by its limit while the other only bounds the
time, and the waits that end a hang. The limits fit CI's runners. On a much
slower machine, set `TEST_TIME_LIMIT_FACTOR` for the run
(`TEST_TIME_LIMIT_FACTOR=2.5 TZ=UTC cargo nextest run ...`): a number from 1
to 10, by default 1, that multiplies them (`tests/support/time_limit.rs`).
Use the smallest factor with which the tests pass: with one well above the
machine's real slowdown, quadratic code passes the first of them too. CI never
sets it, and a cost test's limit is never raised in the code for a slow
machine: quadratic code would then pass on a fast one. A new limit that only
speed can exceed goes through `support::time_limit`.

The cost tests of the normaliser and the sanitiser
(`src/domain/normalise/cost.rs`) read no clock: they count the nodes that the
code visits, so their result is the same on every machine. The code therefore
walks a parsed body only through functions that count: `dom.rs` in
`src/domain/normalise/`, and `walks.rs` in the sanitiser's files of
`src/domain/rich_text/`. The lint `tests/architecture/tree_walks.rs` fails on
any other walk. One of these cost tests counts the bytes that the sanitiser's
serializer (`src/domain/rich_text/serialize.rs`) searches instead: write a
parsed body with it, never with html5ever's or ammonia's own. The tests that
every failed check of a password costs the same count its hashes
(`tests/support/hashing_cost.rs`). A new cost test counts its work in the same
way if it can.

A change to `admin/` or to the user flows also runs `npm run e2e` as described
above. A change to a DTO regenerates `admin/src/bindings/` and the OpenAPI
snapshot, and commits them (ADR 0005). A change to the sanitiser
or to the preview's copy of the live site's step also runs the live sink
chain: `bash scripts/ci/sanitiser-outputs.sh --out DIR`, then
`RICH_TEXT_OUTPUTS_DIR=DIR npx playwright test e2e/sink-chain.spec.ts` in
`admin/`, with an absolute `DIR`; it needs no backend3 (editor.md §13.6, P6).
A change to the rich-text policy (`src/domain/rich_text/`) regenerates the
admin's copy of it with `cargo loco task rich_text_manifest` and commits
`admin/src/rich-text/policy.json` and `css-vectors.jsonl` (editor.md §3.9);
the `Contract` job fails on either otherwise. A change to the editor (`admin/src/rich-text/`), to its fixtures
or to the sanitiser's regression fixtures (`tests/fixtures/regressions/`),
which the editor loads too, rewrites the editor's golden files,
`tests/fixtures/e1/`, when `npm test` (or `npm run test:e1`) runs in
`admin/`; commit them too (editor.md §13.6, P2 and P3): the `Contract` job
fails when they differ from what the editor writes, and
`tests/rich_text/golden.rs` fails when the server would change one. The same
job also fails when the editor does not return one of the importer's fixtures
unchanged; the report of the gate's last command names the row by its id, and
`target/editor-corpus/fixtures/bodies.jsonl` holds its body. A
migration updates the schema
snapshot, `tests/schema/snapshots/schema.snap`, in the same PR (ADR 0009):
the test writes a `.snap.new` beside it; read the diff, accept it with
`cargo insta review` (or rename the file), and commit it with the migration.
Before it compares, the test runs the guard of `tests/schema/guard.rs`, which
fails on anything in the schema that the snapshot does not show (a view, a
grant, a policy, a view's storage parameter, a disabled foreign-key trigger,
...; a table's storage parameters are on its line of the snapshot),
within the limits that its module documentation lists, and names it; recipe 1
of the project skill says what to do then.

## More

- Design: [`docs/design/README.md`](docs/design/README.md) and the [ADR index](docs/design/adr/README.md)
- Loco docs: <https://loco.rs/docs/> (they describe the latest release; the vendored skill matches the version this app locks)
- Framework agent guide: <https://loco.rs/AGENTS.md>

This file starts from the `AGENTS.md` that `loco new` 1.2.0 generates
(Apache-2.0) and was changed for backend3; see [`THIRD_PARTY.md`](THIRD_PARTY.md).
