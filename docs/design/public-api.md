# Public read API v1

- Status: Proposed (2026-10-24). Specification for release 1. It applies the accepted ADRs and the recorded REST-draft defaults; the choices this document makes on its own are listed in [19.2](#192-choices-this-document-makes). They are implemented as written. The maintainer reviews them with the rest of the work once it is done (research: DECISIONS 13), and any change after that review is an ordinary PR to this file.
- Base URL: `https://backend3.microshift.verseghy-gimnazium.net/api/v1` ([ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md))
- Replaces: website_backend2's GraphQL endpoint, which serves the live Angular site 13 operations over 11 root fields.
- Consumer: website_frontend (Angular SSR pod and browser). website_frontend2 is out of scope (Q31), but the shape stays backend2-compatible so a later port is mostly a transport change.
- Machine-readable form: `GET /api/v1/openapi.json` ([ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)).

This document specifies the public, unauthenticated, read-only JSON API that backend3 serves for the public website. It covers every endpoint, its parameters, its response shape, its ordering, paging, visibility, time-zone and caching rules, and its errors.

It has two jobs:

1. It is the contract the Angular site switches to. Field names and value formats are the ones backend2 emits today, so the Angular change is a transport change: about 10 service files, 3 environment files and `package.json` (research: SYNTHESIS §5.17.1).
2. It is the source of the specification tests that prove backend2 can be retired. The maintainer chose new tests written from this specification over ported backend2 snapshots or a dump-diff harness (research: DECISIONS 25b, [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)). Section 17 lists the production-only data shapes the fixtures must contain so that this choice does not miss them.

**Which source wins.** The Rust DTOs are the source of truth for field names and types ([ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)); utoipa generates the OpenAPI document from them, and a snapshot test pins it. This document is the source of truth for behaviour: visibility, ordering, paging, validation, time zones and caching. A change to the public API is one PR that updates this file, the DTOs, the OpenAPI snapshot and the specification tests together.

## Contents

1. [Architecture at a glance](#1-architecture-at-a-glance)
2. [Global conventions](#2-global-conventions)
3. [Visibility rules](#3-visibility-rules)
4. [Dates, times and time zones](#4-dates-times-and-time-zones)
5. [Pagination](#5-pagination)
6. [Schemas](#6-schemas)
7. [Endpoints](#7-endpoints)
8. [Errors](#8-errors)
9. [Caching](#9-caching)
10. [Size limits](#10-size-limits)
11. [Mapping to backend2 and the Angular site](#11-mapping-to-backend2-and-the-angular-site)
12. [REST draft decisions DEC-1 to DEC-18](#12-rest-draft-decisions-dec-1-to-dec-18)
13. [backend2 defects this API fixes](#13-backend2-defects-this-api-fixes)
14. [Behaviour changes visible on the site](#14-behaviour-changes-visible-on-the-site)
15. [Read counting for the dashboard](#15-read-counting-for-the-dashboard)
16. [Specification tests](#16-specification-tests)
17. [Test fixtures that must exist](#17-test-fixtures-that-must-exist)
18. [Notes for the Angular switch](#18-notes-for-the-angular-switch)
19. [Open items](#19-open-items)
20. [References](#20-references)

## 1. Architecture at a glance

```mermaid
flowchart LR
  browser["Browser"]
  ssr["Angular SSR pod<br/>verseghy-gimnazium.net"]
  router["OpenShift router"]
  api["backend3<br/>/api/v1 (this API)"]
  pg[("PostgreSQL")]
  media["nginx<br/>/storage/**"]

  browser -- "HTML" --> ssr
  ssr -- "GET /api/v1/... (public host)" --> router
  browser -- "GET /api/v1/... (CORS *)" --> router
  router --> api
  api --> pg
  browser -- "images, PDFs" --> media
```

- The browser and the SSR pod both call the public host. The SSR pod reaches it through the public router, as it reaches backend2 today (research: SYNTHESIS §1.4 F2).
- The API returns absolute media URLs. A separate nginx serves the files under `/storage/**` on the legacy media host and on `verseghy-gimnazium.net/storage`; if the volume co-mount test fails, a dedicated backend3 router serves them instead ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md)). Either way, media never come from `/api/v1`.
- backend3 reads PostgreSQL on every request ([ADR 0002](adr/0002-postgresql-as-the-database.md)). There is no server-side response cache ([ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md)), so an admin edit is visible on the next request, as it is today (research: SYNTHESIS §5.9).
- The Angular REST build is staged ahead and promoted in the cut-over window ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md)). This API must answer with imported data before that promotion.

## 2. Global conventions

### 2.1 Transport

| Topic | Rule |
|---|---|
| Base path | `/api/v1`. The admin API lives under `/api/admin` and the admin UI under `/admin` on the same host ([ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md)). |
| Methods | `GET` only. `HEAD` is answered as axum answers it for `GET` routes. Any other method gets `405` with `Allow: GET,HEAD`, except `OPTIONS`: the `CorsLayer` of [ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) answers every `OPTIONS` request to an `/api/v1` route itself as a CORS preflight, with `200`, an empty body, `Access-Control-Allow-Origin: *` and `Access-Control-Allow-Methods: GET,HEAD`, and with no allowed request header, credentials, private-network access, max-age or `Vary`. It grants nothing beyond a simple request (open item O-10, settled). An unknown `/api/v1` path answers the JSON `404` of section 8 for every method, `OPTIONS` included, because the layer is on the routes and not on the router fallback. |
| Authentication | None. The API reads no cookie and sets no cookie. |
| Request body | None. |
| Response type | `application/json`, UTF-8. Non-ASCII characters are written as UTF-8, not as `\u` escapes. |
| Field names | camelCase, identical to backend2's wire names (DEC-1). |
| Field presence | Every field of a schema is always present. An empty scalar is `null`; an empty list is `[]`. Fields are never omitted. |
| Unknown query parameters | Ignored. |
| Repeated query parameters | The first value wins. |
| Query decoding | `application/x-www-form-urlencoded` rules: `+` is a space, `%2B` is `+`, `%23` is `#`. |
| Trailing slash | `/api/v1/posts/` is served exactly like `/api/v1/posts`. No redirect. The canonical form has no slash (DEC-10). |
| Compression | Responses are compressed when the client sends `Accept-Encoding` (Loco's compression middleware). Responses carry `Vary: Accept-Encoding`. |
| CORS | `Access-Control-Allow-Origin: *` on every `/api/v1/**` response, errors included. No credentials. The admin paths `/admin` and `/api/admin/**` send no CORS headers (DEC-18). A `GET` without custom headers is a CORS simple request, so the browser sends no preflight. |
| Security headers | The secure-headers set of [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) applies to `/api/v1` too. |
| Versioning | Adding a field or an endpoint stays in v1 (Angular ignores unknown fields). Removing or renaming a field, or changing a documented semantic, needs `/api/v2`. |

Loco's `cors` middleware is global and off by default (research: SYNTHESIS §6.6). backend3 keeps it off and adds a CORS layer to the public router only, so the cookie-authenticated admin API never answers with `Access-Control-Allow-Origin: *`. The bootstrap PR (Verseghy/website_backend3#186) kept Loco's middleware off, and the first `/api/v1` slice added the layer (open item O-3, settled). The layer is tower-http's `CorsLayer`, from the tower-http features Loco already enables (research: SYNTHESIS §6.6): any origin, no credentials, no `Vary` header, because the answer is the same for every origin. `controllers::v1::routes` in `src/controllers/v1/mod.rs` is the one builder of the `/api/v1` routes: it puts the layer on every one of them with Loco's `Routes::layer`, together with a panic handler inside that layer, so that the `500` of a panicking handler (section 8) carries the CORS header too. The layer is on the routes, not on the router fallback: the JSON `404` that the fallback sends for an unknown `/api/v1` path sets `Access-Control-Allow-Origin: *` itself (section 8), so it does not depend on the layer. A `304` is built by Loco's global `etag` middleware outside the route layers, which drops the header, so it gets the header back from a third source, the global middleware `controllers::v1::caching::NotModifiedCors`, for `/api/v1` paths only (section 9). `tests/requests/public_router.rs` and `tests/requests/not_found.rs` pin the header on the routes and on that `404`, and its absence on `/admin` and `/api/admin`; `tests/requests/public_caching.rs` pins it on the `304` of every `/api/v1` route, and its absence on an `/admin` `304`.

### 2.2 Value formats

| Kind | Wire format | Example | Rule |
|---|---|---|---|
| Id | JSON integer | `600` | The legacy id value is preserved ([ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md)). Ids appear in public URLs (`/posts/{id}`, `/search/author/{id}`, `/search/label/{id}`), in the sitemap and in social-media caches. |
| Calendar day | `"YYYY-MM-DD"` | `"2026-09-01"` | No time, no offset (section 4). |
| Event time | `"YYYY-MM-DD HH:MM:SS"` | `"2026-09-28 08:00:00"` | Europe/Budapest wall clock. Space separator, no `T`, no fraction, no offset (section 4). |
| Instant (every instant except event times) | RFC 3339 in UTC with `Z` | `"2026-10-22T04:00:00Z"` | Today only `Notice.visibleUntil` ([ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md), [ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)). |
| Colour | `"#rrggbb"` | `"#1e88e5"` | Six hex digits. The Angular calendar's `getHueFromHEXColor` and the card hue code throw on anything else (research: SYNTHESIS §5.14). |
| Media URL | absolute URL | see 2.3 | Built from the configured storage base URL. |
| HTML | JSON string | `"<p>…</p>"` | Served verbatim (2.4). |

### 2.3 Media URLs

Every image or file field is an absolute URL:

```
{media.public_base_url}/{disk}/{stored path}
```

A field that names a file of the media library stores the file's whole path below `media.root`, its disk `uploads/` included: the `id` of the library's entry, which the admin's picker hands over ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §5). Its URL is therefore `{media.public_base_url}/{stored path}`: the disk is not added a second time.

| Field | `{disk}` | Stored path today |
|---|---|---|
| `Post.indexImage` | `posts_images` | `index/<32 hex>.<ext>` on all 575 non-NULL legacy values |
| `Post.images[]` | `posts_images` | `<32 hex>.<ext>` |
| `Author.image` | `authors_images` | `<32 hex>.<ext>` |
| `Colleague.image` | `colleagues_images` | `<32 hex>.<ext>` |
| `Banner.image`, `DiaktollIssue.coverImage` | `uploads`, part of the stored path | `uploads/<path>`, free UTF-8 paths in any folder of the library ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md)) |
| `DiaktollIssue.pdf` | `uploads`, part of the stored path | `uploads/diaktoll/<path>`: every Diáktoll PDF lives under `/storage/uploads/diaktoll/` ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §5) |

Rules:

- `media.public_base_url` is a required configuration value without a trailing slash. It sits beside `media.root`, `media.tmp_dir` and `media.trash_dir` in the media settings of [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §3, which use the same name. It is passed explicitly to the code that builds URLs; it is never read from the environment inside that code (engineering standard, [ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md)). Startup fails with a clear message when it is missing, is not an absolute URL, or ends with a slash. In production it is `https://backend.microshift.verseghy-gimnazium.net/storage`, the value backend2 uses today, because the Angular `environment.origin`, the service worker's `images` group and cached `og:image` URLs all point there (research: SYNTHESIS §5.15.1, §5.17.3).
- Each path segment is percent-encoded as an RFC 3986 path segment (unreserved characters kept, everything else as UTF-8 `%XX`); `/` separators are kept. Media-library paths contain spaces, accents, brackets and parentheses (research: SYNTHESIS §5.15.2). The legacy hex names contain only unreserved characters, so their URLs are byte-identical to backend2's.
- The URL for every imported row equals backend2's URL for that row. A rehearsal check verifies this (section 16.4).
- A missing file reference is `null`, never a directory URL (DEC-5d). As built, a stored value names no file when the path rule of `media_rules::relative_segments` refuses it: an empty value, an absolute one (a leading `/`), or one with a segment that is empty (`a//b`, a trailing `/`), starts with a dot (`.`, `..`, `.kep.jpg`, which the media server never serves, [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §1), holds a backslash or a control character, or is longer than 255 bytes. Such a value is answered as `null`, or, for a banner, whose `image` is never `null`, by leaving the banner out (7.15, whose path rule is stricter), with a warning, logged once per row and process (`controllers::row_warnings`, which the admin shares for its own warnings about such values; research: DECISIONS R77 (D358)), so that a repeated request does not repeat it. backend3 never stores one; it guards against a row changed outside backend3. `DiaktollIssue.pdf` is never `null`: an issue without a usable PDF is left out. Its PDF and its cover are held to the stricter rules of a save (7.17).

### 2.4 HTML content

`Post.content` and `Page.content` are content-v1 HTML strings ([editor.md](editor.md) §3). The read API does not rewrite or decode them: a body that backend3's write path stored is served verbatim. The Angular page renderer injects them with `bypassSecurityTrustHtml` (research: SYNTHESIS §5.14), so the server is the barrier. Every stored body has passed the server's sanitiser on write ([ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md)), and the read path serves the stored bytes only when their integrity tag verifies; any other row is served as the sanitiser's output instead ([editor.md](editor.md) §8). Imported bodies arrive normalised to the editor's fixed point ([ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md)) and are stored through the same write path.

### 2.5 Parameter parsing

axum's own `Path` and `Query` rejections answer `400 text/plain`, and Loco wraps only JSON-body rejections (research: SYNTHESIS §6.6). backend3 therefore extracts path and query values as strings and validates them in a pure parameter module that returns the JSON error envelope of section 8. That module has a unit test for every row below.

| Parameter | Accepted | Otherwise |
|---|---|---|
| `{id}` | ASCII digits only (no sign, no spaces), value 1 to 9,007,199,254,740,991 (2^53 − 1: ids are 64-bit in the schema, [ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md), and must stay exact as JSON numbers, [ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)). Leading zeros are accepted: `007` is 7. | `400 invalid_id` |
| `{year}` | ASCII digits, 1 to 9999 (DEC-13) | `400 invalid_date` |
| `{month}` | ASCII digits, 1 to 12 | `400 invalid_date` |
| `{isoYear}` | ASCII digits, 1 to 9999 | `400 invalid_week` |
| `{isoWeek}` | ASCII digits, 1 to 53, and the week must exist in `isoYear` (53 only in long ISO years) | `400 invalid_week` |
| `{slug}` | Any percent-decoded string | No `400`. A slug that matches no visible page is `404 not_found`. A slug longer than 191 characters or containing U+0000 is answered `404` without a database query. |
| `limit` | ASCII digits, 1 to 100 | `400 invalid_limit` |
| `before` | A cursor (section 5.2) | `400 invalid_cursor` |
| `featured` | exactly `true` or `false` | `400 invalid_query` |
| `q` | 1 to 200 characters after trimming Unicode white space, no U+0000 | `400 invalid_query` |
| `token` | Any string up to 255 characters without U+0000 | Longer or with U+0000: `404 not_found` without a database query |

Rust's integer parsing accepts a leading `+`, so the digit check is explicit. PostgreSQL `text` cannot hold U+0000, so such values never reach a query.

The parameter module is `src/domain/v1_params.rs`. It decodes the raw query string by the WHATWG `application/x-www-form-urlencoded` rules of 2.1 (bytes that are not UTF-8 after percent-decoding become U+FFFD, as in a browser) and answers the first value of a name. A present but empty value is not digits, so `limit=` is `400 invalid_limit`, while `token=` is a token. Each refusal is a `Rejection` whose order is the check order of section 8; the `404` of a `token` comes after every `400` check, because it is the answer the endpoint would give for a token that matches nothing. A `{slug}` whose bytes are not UTF-8 is `404` as well: no stored slug can be such a text.

## 3. Visibility rules

Visibility is a server-side invariant. No query parameter widens it; there is no "include unpublished" or "include deleted" switch. "In the trash" means soft-deleted under [ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md), which covers every admin-editable entity. Every public read filters the trash on every table it touches, embedded labels and authors included, and ADR 0011 refuses to trash a row that live rows still depend on.

| Entity | Public when | Effect on embedding responses |
|---|---|---|
| Post | `published` is true and the post is not in the trash. The nullable `publish_at` column exists but is ignored ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md), research: DECISIONS 21). | Unpublished posts never appear in lists, search, the archive, or label and author pages. |
| Post, preview | `published` is false, the post is not in the trash, and its preview token equals `token` byte for byte | Only `GET /posts/{id}?token=` (7.3). A published post is never returned when a token is given. |
| Label | Not in the trash | A label in the trash disappears from every post's `labels`. `/labels/{id}` and `/labels/{id}/posts` answer `404`. |
| Author | Not in the trash | An author cannot be moved to the trash while a live post has it ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md)), so a live post always has a live author. This matters because the Angular templates dereference `post.author.*` without a null guard (research: SYNTHESIS §5.12). `/authors/{id}` and `/authors/{id}/posts` answer `404` for a trashed author. |
| Canteen day | Not in the trash | — |
| Dish | Not in the trash | A dish cannot be moved to the trash while a live day uses it ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)); if one were, it would disappear from `menus`. |
| Event | Not in the trash | — |
| Colleague | Not in the trash | — |
| Page | Its published flag is set (it is not hidden) and it is not in the trash ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)) | A `page_link` menu item whose page is not visible is omitted, with its children (DEC-4b). |
| Menu item | Not in the trash, every ancestor visible, and for `page_link` the target page visible | — |
| Notice | Not in the trash, and `visibleUntil` is null or later than now | — |
| Banner | Its visible flag is set and it is not in the trash (the flag is this document's addition, 19.2) | — |
| Diáktoll issue | Its published flag is set and it is not in the trash (the flag is this document's addition, 19.2) | — |
| Site settings | Always: one record, which has no trash ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)) | — |

**Sitemap.** backend3 also publishes `/storage/sitemap.xml` (research: DECISIONS 28, [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §4). It is a file on the uploads volume, not an `/api/v1` endpoint, but it uses this section's visibility rules: published posts and visible pages that are not in the trash. Each of the two rules is defined once in `src/domain/`, and both the sitemap selection and the endpoints of 7.3 and 7.12 use it. A test over the fixtures of 17.1 pins that the sitemap lists exactly the posts and pages that answer `200` on those endpoints. The file is not written before the legacy import has filled the posts and the pages ([ADR 0136](adr/0136-no-sitemap-before-the-import-of-the-posts-and-pages.md)).

What brings the file up to date is one background job, which every write that changes the file queues after its commit, and which the task `enqueue_sitemap` queues once a day as a backstop ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §4). A write changes the file when the post is published, or the page visible, before it or after it. ADR 0019 §4 names the writes that alter the set of addresses; an edit that keeps the set moves the `lastmod` that the file states, so it queues the job as well.

| Write | Queues the job | Why |
|---|---|---|
| Create, edit, publish, unpublish or revert of a post; a new index or gallery image | when the post is published before or after it | its address comes or goes, or its `lastmod` moves |
| Create, edit, new slug, showing, hiding or revert of a page | when the page is visible before or after it | as above |
| Delete and restore of a post or a page: alone, in bulk, and from the global trash | when the record is published | its address goes or comes back |
| Purge | no | a record in the trash is not in the file |
| Clone of a page | no | a copy is hidden |
| New preview token | no | only a draft gets one, and it keeps `updated_at` |
| `content_normalize` with `mode:apply` | once, at the end of a run that wrote a new body or failed | a new body moves `updated_at`; a new integrity tag alone does not. A run that failed may have written one before |
| `rebuild_search_text` | no | it keeps `updated_at` |
| The legacy import | no | the first job after it writes the file (ADR 0136) |
| `db seed`, `staging_seed` | no | invented content; the daily task lists it where a sitemap may be written without an import |
| A write of an author, a label, a menu item or an account | no | it writes no post and no page |

A save never fails because of the file. When the job cannot be queued, or the client goes away or the process ends between the commit and the queueing, the file is out of date until the next write that queues the job, or until the daily task.

Every legacy page is imported as published, because every one is publicly served today; editors may list pages to import as hidden ([data-migration.md](data-migration.md) D10, [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md)). The slugs the Angular templates hard-code must stay published: `menza-tajekoztatok-nyilatkozatok`, `menza-ugyintezes-etkezes-lemondas`, `akadalymentesitesi-nyilatkozat`, `hatartalanul`, `nemzeti-tehetseg-program`, `bazisintezmeny` and `beiskolazas` (research: SYNTHESIS §5.13). All seven exist in the legacy data, and the import refuses an entry that would hide one of them (data-migration.md §8.1, D10).

## 4. Dates, times and time zones

Storage follows [ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md): every instant is `timestamptz` (UTC), event start and end included. The wire formats below are what backend2 emits today, so the Angular code needs no change. The Angular calendar parses zone-less strings as local time with date-fns 1.30.1; a `Z` suffix would move evening events to another day for Budapest visitors. Post dates go through `format(new Date(date), 'YYYY-MM-DD')`, so a time part or an offset would shift the printed day in some zones (research: SYNTHESIS §5.6).

| Field | Meaning | Wire format | Rule |
|---|---|---|---|
| `Post.date` | Calendar day of the post | `YYYY-MM-DD` | Never null for a published post (DEC-5c). |
| `CanteenDay.date` | Calendar day of the menu | `YYYY-MM-DD` | — |
| `DiaktollIssue.issueDate` | Calendar day of the issue | `YYYY-MM-DD` | — |
| `Event.dateFrom`, `Event.dateTo` | Instants | `YYYY-MM-DD HH:MM:SS` | The stored instant converted to Europe/Budapest, printed without offset. Seconds are kept (136 legacy events carry non-zero seconds from the old date-time picker, research: SYNTHESIS §4.3.4). |
| `Notice.visibleUntil` | Instant | RFC 3339 in UTC with `Z`, for example `2026-10-22T04:00:00Z` | The public form of every instant other than event times ([ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md)). The field is new, so no backend2 format constrains it. The Angular alert model holds a `Date`, and JavaScript `Date` parses this form in every engine, which the naive space-separated form does not guarantee. |
| Cursor date part | Post calendar day | `YYYY-MM-DD` | Section 5.2. |

Decision 9 says everything is `timestamptz` (research: DECISIONS 9). [ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md) point 2 applies it to calendar days as well: `posts.date`, `canteen_days.date`, the Diáktoll issue date and the `day` of `public_read_counts` (section 15) are `timestamptz` values that hold the Europe/Budapest midnight of the day. The wire format stays `YYYY-MM-DD`. The keyset (5.3), the archive's month bounds (7.7), the canteen week range (7.8) and the read-counter day (15) convert through the ADR 0010 conversion module. The archive's index (7.6) groups in SQL that names the zone (ADR 0010 point 10). No query uses a bare `::date`. Wherever this API derives a calendar day from an instant, it takes the day in Europe/Budapest.

**Zone rules.**

- The zone is the IANA zone `Europe/Budapest`, a constant in `src/domain/`. Every conversion in Rust goes through the one conversion module of [ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md), which uses a compiled-in time-zone database; SQL that takes a day or a month from an instant names the zone (its point 10). The result never depends on the container's `TZ` or `/etc/localtime`.
- "Now" and "today" are Europe/Budapest. They are used by `/canteen/current`, notice expiry and the undated-draft preview rule (7.3).
- Code in `src/domain/` takes "now" as an argument; it never reads the clock ([ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md)). Tests inject fixed instants.
- Rendering an instant in Europe/Budapest is always well defined. In the autumn fall-back hour two different instants render to the same wall time (for example both `2026-10-25 02:30:00`); that is correct and expected.
- Grid and range bounds that this API defines as local midnights (the events grid, section 7.10) are converted to instants with the zone. Since 1984 midnight is never skipped or repeated in Europe/Budapest, because the clocks change at 02:00 and 03:00; the ADR 0010 conversion module refuses the few earlier days that have no midnight.
- Converting legacy wall times to instants, including wall times that fall into the spring gap or the autumn overlap, is the importer's job ([ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md); [data-migration.md](data-migration.md) §5.2 takes the earlier instant in the autumn overlap). The importer must round-trip: for every imported event, rendering the stored instant gives back the legacy wall time.

## 5. Pagination

### 5.1 Which lists are paged

The post lists are paged with a keyset cursor: `GET /posts`, `GET /posts/search`, `GET /authors/{id}/posts` and `GET /labels/{id}/posts`. Every other list has a stated bound (section 10) and is returned whole; `/diaktoll` also has a hard cap of 100 issues.

### 5.2 Cursor

| Aspect | Rule |
|---|---|
| Format | Plain text `YYYY-MM-DD#<id>`, for example `2026-02-13#6`: the post's calendar day and id (DEC-7). This is backend2's format. |
| Opacity | Clients treat it as opaque and only feed `pageInfo.endCursor` back as `before`. The format may change inside v1 only if old cursors keep working. |
| Encoding in a URL | The `#` must be percent-encoded (`%23`) in the query string. |
| Decoding | Split at the first `#`. The left part must be a calendar day in exactly the form `YYYY-MM-DD`, years 0001 to 9999; the right part must be ASCII digits with a value 1 to 9,007,199,254,740,991 (2.5). The day is read more strictly than by backend2's `%Y-%m-%d`, which also takes `2026-9-1` or `+2026-09-01`: neither backend2 nor backend3 writes such a cursor. `src/domain/cursor.rs` holds the cursor. |
| Errors | `400 invalid_cursor`, with description `Wrong cursor format` (no `#`), `Wrong date format in cursor` or `Invalid id in cursor` (backend2's messages, research: SYNTHESIS §5.5.1). |
| Stale cursor | A cursor whose post has since changed date, been unpublished or been trashed still works: it is a position in the ordering, not a reference to a row. |

### 5.3 Ordering and the keyset condition

Every post list is ordered `date DESC, id DESC`. With `before = (d, i)` the list returns only posts strictly older than the cursor:

```
date < d  OR  (date = d AND id < i)
```

`d` is compared as the Europe/Budapest midnight that `posts.date` stores ([ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md)). A cursor may name one of the few days of 1916 to 1983 on which the clocks skipped midnight: no post can have such a date, and the list continues with the posts before that day.

This is the fixed form of backend2 PR #251. backend2's deployed condition `date <= d AND id < i` skips a post whose date is older than the cursor's but whose id is higher, a backdated post (research: SYNTHESIS §5.5.2).

The server fetches `limit + 1` rows. The extra row is never returned; it only sets `hasPreviousPage`.

### 5.4 Envelope and page info

```json
{
  "items": [],
  "pageInfo": { "endCursor": null, "hasPreviousPage": false }
}
```

| Field | Type | Rule |
|---|---|---|
| `items` | `PostSummary[]` | Ordered `date DESC, id DESC`. `[]` when nothing matches. |
| `pageInfo.endCursor` | string or null | Cursor of the last item. `null` when `items` is empty. |
| `pageInfo.hasPreviousPage` | boolean | `true` when at least one more post older than the last returned one exists **within the same filter** (featured, search term, author or label). `false` when `items` is empty. |

The name `hasPreviousPage` keeps backend2's reversed-Relay meaning, "older posts exist". The Angular home page reads exactly `endCursor` and `hasPreviousPage` and depends on that meaning (research: SYNTHESIS §5.5.1). backend2's `startCursor` and `hasNextPage` are not returned: no consumer reads them, and adding them later would be non-breaking.

### 5.5 Home paging, end to end

```mermaid
sequenceDiagram
  participant H as Angular home page
  participant A as backend3 /api/v1
  H->>A: GET /posts?limit=20
  A-->>H: 20 newest posts, endCursor C1, hasPreviousPage true
  H->>A: GET /posts with limit=20 and before=C1, percent-encoded
  A-->>H: next 20 older posts, hasPreviousPage true
  Note over H,A: repeated on every Több betöltése click
  H->>A: GET /posts with limit=20 and the latest endCursor
  A-->>H: the oldest posts, hasPreviousPage false
  Note over H: button disabled, every published post was shown exactly once
```

With the legacy data of 2026-10-23 (541 published posts) the home page reaches all 541 in 28 pages. With backend2's deployed condition it reaches 481; the other 60 stay reachable only through the archive, search, label and author pages and direct links (research: SYNTHESIS §5.5.3).

## 6. Schemas

Notation: `int` is a JSON integer; `string?` allows `null`; `T[]` is a JSON array and is never `null`. The examples use invented content and the production storage base URL.

### 6.1 `PostSummary`

A list item: home list, featured strip, search, author and label lists, archive month.

| Field | Type | Rule |
|---|---|---|
| `id` | int | Post id. |
| `title` | string | Never empty. |
| `description` | string? | Plain text, may contain newlines. `null` when absent; an empty string is also emitted as `null`. The card hides the paragraph when it is falsy. |
| `color` | string | `#rrggbb`. |
| `date` | string | `YYYY-MM-DD`. Never null (DEC-5c). |
| `indexImage` | string? | Absolute URL (2.3) or `null`. Never `null` for a published post: the admin requires an index image on every save, the schema refuses a published post without one, and the importer refuses one too, after editors give the one legacy case an image before the final dump ([ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md), [data-migration.md](data-migration.md) D3, [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md)). Only a draft preview can be `null`. Never a directory URL (DEC-5d). |
| `author` | `AuthorRef`? | Never `null` for a published post: the importer assigns authors to the legacy posts that lack one and the admin requires an author to publish (DEC-5e, [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md), [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)). Always a live author (section 3). Can be `null` only in a preview of a draft that has no author yet. |
| `labels` | `LabelRef[]` | Visible labels of the post, ordered by label id descending, as backend2 orders them. Always carries `id` (the Angular site's home and search list queries do not select `labels { id }`, so the label chips on cards link to `label/undefined` today; research: SYNTHESIS §5.12). `[]` when none. |

`AuthorRef = { id: int, name: string, image: string? }`, where `image` is an absolute URL or `null`.

`LabelRef = { id: int, name: string, color: string }`.

```json
{
  "id": 612,
  "title": "Tanévnyitó ünnepség",
  "description": "Ünnepélyesen megnyitottuk a tanévet.",
  "color": "#1e88e5",
  "date": "2026-09-01",
  "indexImage": "https://backend.microshift.verseghy-gimnazium.net/storage/posts_images/index/0123456789abcdef0123456789abcdef.jpg",
  "author": { "id": 3, "name": "Szerkesztőség", "image": null },
  "labels": [
    { "id": 12, "name": "Ünnepségek", "color": "#8e24aa" },
    { "id": 1, "name": "Hírek", "color": "#43a047" }
  ]
}
```

### 6.2 `PostDetail`

`GET /posts/{id}`. All `PostSummary` fields, plus:

| Field | Type | Rule |
|---|---|---|
| `content` | string | HTML, served verbatim (2.4). `""` when the post has no body (DEC-5a); 28 published legacy posts have none. |
| `images` | string[] | Gallery as absolute URLs, in stored order. `[]` when none. The Angular slideshow puts each URL into a CSS `url()`, so percent-encoding (2.3) matters. Legacy object-shaped values arrive as arrays from the importer (section 17.2). If a stored value is somehow not an array of strings, the API emits `[]` and logs a warning; it never fails the whole post (DEC-5f). A string entry that names no file below `posts_images/` (one that the path rule of 2.3 refuses: empty, absolute, or with a segment that is empty, starts with a dot, holds a backslash or a control character, or is longer than 255 bytes) is left out with a warning, because 2.3 never builds a directory URL (DEC-5d), and the other entries keep their order, rather than `[]` for the whole gallery as for a value that is not an array of strings (research: DECISIONS R73). |
| `author` | `AuthorDetail`? | `AuthorRef` plus `description: string?`. |

```json
{
  "id": 612,
  "title": "Tanévnyitó ünnepség",
  "description": "Ünnepélyesen megnyitottuk a tanévet.",
  "color": "#1e88e5",
  "date": "2026-09-01",
  "indexImage": "https://backend.microshift.verseghy-gimnazium.net/storage/posts_images/index/0123456789abcdef0123456789abcdef.jpg",
  "images": [
    "https://backend.microshift.verseghy-gimnazium.net/storage/posts_images/fedcba9876543210fedcba9876543210.jpg"
  ],
  "content": "<p>Az ünnepségen a diákok műsorral készültek.</p>",
  "author": { "id": 3, "name": "Szerkesztőség", "description": null, "image": null },
  "labels": [
    { "id": 12, "name": "Ünnepségek", "color": "#8e24aa" },
    { "id": 1, "name": "Hírek", "color": "#43a047" }
  ]
}
```

`featured`, `published`, the preview token and every audit column are never on the wire.

### 6.3 `PostList`

The envelope of every paged post list (section 5.4): `{ items: PostSummary[], pageInfo: { endCursor: string?, hasPreviousPage: boolean } }`.

### 6.4 `Author` and `Label`

`Author = { id: int, name: string, description: string?, image: string? }`.

`Label = { id: int, name: string, color: string }`.

The OpenAPI document has one component for each: `AuthorDetail` of 6.2 is `Author`, and `LabelRef` of 6.1 is `Label`, since their fields are the same.

### 6.5 `ArchiveMonth`

`{ year: int, month: int, count: int }`. `month` is 1 to 12; `count` is at least 1.

```json
[ { "year": 2026, "month": 10, "count": 12 }, { "year": 2026, "month": 9, "count": 9 } ]
```

### 6.6 `CanteenDay`, `CanteenMenu`, `CanteenWeek`

| Field | Type | Rule |
|---|---|---|
| `CanteenDay.id` | int | Canteen day id. |
| `CanteenDay.date` | string | `YYYY-MM-DD`. At most one day per date ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)). |
| `CanteenDay.menus` | `CanteenMenu[]` | Visible dishes of the day, ordered by course (`type ASC`), then by the slot position the editor gave ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)); the importer gives legacy days positions by course, then dish id. The Angular page prints them in array order. `[]` is possible for legacy days. |
| `CanteenMenu.id` | int | Dish id. |
| `CanteenMenu.menu` | string | Dish name. |
| `CanteenMenu.type` | int | Course: 0 soup, 1 main dish, 2 dessert. |
| `CanteenWeek.isoYear`, `CanteenWeek.isoWeek` | int | The ISO week-numbering year and week. |
| `CanteenWeek.days` | `CanteenDay[]` | As in 7.8. |

```json
{
  "id": 1201,
  "date": "2026-09-28",
  "menus": [
    { "id": 140, "menu": "Zöldségleves", "type": 0 },
    { "id": 233, "menu": "Paprikás krumpli", "type": 1 },
    { "id": 51, "menu": "Túrós palacsinta", "type": 2 }
  ]
}
```

### 6.7 `Event`

| Field | Type | Rule |
|---|---|---|
| `id` | int | Event id. |
| `dateFrom`, `dateTo` | string | `YYYY-MM-DD HH:MM:SS`, Europe/Budapest (section 4). `dateTo` is never earlier than `dateFrom`, compared as the stored instants; the admin validates it, and a constraint of the table refuses any other row. |
| `title` | string | — |
| `description` | string? | — |
| `color` | string | `#rrggbb`, **never null**. backend2's schema declared it nullable, but a `null` stops the Angular calendar from rendering (research: SYNTHESIS §5.12). The table refuses a row without a colour or with one of another form, so the API replaces nothing. |

```json
{ "id": 300, "dateFrom": "2026-09-28 08:00:00", "dateTo": "2026-10-02 14:00:00", "title": "Témahét", "description": null, "color": "#43a047" }
```

### 6.8 `MenuItem`

| Field | Type | Rule |
|---|---|---|
| `id` | int | Menu item id. New: backend2 hid it. Useful as a list key (DEC-15). |
| `name` | string | Label shown in the sidebar. |
| `type` | string | `page_link`, `internal_link` or `external_link`. |
| `link` | string? | `null` for `page_link`; a site-relative path for `internal_link`; an absolute `http` or `https` URL for `external_link`. |
| `slug` | string? | The linked page's slug for `page_link`; `null` for the other types. |
| `children` | `MenuItem[]` | Children of a root item. Always `[]` on a child: the menu resource has two levels (research: DECISIONS 23b). |

```json
{
  "id": 7,
  "name": "Rólunk",
  "type": "page_link",
  "link": null,
  "slug": "iskola-tortenet",
  "children": [
    { "id": 9, "name": "Munkatársak", "type": "internal_link", "link": "/misc/colleagues", "slug": null, "children": [] }
  ]
}
```

### 6.9 `Page`

| Field | Type | Rule |
|---|---|---|
| `id` | int | Page id. |
| `template` | string | Always `"page"`. There is one page type ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)). |
| `name` | string | The page title. backend2 returned the admin's internal name here, which in the new model is the internal note. The note is admin-only and never public. Angular fetches `name` but reads only `title`. |
| `title` | string | — |
| `slug` | string | New in the API. The Angular `Page` model already declares it and builds the BreadcrumbList JSON-LD URL from it; backend2 never returned it, so that URL ends in `/information/undefined` today (research: SYNTHESIS §5.12). |
| `content` | string | HTML, served verbatim (2.4). |
| `extras` | object | Always `{}` ("empty extras", research: DECISIONS 22). The legacy value is an all-null triple of meta fields on every row; Angular types `extras` as a free-form object and reads no key, so `{}` is not a visible change. |
| `seoDescription` | string? | New. The optional SEO description of the page model; `null` when not set. Angular ignores it today. |

```json
{
  "id": 12,
  "template": "page",
  "name": "Beiskolázás",
  "title": "Beiskolázás",
  "slug": "beiskolazas",
  "content": "<p>Felvételi tájékoztató.</p>",
  "extras": {},
  "seoDescription": null
}
```

### 6.10 `Colleague`

| Field | Type | Rule |
|---|---|---|
| `id` | int | — |
| `name` | string | Shown as stored, including a `Dr.` prefix. |
| `jobs`, `subjects`, `roles` | string? | Free text, its line breaks kept. |
| `awards` | string? | Newline-separated; the page splits on `\n`. |
| `image` | string? | Absolute URL or `null`. |
| `category` | int | 0 to 4 (table below), which the table's CHECK enforces. The Angular reducer indexes six buckets by this value and throws on anything outside 0 to 5 (research: SYNTHESIS §5.12). |

| `category` | Heading on the site |
|---|---|
| 0 | Vezetőség |
| 1 | Tanárok |
| 2 | Óraadók |
| 3 | Nevelő, oktató munkát közvetlenül segítők |
| 4 | Karbantartók, portások, takarítók |

### 6.11 `Notice` (release 1)

Home-page notices replace the hard-coded `ALERT_MESSAGES` array of the Angular alert service (research: SYNTHESIS §7.9.7; research: DECISIONS 29).

| Field | Type | Rule |
|---|---|---|
| `id` | int | — |
| `message` | string | Plain text, no HTML, sent as stored: a `<` or a `&` in it is that character, never markup or an entity, and a line break stays one. |
| `link` | string? | A site-relative path that starts with one `/`, or an absolute `http` or `https` URL, sent as stored. |
| `priority` | string | `low`, `medium` or `high`: the values of the Angular `AlertMessagePriority` enum. |
| `visibleUntil` | string? | RFC 3339 in UTC with `Z` (section 4). The end is exclusive: at that instant the notice is gone (section 3). `null` means no expiry. |

```json
{ "id": 4, "message": "Az iskola holnap zárva tart.", "link": null, "priority": "high", "visibleUntil": "2026-10-22T04:00:00Z" }
```

### 6.12 `Banner` (release 1)

Partner banners replace the three hard-coded images on the home page, each of which needed a frontend deploy to change (research: SYNTHESIS §7.9.7). The admin model also has a position ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §5) and a visible flag (19.2); they decide order and visibility and are not on the wire.

| Field | Type | Rule |
|---|---|---|
| `id` | int | — |
| `image` | string | Absolute URL (2.3), never `null`. |
| `alt` | string | Alternative text, plain text as stored, never empty. |
| `link` | string | As stored: a site-relative path that starts with one `/` (today all three point at `/pages/<slug>`) or an absolute `http` or `https` URL. |
| `height` | int? | Display height in CSS pixels, 1 to 1000, or `null` for the image's natural height. Two of today's banners set one. |

### 6.13 `SiteSettings` (release 1)

Contact details and the footer e-mails, which the two frontends show differently today (research: SYNTHESIS §7.9.7). The record's fields extend [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) NEW-03 (19.2).

| Field | Type | Rule |
|---|---|---|
| `address` | string? | Postal address. |
| `phones` | `Phone[]` | Phone numbers in display order. `Phone = { label: string?, number: string }`; `label` is an optional caption. `[]` when none. |
| `contactEmail` | string? | The school's contact e-mail in the footer's contact block. |
| `footerEmail` | string? | The e-mail address on the footer's bottom line, for feedback about the website. |
| `omIdentifier` | string? | The school's OM identifier, a string because it has a leading zero. |

```json
{
  "address": "5000 Szolnok, Tisza park 1.",
  "phones": [ { "label": null, "number": "56/514-953" }, { "label": null, "number": "20/540-4896" } ],
  "contactEmail": "verseghygimnazium@verseghy.net",
  "footerEmail": null,
  "omIdentifier": "035992"
}
```

The values are the public school contact details the site's footer shows today; `footerEmail` is left empty in the example.

### 6.14 `DiaktollIssue` (release 1)

Issues of the student paper Diáktoll replace the one PDF hard-coded in the Angular viewer since 2022 (research: SYNTHESIS §7.9.7). The admin model also has a published flag (19.2); it decides visibility and is not on the wire. `coverImage` is also this document's addition (19.2).

| Field | Type | Rule |
|---|---|---|
| `id` | int | — |
| `title` | string | For example `2021 ősz`. Plain text, sent as stored. |
| `issueDate` | string | `YYYY-MM-DD`, the issue's date. |
| `coverImage` | string? | Absolute URL of an optional cover image (2.3), or `null`. |
| `pdf` | string | Absolute URL of the PDF (2.3), never `null`. The Angular viewer loads it with a cross-origin request, so `/storage` must answer with `Access-Control-Allow-Origin: *`, which [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) requires. |

### 6.15 `Error`

`{ error: string, description: string }`: Loco's `ErrorDetail` envelope (research: SYNTHESIS §6.6). `error` is one of the codes in section 8. `description` is English free text for humans; clients and tests match on `error` only.

## 7. Endpoints

All paths are relative to `/api/v1`. Every endpoint answers `500 internal_server_error` on a real failure; that row is not repeated below. "Tests" lists what the specification tests must pin for the endpoint, beyond the global rules of sections 2 to 5.

| # | Method and path | Response | Replaces |
|---|---|---|---|
| 7.1 | `GET /posts` | `PostList` | `posts(featured, before, last)` |
| 7.2 | `GET /posts/search` | `PostList` | `search(term, last)` |
| 7.3 | `GET /posts/{id}` | `PostDetail` | `post(id, token)` |
| 7.4 | `GET /authors/{id}`, `GET /authors/{id}/posts` | `Author`, `PostList` | `author(id) { posts }` |
| 7.5 | `GET /labels/{id}`, `GET /labels/{id}/posts` | `Label`, `PostList` | `label(id) { posts }` |
| 7.6 | `GET /archive` | `ArchiveMonth[]` | `archive { info }` |
| 7.7 | `GET /archive/{year}/{month}` | `PostSummary[]` | `archive { posts(year, month) }` |
| 7.8 | `GET /canteen/{isoYear}/{isoWeek}` | `CanteenDay[]` | `canteen(year, week)` |
| 7.9 | `GET /canteen/current` | `{ weeks: CanteenWeek[] }` | the Angular site's own week arithmetic |
| 7.10 | `GET /events/{year}/{month}` | `Event[]` | `events(year, month)` |
| 7.11 | `GET /menu` | `MenuItem[]` | `menu` |
| 7.12 | `GET /pages/{slug}` | `Page` | `page(slug)` |
| 7.13 | `GET /colleagues` | `Colleague[]` | `colleagues` |
| 7.14 | `GET /notices` | `Notice[]` | hard-coded Angular alert list |
| 7.15 | `GET /banners` | `Banner[]` | hard-coded Angular banners |
| 7.16 | `GET /settings` | `SiteSettings` | hard-coded Angular footer |
| 7.17 | `GET /diaktoll` | `DiaktollIssue[]` | hard-coded Angular Diáktoll viewer |
| 7.18 | `GET /openapi.json` | OpenAPI 3.1 document | backend2's GraphiQL page |

### 7.1 `GET /posts`: newest published posts, cursor-paged

Serves the home list, its "Több betöltése" button and the featured carousel.

| Parameter | In | Type | Default | Rule |
|---|---|---|---|---|
| `limit` | query | int | 20 | 1 to 100 |
| `before` | query | cursor | none | Only posts strictly older than the cursor (5.3) |
| `featured` | query | `true` or `false` | `false` | `true` keeps only featured posts. `false` or absent means **no filter** (all published posts), not "non-featured": backend2's semantics. |

Response `200`: `PostList`.

Semantics:

1. Visible posts (section 3), plus `featured = true` when asked.
2. With `before`, the keyset condition of 5.3.
3. `ORDER BY date DESC, id DESC`, `limit + 1` rows; the extra row only sets `hasPreviousPage`.
4. Authors and labels are loaded in batches for the whole page. The number of queries per request does not depend on `limit` (backend2 runs one author and one label query per post, research: SYNTHESIS §5.2).
5. No visible post at all gives `{ "items": [], "pageInfo": { "endCursor": null, "hasPreviousPage": false } }`.

Tests: paging with `limit=2` over the fixture visits every visible post exactly once, in order, including the backdated post (17.1); `hasPreviousPage` is false exactly on the last page; with `featured=true` the flag reflects featured posts only; the empty database gives the empty envelope; `featured=yes` and `limit=0`, `limit=101`, `limit=+5` give `400`.

### 7.2 `GET /posts/search`: substring search over published posts

Serves `/search/term/:term`. Semantics follow [ADR 0020](adr/0020-search-and-hungarian-ordering.md). The header search works today, so this endpoint preserves a working feature and makes it better; it does not repair a broken one (research: SYNTHESIS §5.8).

| Parameter | In | Type | Default | Rule |
|---|---|---|---|---|
| `q` | query | string | required | Trimmed. 1 to 200 characters. Missing, empty or white-space only gives `400 invalid_query` (DEC-3b). |
| `limit`, `before` | query | | | As 7.1 |

Response `200`: `PostList`.

Semantics:

1. Visible posts whose title, description or plain-text body contains `q` as a substring.
2. The plain-text body is the derived column of [ADR 0020](adr/0020-search-and-hungarian-ordering.md): tags stripped and entities decoded, maintained on every write. Search never runs over raw HTML.
3. Matching is case- and accent-insensitive: `unaccent(lower(column COLLATE hu_icu)) LIKE unaccent(lower(pattern COLLATE hu_icu)) ESCAPE '\'` ([ADR 0020](adr/0020-search-and-hungarian-ordering.md), Folding). The collation sits inside `lower()`, because under the C collation `lower()` leaves `Ü` and `Ő` unchanged. `UNNEP` matches `Ünnep`; `oszi` matches `Őszi`; `eredmenyek` matches `eredmények`.
4. `%`, `_` and the escape character `\` in `q` match literally (DEC-3a). backend2 passed them through as wildcards.
5. Internal white space is part of the substring: `q=tanév nyitó` matches only that sequence. There is no stemming, no word splitting and no ranking.
6. Ordering, paging and page info as 7.1. Results are newest first, not ranked by relevance.
7. The combining accents that `unaccent` knows are dropped on both sides: in PostgreSQL 18 U+0300 to U+0362, every accent of Hungarian among them, and the enclosing marks U+20DD to U+20E0 and U+20E2 to U+20E4. So a letter written as a plain letter and a combining accent, as macOS writes file names, is the same as the letter with its accent, in `q` and in a post's texts. It also means that a `q` of nothing but such accents is an empty text once folded, which every post contains: it answers every visible post, as in the admin's lists. It is not refused, because 2.5 counts the characters as typed. Every other combining mark is a character like any other, so a `q` of one finds only the posts that hold it.
8. Page info is computed within the matches. `before` is a position (5.2) here too: a cursor that names a post that does not match gives the matches below it.
9. There is no `featured` parameter: the table above is complete. One that is sent is ignored, like every unknown parameter (2.1).

`q` is checked last, after `limit` and `before` (section 8). Its `400` says which rule was broken, and no answer repeats the term, which is the visitor's text. The term reaches PostgreSQL as a bound value only. No log line of backend3 holds it either: Loco's log span shows the address of a search with `redacted` in the place of its whole query (`src/controllers/logger.rs`; [ADR 0141](adr/0141-what-people-search-for-kept-out-of-the-log.md)).

A search uses the database only when it has its turn: one or two run at once, in the order in which they arrive, so that searches leave connections to every other route ([ADR 0130](adr/0130-a-share-of-the-database-pool-for-the-public-searches.md)). A search that gets no turn within 2 seconds, or then no connection, answers `503 server_busy` with `Retry-After` (section 8). A `400` needs no turn.

Delta against backend2: the body is searched as text, so accented words inside bodies are found. backend2 runs `LIKE` over entity-encoded HTML, which cannot match 43 % of body word tokens (research: SYNTHESIS §5.8).

Tests: case and accent folding on all three fields, with each of á é í ó ö ő ú ü ű in upper and lower case; a word split by inline markup in the stored HTML (for example `<b>Ün</b>nep`) is found; an entity-encoded letter in a body is found by its decoded form; `50%` and `a_b` match only literally; tag names and attribute values (`href`, `class`) never match; an unpublished or trashed post never matches; `q` of 200 characters is accepted and of 201 is rejected; `q` containing `%00` gives `400`; while every turn is taken, the next search gives `503`, a refused parameter its `400`, and another route its `200`.

### 7.3 `GET /posts/{id}`: one post, or a draft in preview

Serves `/posts/:id` and `/posts/preview/:id?token=`.

| Parameter | In | Type | Rule |
|---|---|---|---|
| `id` | path | int | 2.5 |
| `token` | query | string | Optional preview token (2.5) |

| `token` | Returns `200 PostDetail` when | Otherwise |
|---|---|---|
| absent | the post is visible (section 3) | `404 not_found` |
| present, any value | the post is unpublished, not in the trash, and its preview token equals `token` byte for byte | `404 not_found` |

Rules:

- A published post is never returned when a token is given, as in backend2 (research: SYNTHESIS §5.4). The Angular page navigates to `/404` on any error, so `404` keeps its behaviour.
- An empty `token=` counts as present and matches nothing.
- Token format is the admin's concern ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)): a token is created with the draft and can be regenerated, which invalidates the old link. New tokens must be URL-safe because every hop on the way, the Angular router included, turns `+` into a space. Legacy tokens are 80 characters of `[A-Za-z0-9]`, are already URL-safe and are imported unchanged (research: SYNTHESIS §5.7).
- A preview of a legacy draft without a date renders `date` as today's Europe/Budapest date: the value the admin would set on the next save (research: DECISIONS 21). A preview of a draft without an author renders `author: null`. The admin offers no preview link for such a draft (open item O-6, settled), but a link handed out while the draft had an author still opens it after the author is removed, until the link is regenerated.
- Preview responses carry `Cache-Control: no-store` and no `ETag`, and are not counted (section 15).

Tests: a published post by id; an unpublished post without a token gives `404`; the right token gives the draft; a wrong token, an empty token and the token of another draft give `404`; a published post with its old token gives `404`; a trashed draft with its token gives `404`; a legacy 80-character token works; headers on preview responses.

As built (`src/controllers/v1/posts.rs`):

- Every `404` of a token is the `404` of a missing post, byte for byte, so the answer never tells a wrong token from a replaced one, a published post, a trashed one or a missing id. The id, the state and the token are one condition of one query, in which PostgreSQL compares the token's bytes.
- The token is a secret. Loco's log span holds a request's whole address on every line that the request logs, so `src/controllers/logger.rs` shows Loco's logger the address of a preview with `token=redacted` as its query ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9).
- A draft without a date, an author or an index image logs no warning. One whose author is in the trash, which the admin refuses ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §3), answers `author: null` with the warning that a published post logs.

### 7.4 `GET /authors/{id}` and `GET /authors/{id}/posts`

Serve `/search/author/:id`. The Angular site uses only the post list; `/authors/{id}` exists because GraphQL exposed `author(id)` and a page heading may want it.

- `GET /authors/{id}`: `200 Author`, or `404 not_found` when the author does not exist or is in the trash.
- `GET /authors/{id}/posts`: `200 PostList` of the author's visible posts, with `limit` and `before` as in 7.1, ordered as 7.1. `404 not_found` when the author does not exist or is in the trash. An existing author without posts gives `200` with empty `items`.
- No `featured` parameter (DEC-8). One that is sent is ignored, like every unknown parameter (2.1).

Both paths read the author first, through the finder that leaves the trash out, so a trashed author is `404` on both even while a published post still names it, which the admin prevents (section 3) and only a change of the row outside the admin brings about. The `404` of a trashed author has the bytes of a missing author's. `before` is a position (5.2) here too: a cursor that names another author's post, or a post that has since been unpublished, trashed or given to another author, gives the author's posts below it. The four fields of `Author` (6.4) are all that the API shows of an author.

Delta against backend2: the list is paged (DEC-6b). backend2 returns the whole list ordered by date only. A missing author is now an HTTP `404`, which reaches the Angular branch that shows "Nincs találat!"; today the page shows "Ismeretlen hiba történt!" (research: SYNTHESIS §5.17.2).

Tests: an author with more than `limit` posts pages completely; page info is computed within the author; posts with the same date are ordered by id descending; an author in the trash, whose posts are all in the trash too, gives `404` on both paths.

### 7.5 `GET /labels/{id}` and `GET /labels/{id}/posts`

Serve `/search/label/:id`. The same rules as 7.4, with "posts carrying the label" in place of "posts of the author". A label in the trash gives `404` on both paths and disappears from every post's `labels`.

Both paths read the label first, through the finder that leaves the trash out, and the `404` of a trashed label has the bytes of a missing label's. Here that matters in daily use: unlike an author, a label goes to the trash while posts carry it, and they keep their links ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §3). A post is in the list once however many labels it carries, and `before` is a position (5.2) for a post that does not carry the label, or no longer does, too. The three fields of `Label` (6.4) are all that the API shows of a label.

The import merges labels with equal names into one ([data-migration.md](data-migration.md) §8.1, D8). The ids that it merges away give `404` on both paths, like any label that does not exist (research: DECISIONS R9, D13): the API neither redirects to the label that was kept nor names it, and the database stores no merge map. On the legacy site 3 label ids are concerned; every run's report lists them with the labels that were kept.

Tests: as 7.4; a post with several labels appears once in each label's list; page info is computed within the label (backend2 reports `hasPreviousPage: true` for a label with a single post); after an import that merged two labels (17.2), the merged id gives `404` on both paths and the kept label's list has every post of either once.

### 7.6 `GET /archive`: months that have published posts

Serves the `/archive` page's month list. No parameters.

Response `200`: `ArchiveMonth[]`, one row per (year, month) of the `date` of visible posts, ordered `year DESC, month DESC`. `count` is the number of visible posts in that month. Months without posts are absent. The months are those of the Europe/Budapest calendar: the query groups by the month of `date AT TIME ZONE 'Europe/Budapest'` ([ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md) point 10). It counts the posts on every request, so no stored count can go out of date.

There is no 1970 bucket: the importer turns the legacy `1970-01-01` dates of drafts into `NULL` (research: DECISIONS 20), and gives a published post with that date the date that its signed D5 entry names, never `1970-01-01` ([data-migration.md](data-migration.md) §8.1; research: DECISIONS R53 (D233)).

Tests: counts per month; a trashed or unpublished post is not counted; ordering across a year boundary; the empty database gives `[]`.

### 7.7 `GET /archive/{year}/{month}`: the posts of one month

Serves an opened month panel on `/archive`.

| Parameter | In | Type | Rule |
|---|---|---|---|
| `year` | path | int | 1 to 9999, else `400 invalid_date` |
| `month` | path | int | 1 to 12, else `400 invalid_date` |

Response `200`: `PostSummary[]` (a plain array, not paged) of visible posts with `first day of month <= date < first day of next month`, ordered `date DESC, id DESC`. The `id DESC` tie-break is new. An empty month gives `[]`. The page reads `id`, `title`, `date` and `description`.

The two first days are compared as the Europe/Budapest midnights that `posts.date` stores. `src/domain/calendar_month.rs` converts them through the module of [ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md); every month of the years 1 to 9999 has both, also the months in which the clocks change. A month after 2099, the last year of a stored date ([ADR 0041](adr/0041-budapest-midnight-parity-and-a-two-sided-tz-data-procedure.md) §2), is an empty month. The `description` of a `400` names the parameter that is wrong, the year when both are.

Tests: month bounds (the first and last day of a month are inside, the first day of the next month is outside); December rolls over into January of the next year; `year=0`, `year=10000`, `month=0`, `month=13` and `month=ab` give `400`; `year=1` and `year=9999` give `200`.

### 7.8 `GET /canteen/{isoYear}/{isoWeek}`: one ISO week of menus

The primitive behind the canteen page.

| Parameter | In | Type | Rule |
|---|---|---|---|
| `isoYear` | path | int | ISO week-numbering year, 1 to 9999 |
| `isoWeek` | path | int | 1 to 52, or 53 in a long ISO year. A week that does not exist gives `400 invalid_week`, never `500` and never `[]`. |

Response `200`: `CanteenDay[]` for Monday to Sunday of that ISO week, `ORDER BY date ASC`. Only days that have a visible row are returned; missing weekdays are not padded. ISO week 1 of 2026 runs from 2025-12-29 to 2026-01-04.

backend2 answers HTTP 500 for a week that does not exist (fixed by backend2 PR #258, research: SYNTHESIS §5.11). The Angular site sends the calendar year with `getISOWeek(now) + 1`, so it asks for such a week in the last days of December. The table shows what that means and what this API answers:

| Budapest date | Angular sends today | backend2 before #258 | backend3 for the same request | Correct weeks (7.9) |
|---|---|---|---|---|
| 2025-12-22 to 2025-12-28 | (2025, 52) and (2025, 53) | 500 | `400 invalid_week` for (2025, 53) | 2025-W52, 2026-W01 |
| 2025-12-29 to 2025-12-31 | (2025, 1) and (2025, 2) | wrong weeks from January 2025 | the same wrong weeks (the request is valid) | 2026-W01, 2026-W02 |
| 2026-12-28 to 2026-12-31 | (2026, 53) and (2026, 54) | 500 | `400` for (2026, 54) | 2026-W53, 2027-W01 |
| 2027-01-01 to 2027-01-03 | (2027, 53) and (2027, 54) | 500 | `400` for both | 2026-W53, 2027-W01 |

The rewrite does not deploy #258 to backend2 ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)). backend3 answers these requests with `400 invalid_week`.

The server cannot repair a wrong request. The Angular adapter must therefore use `/canteen/current` (7.9) or compute the ISO week-year itself (section 18).

Tests: the week that spans the new year returns days from both calendar years; 2026-W53 exists, 2025-W53 does not; weeks 0 and 54 give `400`; a legacy day with no dishes gives `menus: []`; two dishes of one course are ordered by their slot position, not by id; a dish in the trash is absent (defensive, the admin refuses it); a Saturday row inside the week is returned.

### 7.9 `GET /canteen/current`: this week and next

The Angular site computes "this ISO week and the next" itself and gets it wrong at the year end (7.8; research: SYNTHESIS §5.11.2). This endpoint moves the arithmetic to the server, for every client (DEC-9). No parameters.

Response `200`:

```json
{
  "weeks": [
    { "isoYear": 2026, "isoWeek": 53, "days": [] },
    { "isoYear": 2027, "isoWeek": 1, "days": [] }
  ]
}
```

Rules:

- `weeks` always has exactly two entries: the ISO week that contains today in Europe/Budapest, then the following ISO week. `days` follows 7.8, so a week without a visible day has `days: []` and keeps its place. The OpenAPI document publishes the answer as the schema `CurrentCanteenWeeks`, with exactly two items.
- On Saturday and Sunday "this week" is still the week that contains today, as on the Angular page today.
- The answer changes at Monday 00:00 Europe/Budapest, not at 00:00 UTC.
- It changes then although no row changed, and the caching of section 9 covers that: a client revalidates before every use, and the body names its weeks, so the `ETag` changes with them, also between two weeks without a menu. An answer kept from last week never gets a `304` in the new week.
- Both weeks come from one reading of the application's clock (`src/domain/canteen/current.rs`), and their days from one query, so an answer never pairs weeks or menus of two instants.

Tests, with an injected clock: 2025-12-22 gives 2025-W52 and 2026-W01; 2025-12-30 gives 2026-W01 and 2026-W02; 2026-12-28 gives 2026-W53 and 2027-W01; 2027-01-02 gives 2026-W53 and 2027-W01; 2027-01-04 gives 2027-W01 and 2027-W02; an instant on a Sunday at 23:30 UTC in summer time is already the next Monday in Budapest and gives the next week.

### 7.10 `GET /events/{year}/{month}`: events on a month's calendar grid

Serves `/events`. The calendar asks for the month it shows, displays Monday-to-Sunday rows including days of the neighbouring months, and filters again on the client. Fetching too much is harmless; fetching too little loses events.

| Parameter | In | Type | Rule |
|---|---|---|---|
| `year` | path | int | 1 to 9999, else `400 invalid_date` |
| `month` | path | int | 1 to 12, else `400 invalid_date` |

Response `200`: `Event[]`.

Semantics (the fixed form of backend2 PRs #248 and #249):

1. `start` is 00:00 Europe/Budapest of the Monday on or before the 1st of the month.
2. `end` is 00:00 Europe/Budapest of the first Monday on or after the 1st of the next month. It is exclusive.
3. Both are converted to instants (section 4). An event is returned when `dateTo >= start` and `dateFrom < end`.
4. `ORDER BY dateFrom ASC, id ASC`. The `id` tie-break is new.
5. Date arithmetic is checked. No year in 1 to 9999 can cause an error.

| Month | Grid `[start, end)` | backend2's deployed end |
|---|---|---|
| September 2026 (starts on a Tuesday) | 2026-08-31 to 2026-10-05 | Sunday 2026-10-04 00:00, so events on that Sunday are lost |
| May 2026 (ends on a Sunday) | 2026-04-27 to 2026-06-01 | Sunday 2026-06-07 00:00, a spare week |
| February 2027 (February and March both start on a Monday) | 2027-02-01 to 2027-03-01 | Sunday 2027-03-07 00:00, a spare week |

The newest legacy event is from January 2023, and the Angular header link to `/events` is disabled, so the fix has no visible effect today (research: SYNTHESIS §5.11).

Tests: an event on the last Sunday of the grid is returned; an event that starts before `start` and ends inside is returned; an event that ends exactly at `start` is returned (inclusive) and one that starts exactly at `end` is not; summer-time and winter-time events render their wall times; an event stored inside the autumn overlap renders its wall time; equal `dateFrom` values are ordered by id; a trashed event is absent; `month=13` gives `400`.

As built (`src/domain/calendar_month.rs`, `src/controllers/v1/events.rs`):

- The grid is `CalendarMonth::grid_bounds`, beside the bounds of the archive month (7.7), and the path is read by the archive month's own function, so the two routes refuse the same texts with the same words; the `description` of a `400` names the parameter that is wrong, the year when both are.
- Every month of the years 1 to 9999 has its grid. January of the year 1 starts on a Monday, so no grid needs a day before that year, and the grid of December 9999 ends on 10000-01-03; chrono and PostgreSQL hold both. Every day whose midnight the clocks skipped or gave twice in Budapest is a Sunday, but for one Thursday (1945-11-01), so each bound is one instant ([ADR 0041](adr/0041-budapest-midnight-parity-and-a-two-sided-tz-data-procedure.md)). A test walks all 119,988 months.
- `dateFrom` and `dateTo` are compared, and the events ordered, as the stored instants. In the hour that the clocks repeat in autumn the texts of `dateFrom` can therefore go back from one event to the next.
- An event that is longer than the grid is on it, and an event is on the grid of every month that it touches.
- One query reads the events, however many there are. The index `events_starts_at_ends_at_idx` serves it when it saves reads: PostgreSQL uses it for the early months of a long calendar, and scans a table of a few hundred events, which fits in a few pages.
- A stored time with a fraction of a second, which no write path leaves behind, is a `500` whose log line names the event; it is never rounded.

### 7.11 `GET /menu`: the navigation tree of the information pages

Serves the `/information` redirect guard and the sidebar of `/information/:slug`. No parameters.

Response `200`: `MenuItem[]`, the whole tree in one response (backend2 needed one query per item).

Semantics:

1. Visibility per section 3. An item in the trash hides its children. A `page_link` item whose page is missing, hidden or in the trash is omitted together with its children (DEC-4b); otherwise the sidebar would build `/information/null`.
2. Two levels: root items and their children (research: DECISIONS 23b). Every child has `children: []`.
3. Siblings are ordered by their stored position, then by id ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)). The importer assigns positions that reproduce today's served order, in which the 5 legacy items without a nested-set position come first in their section (research: DECISIONS 23b; expected order in 17.2).
4. `slug` for a `page_link` is the visible page's slug; `link` and `slug` otherwise follow 6.8.

As built (`src/domain/public_menu.rs`, `src/controllers/v1/menu.rs`):

- The whole menu comes from one query, the live items joined with the visible pages of 7.12, so the tree and the slugs are of one moment and more items never mean more queries.
- The OpenAPI document publishes one schema, `MenuItem`, whose `children` refers to itself. That `children` is always `[]` on a child is said in its description: a rule for it would put a second schema beside the reference, which generated clients turn into a second type.
- The admin refuses an item on a third level and a link that [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.2 does not allow (an `internal_link` that is no path of the site, an `external_link` that is no absolute `http` or `https` URL with a host), but no constraint of the table does. Such a row, written by hand, is left out of the answer with everything under it, and logged once per process with its id and never its text, so a `javascript:` address cannot reach the site and one wrong row does not take the menu away. A row that the table's CHECKs refuse, such as one of an unknown `type`, is a `500` whose log line names the row.

The Angular guard on `/information` redirects to the first root item of type `page_link`, which is `iskola-tortenet` today.

Tests: the order of roots and children; `page_link`, `internal_link` and `external_link` items render their fields; a `page_link` to a hidden page and to a trashed page is omitted; a trashed root hides its children; the response has no third level.

### 7.12 `GET /pages/{slug}`: a CMS page

Serves `/information/:slug` and `/pages/:slug`.

| Parameter | In | Type | Rule |
|---|---|---|---|
| `slug` | path | string | Exact byte match (DEC-14) |

Response `200`: `Page`. `404 not_found` when no visible page has exactly this slug.

Rules:

- Slugs are unique in the schema, so no "which row wins" rule is needed (DEC-14). The 39 legacy slugs are unique and all match `^[a-z0-9-]+$`. Unique means among the pages outside the trash: a page in the trash may have the slug of a visible one, and is never the one answered.
- Matching is exact. backend2 matches through a case- and accent-insensitive collation, so `/pages/Beiskolazas` finds a page today and gets `404` here. Every slug the Angular templates hard-code is lower-case ASCII.
- Behaviour change accepted: an unknown slug on `/information/:slug` renders a blank article today; with `404` the Angular page redirects to `/404`. `/pages/:slug` renders nothing today for an unknown slug (backend2 returns `null`); with `404` it also redirects to `/404`.
- The body goes through the read path of [editor.md](editor.md) §8.2, as a post's does (7.3): `""` for a body that the sanitiser refuses, and `503 server_busy` with `Retry-After` when it gets no turn at the sanitiser in time (section 8).

Tests: a published page; a hidden page and a trashed page give `404`; an upper-case variant of a slug gives `404`; `name` equals `title` and the internal note appears nowhere in the body; `extras` is `{}`; `template` is `page`.

### 7.13 `GET /colleagues`: staff list

Serves `/misc/colleagues`. No parameters.

Response `200`: `Colleague[]` of visible colleagues as one flat list. The site groups them by `category` (6.10); the API does not group.

Ordering ([ADR 0020](adr/0020-search-and-hungarian-ordering.md)): by `name` with the ICU collation for Hungarian (`hu`), after removing a leading `Dr. ` for the comparison only; ties by id, ascending. backend2 does the same in process, but only when `name` is selected (research: SYNTHESIS §5.4). Hungarian order differs from byte order: a long vowel sorts with its short pair (`Ábrahám` before `Adorján`); `ö`, `ő`, `ü` and `ű` are letters of their own after `o`, `ó`, `u` and `ú` (`Ormos` before `Őszi`); `cs`, `dz`, `dzs`, `gy`, `ly`, `ny`, `sz`, `ty` and `zs` are letters of their own after their first letter (`Cukor` before `Csonka`).

The Angular reducer re-sorts each bucket with a plain string comparison and pins one name first (research: SYNTHESIS §5.8). That is client behaviour; the API order is still the contract for every other consumer.

As built (`src/controllers/v1/colleagues.rs`, `colleagues::Model::live_in_public_order`):

- PostgreSQL sorts, in the one query of the answer, by the expression that the admin's list sorts by (`domain::colleagues::NAME_SORT`), so the two lists cannot put a name in two places. They differ only between equal names, which the admin lists by id descending ([ADR 0020](adr/0020-search-and-hungarian-ordering.md) §4). No index serves the order: the table holds a few dozen rows (section 10).
- The ignored prefix is exactly `Dr. `, once, as in backend2: a capital D, a dot and one space. `dr. ` and `Dr.` without the space count as part of the name, so such a colleague stands among the names with D, and of `Dr. Dr. ` the second counts.
- Two colleagues of one name, and one whose name differs only by the prefix, stand beside each other in the order of their ids.
- The four texts are answered as stored. The admin form writes `\n`; an imported text can hold the `\r\n` of the old admin's form, because the import keeps the texts verbatim ([data-migration.md](data-migration.md) §6.5), as backend2 answers them. A split on `\n` finds the lines of both and leaves a `\r` at the end, which HTML shows as white space. An empty text is `null` (2.1).
- `image` says where the photo is, not that the file is there: the API does not look at the volume (2.3).
- A `category` outside 0 to 4 needs a table without its CHECK `colleagues_category_known`. The answer is then a `500` whose log line names the row, as for a menu item that a CHECK refuses (7.11), so that no client gets a value that it throws on.

Tests: the Hungarian order fixture of 17.1 comes back in exactly that order; the `Dr. ` prefix is ignored for sorting and kept in `name`; every category value 0 to 4 appears; `awards` keeps its newlines; a colleague in the trash is absent; an item has exactly the fields of 6.10; `image` is percent-encoded.

### 7.14 `GET /notices` (release 1)

Serves the home-page alert strip. No parameters.

Response `200`: `Notice[]` of visible notices (section 3), ordered by priority (`high`, `medium`, `low`), then newest first by id. A notice disappears on the first request at or after its `visibleUntil`; there is no server cache to wait for.

As built (`src/domain/public_notices.rs`, `src/controllers/v1/notices.rs`):

- "Now" is one reading of the application's clock ([ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md)). The rule of section 3 is in one place, the query that reads the visible notices (`notices::Model::live_public_notices`).
- The answer changes at the end of a notice although no row changed, and the caching of section 9 covers that, as for `/canteen/current` (7.9): a client revalidates before every use, and the body without the notice has another `ETag`, so an answer kept from before never gets a `304` again.
- The order is that of the priorities themselves, not of their codes as words, which would put `low` between `high` and `medium`.
- One query reads the notices, however many there are, and no index serves it: a school's notices fit in a few pages, and PostgreSQL reads even 10,000 rows, all but one of them expired, in a few milliseconds.
- The admin refuses a link that is neither a path of the site nor an absolute `http` or `https` URL with a host, and an end after the year 9999, but no constraint of the table does. A notice with one, written by hand, is left out of the answer and logged once per process with its id and never its text, as a menu item is (7.11), so a `javascript:` address cannot reach the site and one wrong row does not take the other notices away. An empty link is `null` (2.1). A row that the table's CHECK refuses, one of an unknown `priority`, is a `500` whose log line names the row.
- An end that the server cannot read at all is a `500` too: PostgreSQL's `infinity`, or a year beyond the range of the server's date type (from 262143 on). The read of the table fails on it, so no notice can be left out and the log line names no row. Only SQL by hand can write such an end; a notice that never ends has `NULL`.
- No save stores a fraction of a second. An end written by hand with one is compared and sent exactly, for example `2026-10-14T10:00:00.250Z`, and never rounded.

Tests: an expired notice is absent; a notice whose `visibleUntil` is exactly now is absent; a notice without expiry is present; the priority order, and the newest first within one priority; `visibleUntil` is rendered in UTC with `Z`, in winter and in summer; a notice is there just before its end and gone at it, and the `304` for the answer ends with it; a message with `<` and `&` is sent as stored.

### 7.15 `GET /banners` (release 1)

Serves the partner banners on the home page. No parameters.

Response `200`: `Banner[]` of visible banners (section 3), ordered by the editor-defined position, then id. [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) seeds today's three banners at the cut-over.

As built (`src/domain/public_banners.rs`, `src/controllers/v1/banners.rs`):

- The rule of section 3 is in one place, the query that reads the visible banners (`banners::Model::live_public_banners`), over the flag that the admin shows and sets.
- The order does not rely on the dense positions of [ADR 0082](adr/0082-the-partner-banners-order-kept-dense-not-a-content-update.md): a gap changes nothing, and two banners at one position, which a unique index keeps out, go by their id.
- One query reads the banners, however many there are. There is no server cache, so a save, a move or a delete in the admin is in the next answer.
- The admin refuses a banner without an alternative text, one with a link that is neither a path of the site nor an absolute `http` or `https` URL with a host, and one whose image is no image file of the media library, but no constraint of the table does: its `alt` is only `NOT NULL`, and its `image` only starts with `uploads/`. A banner written by hand with an empty `alt` (white space alone included), with such a link or with an image path that names no file is left out of the answer and logged once per process with its id and never its texts, as a menu item is (7.11), so no answer has an empty `alt` or a `javascript:` address, and one wrong row does not take the other banners away. The image path must be one that the media library can name (`library_refs::stored_file`). That is stricter than the rule of 2.3: a segment that hides a `/`, a `\`, a NUL or a leading dot behind percent-encoding (`%2F`, `%5C`, `%00`, a leading `%2E`) leaves the banner out too. The admin shows the image of such a path as missing. The lengths that a save limits are not checked again, so a longer `alt` or `link` is sent as stored. Whether the file is on the volume is not asked, as for every other image (2.3).
- A row that the table's CHECKs refuse, one with an image outside `uploads/` or a height outside 1 to 1000, is a `500` whose log line names the row.

Tests: order; two banners at one position go by their id; a hidden banner and a trashed banner are absent; an image path with spaces and accents is percent-encoded; the members are exactly those of 6.12; a move, an edit, a delete and a restore are in the next answer with a new `ETag`; a text with `<` and `&` is sent as stored; a banner with an empty `alt`, with a link of neither form or with an image that names no file is left out, and logged once.

### 7.16 `GET /settings` (release 1)

Serves the footer's contact block. No parameters.

Response `200`: `SiteSettings`, a single object. [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) seeds it from the values today's footer shows. A field nobody filled is `null`; `phones` is then `[]`.

Tests: the empty record; a filled record with two phone numbers, one with a label; the leading zero of `omIdentifier` survives.

### 7.17 `GET /diaktoll` (release 1)

Serves `/misc/diaktoll`. No parameters.

Response `200`: `DiaktollIssue[]` of published issues that are not in the trash (section 3), ordered `issueDate DESC, id DESC`, at most the 100 newest (section 10). [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) seeds one issue for the legacy PDF under `/storage/uploads/diaktoll/`, so the page keeps its only issue when the Angular viewer switches. Its path does not change (research: DECISIONS 26).

As built (`src/domain/public_diaktoll.rs`, `src/controllers/v1/diaktoll.rs`):

- One query (`diaktoll_issues::Model::live_public_issues`) holds the rule of section 3, the order and the cap, so PostgreSQL sends at most 100 rows. The cap is one constant, `domain::public_diaktoll::MAX_ISSUES`.
- The admin takes as the PDF only a `.pdf` file of the media library below `uploads/diaktoll/`, and as the cover only an image of the library below `uploads/`; the table's CHECKs hold the two folders alone. SQL by hand can therefore store another path in the right folder. With such a PDF the issue is left out, as a menu item whose link does not have the form of its kind is (7.11), so one wrong row does not take the other issues away; with such a cover the issue stays and `coverImage` is `null`, as a missing file reference is (2.3). Both rules are stricter than the path rule of 2.3: a cover `uploads/a.txt` is `null` too, because it is no image by its name. Each is logged once per process with the issue's id, never the path. An issue that is left out still takes one of the 100 places.
- A file outside its folder, which a CHECK of the table refuses, is a `500` whose log line names the row. So is a date without a calendar day to send, as in the public posts and canteen days. The CHECK refuses such a date when it is no Budapest midnight, but SQL by hand can store two kinds that it lets by and that the admin refuses: a summer day after 2099, whose midnight PostgreSQL and the server do not share ([ADR 0041](adr/0041-budapest-midnight-parity-and-a-two-sided-tz-data-procedure.md) §2), and a day of a year outside 0001 to 9999. A date that the server cannot read at all (PostgreSQL's `infinity`) is a `500` too, but the read of the table fails on it, so the log line names no row.
- Whether a file is on the volume is not asked: the URL of a missing file is sent, and the media server answers it with `404`.

Tests: order, and of one date the higher id first; an unpublished issue and a trashed issue are absent; with 101 published issues only the 100 newest are returned; an issue has exactly the fields of 6.14; `coverImage` is `null` when not set; the `pdf` URL for the legacy file is byte-identical to the URL the Angular viewer hard-codes today; the media server answers each URL with the file and `Access-Control-Allow-Origin: *`; an issue whose PDF no save accepts is left out; a date without a calendar day to send is a `500` that names the row, also when the CHECK lets it by.

### 7.18 `GET /openapi.json`

The OpenAPI 3.1 document that utoipa generates from the DTOs ([ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)). It replaces backend2's GraphiQL page as the browsable description and the draft hand-written YAML of research: gap-10 §8. An insta snapshot pins it; a test checks that every `/api/v1` route that `cargo loco routes` lists is documented in it. The Backstage catalogue entity of the API points at it.

Operational endpoints (`/_ping`, `/_health`, `/_readiness`, `/metrics`) are not part of this contract; [ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) and [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) decide what is routed publicly.

## 8. Errors

Every `4xx` and `5xx` body under `/api/v1` is `application/json` in the `Error` shape (6.15), produced through Loco's `ErrorDetail` (DEC-11), except the `405` below, which keeps axum's empty body. User input never causes a `500`.

| HTTP | `error` | When | Example `description` |
|---|---|---|---|
| 400 | `invalid_limit` | `limit` is not digits or is outside 1 to 100 | `limit must be an integer between 1 and 100` |
| 400 | `invalid_cursor` | `before` cannot be decoded (5.2) | `Wrong cursor format` |
| 400 | `invalid_query` | `q` missing, empty after trimming, longer than 200 characters or containing U+0000; `featured` is not `true` or `false` | `q must not be empty` |
| 400 | `invalid_id` | a path `{id}` that 2.5 rejects | `id must be a positive integer` |
| 400 | `invalid_date` | `year` or `month` that 2.5 rejects | `month must be between 1 and 12` |
| 400 | `invalid_week` | `isoYear` or `isoWeek` that 2.5 rejects, or a week that does not exist in that year | `week 53 does not exist in 2025` |
| 404 | `not_found` | the resource does not exist or is not visible (section 3); a wrong or stale preview token; an unknown path under `/api/v1` | `Resource was not found` |
| 405 | none | a method other than `GET`, `HEAD` or `OPTIONS`, which gets the CORS preflight answer of 2.1 (open item O-10) | axum's default, with `Allow: GET,HEAD`; clients must not rely on a body |
| 500 | `internal_server_error` | a database failure or a bug | no internal details |
| 503 | `server_busy` | a stored body that must go through the sanitiser (editor.md §8.2) found no free permit in time ([ADR 0108](adr/0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md) §2), or a search got no turn or no connection in the database in time (7.2, [ADR 0130](adr/0130-a-share-of-the-database-pool-for-the-public-searches.md)); the response carries `Retry-After`, and the client may repeat the request after that many seconds. A script on another origin sees the status but cannot read the header, because `Retry-After` is not a CORS-safelisted response header and the CORS layer of 2.1 exposes none; the SSR pod and same-origin clients read it | `The server is busy and did not complete the request; try again after the seconds in the Retry-After header` |

Rules:

- Validation runs before any database query, in the pure parameter module of 2.5.
- When several parameters are wrong, the first failing check in this order wins: path parameters, then `limit`, `before`, `featured`, `q`. Tests pin the order so the code stays deterministic.
- An unknown path under `/api/v1` answers the JSON `404` for every method, `OPTIONS` included (2.1). Loco's `fallback` middleware cannot produce it: it is a development welcome page, off in every environment ([ADR 0004](adr/0004-admin-ui-lives-in-admin-and-ships-in-the-backend3-image.md) §3). The router's own fallback (`src/controllers/not_found.rs`) answers an unknown `/api/v1` path with this `404`, and an unknown `/api/admin` path with the admin error envelope (Verseghy/website_backend3#186, open item O-3). It is the only place that answers unknown paths; the public router has no fallback of its own.
- backend1's public REST API is retired ([ADR 0032](adr/0032-backend1-s-public-rest-api-retired.md), parity PUB-14; its newsletter routes are parity NWS-02). Its routes (`/api/posts/getPost` and the rest of `website_backend@0dead98:routes/api.php`) answer the same JSON `404` with `Cache-Control: no-store`, but without the CORS header, which belongs to `/api/v1` only. Every other unknown path outside the two APIs keeps the plain-text `404`.
- Error responses carry `Cache-Control: no-store`, no `ETag`, and the CORS header.

## 9. Caching

There is no server-side response cache. Every request reads PostgreSQL, so an admin edit is visible on the next request ([ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md)). Browsers and the SSR pod may keep a copy but must revalidate it (DEC-12).

| Response | `Cache-Control` | `ETag` | Notes |
|---|---|---|---|
| `200` from any public endpoint, `openapi.json` included | `no-cache` | weak, `W/"<hash of the JSON body>"` | A request with a matching `If-None-Match` gets `304 Not Modified` without a body. |
| `200` preview (`/posts/{id}?token=`) | `no-store` | none | Unpublished content must not stay in any cache. |
| `4xx`, `5xx` | `no-store` | none | — |

Rules:

- Loco's `etag` middleware compares `If-None-Match` with the `ETag` that the response already carries; it never hashes bodies itself (research: SYNTHESIS §6.6). backend3 therefore puts the `ETag`, a hash of the serialised JSON, on every public response it builds, so that the middleware has something to compare. A `304` saves bandwidth, not the database query. Every `config/*.yaml` turns the middleware on explicitly.
- The `ETag` is `W/"<SHA-256 of the body in lowercase hex>"` (`src/domain/etag.rs`). Clients treat it as opaque; the OpenAPI document publishes it as a weak tag without naming the hash. The handlers answer a `200` through `controllers::v1::caching` (`cacheable_json`, or `preview_json` for a preview), which sets `Content-Type`, `Cache-Control` and the `ETag` together.
- The `ETag` is weak because the same JSON can be sent gzip-compressed or not; a strong validator would have to differ per content coding.
- The middleware compares the two header values byte for byte. A client that sends back the tag it received, as browsers do, gets the `304`; a list of tags, `*`, or the tag without `W/` gets the full `200`. RFC 9110 §13.1.2 would allow a `304` for those too, so that answer is longer than needed but never wrong. The OpenAPI document promises the `304` only for the tag sent back as received and says that the other forms *may* get the full answer, so a later Loco that matches them changes no documented semantic (2.1, "Versioning"). `tests/requests/public_caching.rs` pins the full answer for each of them, so a Loco bump that changes it fails there and updates this rule.
- The middleware builds the `304` anew and keeps only `ETag`, `Cache-Control`, `Vary`, `Expires`, `Date`, `Content-Location` and `Set-Cookie` of the `200` (loco-rs 1.4.0 `src/controller/middleware/etag.rs`); no public answer sets a cookie. It drops `Access-Control-Allow-Origin`, so a backend3 middleware right outside it (`NotModifiedCors`, placed by `App::middlewares`) adds the header back to every `304` under `/api/v1` (2.1). The secure headers, the request id and compression sit outside both and reach the `304` as usual.
- `Vary: Accept-Encoding` is set by the `200` helper itself, so that the `304` repeats it as RFC 9110 §15.4.5 asks. The compression middleware adds the same header to the other responses it compresses, never to a `304`, whose body is empty.
- Errors built by the framework, axum's `405` and Loco's `500` for a `loco_rs::Error`, carry no `Cache-Control` of their own. A layer of every `/api/v1` route (`caching::error_headers`) gives every `4xx` and `5xx` `no-store` and removes any `ETag`, so the row above holds whoever built the error. `tests/requests/public_caching.rs` checks the rows of this table for every `/api/v1` route of the route table.
- backend2 sends no caching headers at all, and its responses are `POST`s that no browser caches (research: SYNTHESIS §5.9). `no-cache` keeps the "edits are visible at once" behaviour while letting browsers revalidate cheaply.
- The Angular service worker caches no API response today: its four `dataGroups` match unused legacy `/api/posts/**`-style paths on the legacy host, not this host (research: SYNTHESIS §5.9). Nothing in this API depends on the service worker.
- Release 1 caches no public response ([ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md)). A later PR may use the in-memory cache only with a measurement that shows the need, such as p95 latency or database load. It never caches whole list responses, keeps values well below 64 KiB, gives every public entry an expiry of at most 60 seconds, and stays correct with the `Null` cache. That PR updates this section, because "visible on the next request" becomes "visible within a minute".
- One part of a public answer may come from the in-memory cache: the sanitised copy of a stored body whose integrity tag does not verify ([editor.md](editor.md) §8.2, [ADR 0108](adr/0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md) §1; research: DECISIONS R69 (D320)). It is kept for 60 seconds under the policy and the SHA-256 of the stored body, only when its value is at most 32 KiB, and every answer is the same with the `Null` cache. No whole response is cached, and an edit is still visible on the next request, because an edited body has another hash and so another key. `GET /posts/{id}` is the first public route that serves it.

## 10. Size limits

Paged lists are capped per request. Every other list has the stated bound in the table below, and `/diaktoll` also has a hard cap. These caps and bounds are the "capped public list sizes" of [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §4, which lists the same unpaged lists. `tests/support/public_sizes.rs` has the same table for the tests: every `/api/v1` route of Loco's route table says there, in its entry of the global suite (16.3), that its list is paged, that it is capped, which bound of the data keeps it short, or that it serves no list. Per-source connection and request limits are set on the router from day one, under [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §7.

| Endpoint | Paged | Default | Maximum | Natural size (legacy data, 2026-10-23) |
|---|---|---|---|---|
| `/posts`, `/posts/search`, `/authors/{id}/posts`, `/labels/{id}/posts` | yes | 20 | 100 per request | 541 published posts; the busiest author has 88, the busiest label 48 |
| `/archive` | no | — | — | one row per month since 2014-11: about 100 rows |
| `/archive/{year}/{month}` | no | — | — | the posts of one calendar month: at most a few dozen (87 in the busiest year) |
| `/canteen/{isoYear}/{isoWeek}` | no | — | — | at most 7 days |
| `/canteen/current` | no | — | — | 2 ISO weeks: at most 14 days |
| `/events/{year}/{month}` | no | — | — | events overlapping 4 to 6 weeks; no cap, because only editors enter them (293 in all) |
| `/menu` | no | — | — | 2 levels; 23 items |
| `/colleagues` | no | — | — | 70 |
| `/notices` | no | — | — | unexpired notices only (section 3); no cap, because only editors enter them; none at the cut-over |
| `/banners` | no | — | — | visible banners only (section 3); no cap, because only editors enter them; three at the cut-over |
| `/diaktoll` | no | — | the 100 newest issues | one issue at the cut-over |
| `q` | — | — | 200 characters | — |

The SSR pod reaches this API through the public router from inside the cluster (research: SYNTHESIS §1.4 F2), so the router probably sees every server-side render from one source address. Router limits per source address must leave room for that traffic (open item O-5).

## 11. Mapping to backend2 and the Angular site

The live Angular site sends 13 GraphQL operations from 10 files (research: SYNTHESIS §5.1). Paths below are relative to `website_frontend@f74c765:apps/frontend/src/app/`.

| # | backend2 operation (variables sent today) | Angular file | Angular route | REST v1 |
|---|---|---|---|---|
| 1a | `Posts {featured: false, last: 20}` | `modules/home/services/request.service.ts` | `/` post list | `GET /posts?limit=20` |
| 1b | `Posts {last: 20, before: endCursor}` | same | `/` "Több betöltése" | `GET /posts?limit=20&before=<endCursor>` |
| 1c | `Posts {featured: true, last: 20}` | same | `/` featured carousel | `GET /posts?featured=true&limit=20` |
| 2 | `Post {id}` and `Post {id, token}` | `modules/posts/services/request.service.ts` | `/posts/:id`, `/posts/preview/:id?token=` | `GET /posts/{id}`, `GET /posts/{id}?token=` |
| 3 | anonymous `archive { info }` | `modules/archive/archive.service.ts` | `/archive` | `GET /archive` |
| 4 | `Archive {year, month}` | same | `/archive`, opened panel | `GET /archive/{year}/{month}` |
| 5 | `CanteenTwoWeeks {year1, week1, year2, week2}` | `modules/canteen/services/canteen.service.ts` | `/canteen` | `GET /canteen/current` (or two `GET /canteen/{isoYear}/{isoWeek}`) |
| 6 | `EventsSeptember {year, month}` | `modules/events/services/request.service.ts` | `/events` | `GET /events/{year}/{month}` |
| 7 | `Page {slug}` | `modules/information/service/request.service.ts` | `/information/:slug` | `GET /pages/{slug}` |
| 8 | anonymous `menu` | same | `/information` guard, `/information/:slug` sidebar | `GET /menu` |
| 9 | `Page {slug}` (byte-identical to 7) | `modules/pages/services/request.service.ts` | `/pages/:slug` | `GET /pages/{slug}` |
| 10 | anonymous `colleagues` | `modules/misc/services/colleagues.service.ts` | `/misc/colleagues` | `GET /colleagues` |
| 11 | `AuthorQuery {authorID}` (no paging arguments) | `modules/search/services/search.service.ts` | `/search/author/:id` | `GET /authors/{id}/posts` |
| 12 | `LabelQuery {labelID}` (no paging arguments) | same | `/search/label/:id` | `GET /labels/{id}/posts` |
| 13 | `TermQuery {term}` with `last: 20` | same | `/search/term/:term` | `GET /posts/search?q=<term>&limit=20` |
| new | hard-coded `ALERT_MESSAGES` | `modules/home/services/alert.service.ts` | `/` alert strip | `GET /notices` |
| new | hard-coded images | `modules/home/components/banners/banners.component.html` | `/` banners | `GET /banners` |
| new | hard-coded contact block | `components/footer/footer.component.html` | footer of every page | `GET /settings` |
| new | hard-coded PDF URL | `modules/misc/modules/diaktoll-viewer/components/viewer/viewer.component.html` | `/misc/diaktoll` | `GET /diaktoll` |

`GET /authors/{id}` and `GET /labels/{id}` keep the GraphQL root fields `author(id)` and `label(id)` available; the Angular site does not call them.

backend2's 11 root fields map as follows: `posts`, `search` and `post` to 7.1 to 7.3; `author` and `label` to 7.4 and 7.5; `archive` to 7.6 and 7.7; `canteen` to 7.8 and 7.9; `events` to 7.10; `menu` to 7.11; `page` to 7.12; `colleagues` to 7.13.

## 12. REST draft decisions DEC-1 to DEC-18

The REST draft (research: gap-10 §6) left 18 decisions open with a recorded default each. The maintainer's answers of 2026-10-24 did not re-ask them: the recorded defaults stand unless an answered question overrides them (research: QUESTIONS, Appendix C). research: QUESTIONS Appendix C names three as touched (DEC-16 by Q38, DEC-17 by Q9, the menu order by Q23b). The answers of 2026-10-24 also bear on DEC-3a, DEC-4a, DEC-4b, DEC-5c to DEC-5f, DEC-6a and DEC-18, as the "Decided by" column shows.

| ID | Question | Chosen | Decided by |
|---|---|---|---|
| DEC-1 | Field naming | camelCase, byte-identical to backend2 (`indexImage`, `dateFrom`, `pageInfo.endCursor`, `hasPreviousPage`) | recorded default |
| DEC-2 | List envelope and cursor parameter | `{ items, pageInfo }` and `?before=` | recorded default |
| DEC-3a | `%` and `_` in a search term | escaped, matched literally | recorded default; Q38 |
| DEC-3b | Empty search term | `400 invalid_query` | recorded default |
| DEC-4a | Soft-deleted rows | excluded everywhere. The trash is now real for every entity, so this filter is no longer a no-op | recorded default; Q11, Q11b |
| DEC-4b | `page_link` to a missing or deleted page | the item is omitted, with its children; hidden pages count as not visible | recorded default; Q22 |
| DEC-5a | Post `content` NULL | `""` | recorded default |
| DEC-5b | Colleague `category` or `name` NULL | `0` and `""` on the wire; the schema forbids NULL | recorded default |
| DEC-5c | Post `date` NULL or `1970-01-01` | never null for a published post; the importer turns the 1970 dates of drafts into NULL and gives a published post with one the date that its D5 entry names ([data-migration.md](data-migration.md) §8.1); publishing requires a date that defaults to today; a preview of an undated draft shows today | recorded default; Q20, Q21 |
| DEC-5d | `index_image` NULL | `indexImage: null`, never a directory URL. Only a draft can have none: domain validation requires an index image on save, `CHECK (NOT published OR index_image IS NOT NULL)` backs it ([ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md)), and the legacy D3 post gets an image before the final dump ([ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md)) | recorded default; Q20 |
| DEC-5e | `author_id` NULL | nullable on the wire; never null for a published post (importer resolution list, publish requires an author); an author cannot be trashed while a live post has it ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md)) | recorded default; Q20 |
| DEC-5f | `images` neither array nor object | `[]` and a warning; the importer turns object-shaped values into arrays | recorded default; Q19, Q20 |
| DEC-6a | Page size | default 20, 1 to 100, otherwise `400` | recorded default; Q35 |
| DEC-6b | Author and label lists | paged like `/posts` | recorded default |
| DEC-7 | Cursor format | readable `YYYY-MM-DD#id`, opaque to clients | recorded default |
| DEC-8 | `featured` on author and label lists | not offered | recorded default |
| DEC-9 | `/canteen/current` | offered, computed in Europe/Budapest; `/canteen/{isoYear}/{isoWeek}` stays the primitive | recorded default |
| DEC-10 | Trailing slash | trimmed before routing, both forms served, no redirect | recorded default |
| DEC-11 | Error envelope | Loco `ErrorDetail` with the codes of section 8 | recorded default |
| DEC-12 | Caching headers | `Cache-Control: no-cache` plus an `ETag` (weak, set by backend3, section 9) | recorded default |
| DEC-13 | Year range | 1 to 9999 for the archive, events and canteen paths | recorded default |
| DEC-14 | Slug matching | exact byte match; slugs unique in the schema; the importer fails on duplicates | recorded default |
| DEC-15 | Expose `MenuItem.id` and `Page.slug` | both exposed | recorded default |
| DEC-16 | Engine-dependent search behaviour | PostgreSQL: derived plain-text column, `unaccent(lower(x COLLATE hu_icu))` on both sides of `LIKE … ESCAPE '\'` with escaped wildcards (ADR 0020, Folding); ICU `hu` collation for names | Q38, [ADR 0020](adr/0020-search-and-hungarian-ordering.md) |
| DEC-17 | Date-time format | naive `YYYY-MM-DD HH:MM:SS` in Europe/Budapest on the wire; `timestamptz` in storage | Q9, [ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md) |
| DEC-18 | CORS | `Access-Control-Allow-Origin: *`, no credentials, on `/api/v1` only | recorded default; Q16 (one host) |

Points that the draft left outside its register, and how they are settled:

| Point | Settled as | Decided by |
|---|---|---|
| Order of the 5 menu items without a position | the importer reproduces today's served order (those items first, in their legacy physical order); the API orders by position. The draft's "unpositioned items last" is not adopted. | Q23b, [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) |
| Preview-token format for new drafts | URL-safe, created with the draft, regenerable; legacy tokens imported unchanged | Q21, [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) |
| Entity encoding of stored HTML | normalised once at import to the editor's fixed point | Q19, [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md) |
| How the OpenAPI document is produced | code-first utoipa, served at `/api/v1/openapi.json`; the draft's hand-written `openapi.yaml` is not adopted | Q4, [ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) |
| Public host | `backend3.microshift.verseghy-gimnazium.net` | Q16, [ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) |
| Page `extras` | `{}` | Q22, [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) |

## 13. backend2 defects this API fixes

backend2's semantics are the baseline, but these behaviours are deliberately not reproduced. Most have a fix branch in website_backend2 with an approved PR (#248 to #259); none is merged as of 2026-10-24 (research: SYNTHESIS §5.11). The rewrite merges none of them: website_backend2 stays unchanged ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)), and backend3 fixes these behaviours in its own API.

| # | backend2 behaviour | backend3 v1 | Reference |
|---|---|---|---|
| 1 | The `before` condition `date <= d AND id < i` skips backdated posts: 60 of 541 published posts never appear in home paging | keyset `date < d OR (date = d AND id < i)` (5.3) | PR #251 |
| 2 | `hasPreviousPage` of a filtered list (featured, search, author, label) is computed from all published posts | computed within the filter, from the `limit + 1` row | PR #257 |
| 3 | No published post at all gives an error | empty envelope | PR #252 |
| 4 | A nonexistent ISO week answers HTTP 500, which the Angular site requests in the last days of December | `400 invalid_week`, plus `/canteen/current` | PR #258 |
| 5 | The events grid ends on the Sunday at 00:00: events on that Sunday are lost, and a spare week is added when the next month starts on a Monday | grid ends at the first Monday on or after the next 1st | PR #248 |
| 6 | Date arithmetic for extreme years can answer 500 | years limited to 1 to 9999, checked arithmetic, `400` | PR #249 |
| 7 | `deleted_at` is ignored on pages and menu items | trash excluded on every entity | PRs #255, #256 |
| 8 | A menu item's `slug` is filled only when `link` is also selected | REST has no field selection; `slug` is always resolved | PR #259 |
| 9 | A trailing slash gives 404 | trimmed before routing | PR #254 |
| 10 | A post without an index image gets the directory URL `…/posts_images/` as `indexImage` | `indexImage: null` instead of a directory URL | DEC-5d |
| 11 | `%` and `_` in a search term are wildcards; an empty term matches every post | literal; empty term `400` | DEC-3a, DEC-3b |
| 12 | Slugs match through a case- and accent-insensitive collation and are not unique | exact match, unique | DEC-14 |
| 13 | Colleagues are sorted in Hungarian order only when `name` is selected | always | 7.13 |
| 14 | No tie-break in the archive month, events, dishes of one course, and the author and label lists (which are sorted by date only) | an `id` tie-break on every order | 7.1, 7.7, 7.8, 7.10 |
| 15 | Relay names with other meanings: `last` is the same as `first`, `before` the same as `after`, `hasPreviousPage` means "older posts exist" | one `limit` and one `before`; `pageInfo` keeps only `endCursor` and `hasPreviousPage`, with the same meaning | 5.4 |
| 16 | A malformed `images` value fails the whole post | `[]` and a warning | DEC-5f |
| 17 | `Page` has no `slug`, so the Angular JSON-LD URL ends in `/information/undefined` | `slug` returned | DEC-15 |
| 18 | One author query and one label query per post: about 90 SQL statements for one home page | batch loading, a constant number of queries | 7.1 |
| 19 | Search runs `LIKE` over entity-encoded HTML, so terms with á é í ó ö ú ü cannot match most bodies | derived plain-text column | 7.2, [ADR 0020](adr/0020-search-and-hungarian-ordering.md) |
| 20 | `Event.color` is nullable in the schema | never null | 6.7 |
| 21 | The internal page name is part of the public `Page` | `name` carries the title; the internal note is admin-only | 6.9 |

Angular-side defects that this API shape absorbs without a component change:

| Angular behaviour | How the API absorbs it |
|---|---|
| Home and search list queries do not select `labels { id }`, so label chips on cards link nowhere | every `LabelRef` carries `id` |
| The canteen service sends the calendar year with `getISOWeek(now) + 1` | `/canteen/current`; `400`, never `500`, for impossible weeks |
| The information page builds its JSON-LD URL from a `slug` the API never sent | `Page.slug` |
| Templates assume a non-null `post.author` | an author on every published post (import resolution, publish rule, and ADR 0011's refusal to trash an author with live posts) |
| `TermQuery` declares `$term: Int!` and works only because backend2 does not enforce variable typing | REST takes `q` as a string |

## 14. Behaviour changes visible on the site

Payload names stay the same, yet visitors will notice these changes when the Angular REST build goes live. Each is intended.

| Area | Today | After the switch | Cause |
|---|---|---|---|
| Author and label pages | the whole list at once | the first 20, unless the adapter keeps paging (section 18) | DEC-6b |
| Unknown author or label | "Ismeretlen hiba történt!" | "Nincs találat!" | HTTP `404` reaches the Angular `error.status === 404` branch |
| Unknown slug on `/information/:slug` | blank article | redirect to `/404` | 7.12 |
| Unknown slug on `/pages/:slug` | empty page | redirect to `/404` | 7.12 |
| Slug in a different letter case | the page is found | `404` | DEC-14 |
| Search for accented words in bodies | not found | found | 7.2 |
| Search with `%` or `_` | wildcard match | literal match | DEC-3a |
| White-space-only search term | newest posts | error message | DEC-3b |
| Canteen page in the last days of December | error or wrong weeks | the correct two ISO weeks | 7.9 |
| Label chips on post cards | broken links | working links | 13 |
| Dates of posts created before 2022-01-21 (181 posts) | stored one day early on many of them | moved one day later, as the editor-signed resolution list says; a post on the last day of a month moves to the next month in the archive | [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md) |
| Dates with two canteen rows | the first of two rows | the one resolved day | [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md) |
| Published post without an index image | a broken image and a broken `og:image` | the post shows the index image that editors set in the old admin before the final dump; no published post is served without one | [data-migration.md](data-migration.md) D3, [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md) |
| Pages an editor hides | every page is public by URL | hidden pages answer `404` | [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) |
| Information page JSON-LD | `/information/undefined` | `/information/<slug>` | DEC-15 |
| Notices, banners, contact details, Diáktoll | change only with a frontend deploy | edited in the admin, live on the next request | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) |
| Requests per data load | one or two `POST`s | one `GET`, revalidated with `ETag` | section 9 |

The backdated-posts fix reaches visitors with backend3 at the flip (5.3). The rewrite does not deploy #251 to backend2 ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)).

## 15. Read counting for the dashboard

The admin dashboard shows self-hosted traffic counts: backend3 counts public API reads per post and per page, without cookies (research: DECISIONS 27). [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §6 defines the counter; this table restates the rules that touch this API so the specification tests cover them.

| Rule | Value |
|---|---|
| Counted | `GET /posts/{id}` without `token` that answers `200` or `304`; `GET /pages/{slug}` that answers `200` or `304` |
| Not counted | `HEAD`, previews, errors, list endpoints, search, every other endpoint |
| Stored | `(day, resource, resource_id, reads)` in `public_read_counts`, where `day` is the Europe/Budapest calendar day and `resource` is `post` or `page` ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)) |
| Never stored | IP addresses, user agents, referrers or any identifier. No cookie is read or set, and the response is identical whether or not it was counted. |
| Request path | Counting adds no database write and no failure mode to the read. Increments build up in process memory and are flushed every 60 seconds and at shutdown with an additive upsert; a crash may lose at most one interval, which is acceptable for statistics. |
| Meaning | API reads, not visitors. The Angular site usually fetches a post twice per page view (once during server-side rendering and once in the browser after hydration), and crawlers are counted. The dashboard labels the numbers accordingly. |

**As built.** One pure function, `domain::read_count::counted`, decides by the route, the method, whether a preview was opened and the final status, and nothing else does. The two handlers only note the record that they found; a layer around the whole middleware stack (`controllers::v1::read_count`) counts once the final status is known, so a `304` that the `etag` middleware makes of the handler's `200` counts, and a `503 server_busy` does not. A request whose client has gone before the answer was ready does not count either. A page is counted under its id, so a new slug keeps its counts.

- **The day** is that of the answer, by the application's clock, not that of the flush: a flush right after midnight writes both days.
- **The memory is bounded.** At most 10,000 keys wait, a key being one record on one day: more than two weeks in which every published post and page is read every day while the database refuses writes. After that, only the records and days that already wait count on, and the log says how many reads were left out.
- **The flush** (`models::public_read_counts`, `workers::read_count_flush`) runs beside the two servers of `App::serve`, on one connection of the pool, for which it waits at most a second, with a statement limit of 2 seconds and 4 seconds in all. One statement adds up to 1,000 rows, in the order of the primary key, so that two processes never deadlock. A flush that fails, on a database that is away, read-only ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md)) or without the table, fails no request: its counts go back into memory and the next flush adds them. The log names a cause once, and `backend3_read_count_flush_failures_total` counts every failure.
- **An unknown outcome counts twice.** When the connection is lost while PostgreSQL commits, the flush cannot know whether its rows were written. It keeps them, so at worst one flush's reads are added twice. Losing them instead would be no more exact, and either is small beside what the numbers leave open anyway ("Meaning" above).
- **At the end of the process** the last flush runs once both servers have answered their open requests, for at most 8 seconds with a flush that is still running. What it cannot write is lost, which the log says.
- **The rows** have no foreign key and outlive their record: a permanently deleted post or page keeps its counts. So an id may have no record any more, or one that this API no longer serves: a post or page in the trash, an unpublished post, a hidden page. A reader of the table never fails on such an id. The dashboard's lists of the most-read records name only what this API serves now (§3) and leave out every other id, and the next record takes its place; the counts stay, so a record that is published or restored again comes back with its earlier reads. Ids are never used again, so old counts cannot pass to a new record. Nothing deletes a row today: a year in which every published post and page is read every day adds about 212,000 rows, some 21 MB with the index. Old rows are kept too: the maintainer decided so on 2026-12-26 (research: DECISIONS R92 (D426)).

**On the dashboard** (parity NEW-12), an account with `edit posts` sees the ten most-read posts, and one with `edit pages` the ten most-read pages, of the last 7 and of the last 30 Budapest days, today included. Today's number therefore grows until midnight, and a read shows up after at most a minute until its flush and three minutes in the dashboard's cache. The numbers are labelled "API-olvasások" with a sentence that says why they are no visitors. The smoke suite asks for posts and pages like any reader, so a run of it on production adds its reads.

## 16. Specification tests

The maintainer chose new tests written from this specification as the proof that backend2 can be retired, instead of ported backend2 snapshots or a dump-diff harness (research: DECISIONS 25b, [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)). This section says how those tests are organised; the "Tests" paragraphs of section 7 and the fixtures of section 17 say what they cover.

### 16.1 Layers

| Layer | Where | What | How |
|---|---|---|---|
| Pure helpers | `src/domain/` ([ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md)) | cursor encode and decode, parameter parsing (2.5), ISO week range and `current` weeks, month range, events grid, search-pattern escaping, the colleague sort key's `Dr. ` stripping, Europe/Budapest rendering, URL segment encoding | unit tests for every documented row and example; property tests: cursor round trip, "no year in 1 to 9999 and no month in 1 to 12 errors", "the grid always starts on a Monday at local midnight and covers the whole month", "escaped patterns match only themselves" |
| Endpoint specification tests | `tests/requests/public_*.rs` | every rule of sections 2 to 15, one test per rule, named after the rule (for example `home_paging_visits_every_published_post_once`) | Loco request tests against PostgreSQL, seeded with the fixtures of 17.1. Collation, `unaccent` and `timestamptz` behaviour exist only in PostgreSQL, so these tests never run on SQLite. CI runs them against PostgreSQL ([ADR 0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md)). |
| Contract snapshot | `tests/` | the OpenAPI document; every `/api/v1` route documented | insta snapshot; "a snapshot change is an API change" ([ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)) |
| Import path | importer tests ([ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md)) | the legacy shapes of 17.2 go through the import task and come out right **through this API** | synthetic rows in the legacy source format (ADR 0017 defines the source-side test setup), imported, then asserted with the same request helpers as the endpoint tests |

### 16.2 Conventions

- Tests assert parsed JSON values, field by field or with an insta snapshot of backend3's own output. They never compare against backend2 output.
- Every list test asserts the full order, not only membership.
- Every response body is also validated against the component schema that the OpenAPI document declares for it ([ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)). The check reads the document as `GET /api/v1/openapi.json` serves it and validates with an independent JSON Schema 2020-12 validator, the `jsonschema` crate, as the spike did with Ajv ([openapi-spike.md](openapi-spike.md), P4); `tests/support/openapi_schema.rs` holds it. The smoke suite of 16.4 checks its answers with a small validator of its own (`src/domain/smoke/schema.rs`), so that the image needs no crate for it, and `tests/domain/smoke_schema.rs` holds that one to `jsonschema`.
- Time-dependent tests inject "now"; none reads the wall clock.
- Tests that check headers assert `Content-Type`, `Cache-Control`, `ETag` presence, `Access-Control-Allow-Origin` and, for the admin paths, its absence.
- The test harness refuses any database that is not local ([ADR 0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md)).
- All fixture content is synthetic. No production row, name or file is copied into the repository.

### 16.3 Global tests

Beyond the per-endpoint lists of section 7, these apply to every endpoint: the trailing-slash form answers the same; `POST` answers `405` and `OPTIONS` the CORS preflight of 2.1 (`tests/requests/public_router.rs` checks both for every route); unknown query parameters are ignored; the first of a repeated parameter wins; every field of every schema is present in every response; CORS header on success and on error; JSON error envelope on every `4xx` except the `405` of section 8, whose body is axum's empty one; `If-None-Match` with the returned `ETag` gives `304` with an empty body; user input never produces `500` (a property test feeds random strings to every parameter).

`tests/requests/public_global.rs` runs these for every `/api/v1` route of Loco's route table. Each route registers its samples in `tests/support/public_samples.rs`: a value for every path parameter, and for every query parameter that its OpenAPI operation documents an accepted value, a value that is answered differently and a value with a space; the suite fails for a route without samples. Each entry also says what bounds the route's list (section 10), or that it serves none, and the suite fails when the OpenAPI document shows otherwise. From these entries, `tests/requests/public_sizes.rs` sends the limits of 5.1 to every paged route while more than 100 rows are there, checks in the SQL statements that the database is asked for one row more than the page holds and for no more, and checks that the test that each other bound of the code names exists and is not switched off. The global suite loads the fixtures the samples name (17.1) at a fixed instant, sends the requests of `tests/support/public_rules.rs` and checks every answer, then feeds random strings to every parameter and to an unknown one. It also fails for samples that would let a broken route pass: a base request that does not get the route's cacheable `200`, a `200` that lists no row with a soft-deleted twin, and values that the route answers alike, so that every route's `200`, twins and `304` are checked. An optional parameter that changes the answer, such as the preview `token` of 7.3, stays out of the base request and is checked on the row it is accepted on. `tests/requests/public_harness.rs` runs the same checks against probe routes that each break one rule, so a check that stops finding its fault fails there.

### 16.4 Checks on the rehearsal import

The nightly import rehearsals ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md)) run against copies of the production dump, on the LAN-only staging environment. They are invariant checks of backend3's own answers, not a diff against backend2:

| Check | Where it is done |
|---|---|
| home paging reaches every published post exactly once | `smoke_public_api`: `home_paging`, held against `archive` |
| every published post id answers `200` on `/posts/{id}`, with a non-null `author`, `date` and `indexImage` | `smoke_public_api`: `posts` |
| every slug the Angular templates hard-code (section 3) answers `200`, and every `page_link` in `/menu` resolves to a page that answers `200` | `smoke_public_api`: `site_pages` and `menu` |
| `/menu` lists the items in today's served order (17.2) | the import: V9 |
| every media URL in every response equals what backend2's rule `{STORAGE_BASE_URL}/{disk}/{stored value}` gives for the legacy row (2.3), and points at a file that exists in the uploads snapshot | the import: V15 for the address and V7 for the file, of every author, colleague and post; `smoke_public_api`, `media_addresses`, for the base and the form of every address in the answers |
| `/canteen/{isoYear}/{isoWeek}` returns at most one day per date for every week in the data | `smoke_public_api`: `canteen`; the import: V8 for every row |
| every event renders back to its legacy wall time | the import: V11 |

The smoke suite asks a running server and never sees the legacy rows, so the checks that need them belong to the import ([data-migration.md](data-migration.md) §10). V15 makes each address with the function that the handlers use, so it speaks of the answers without asking the server. [cutover.md](cutover.md) §5.2 describes the suite and its other checks. A new route gets its smoke check in the PR that adds it: `tests/tasks/smoke_public_api/mod.rs` fails until `domain::smoke::route::Route` knows it.

Because these checks run on staging copies of production data, their outputs stay in the private runbooks, never in this repository, although the suite's hold no content.

## 17. Test fixtures that must exist

backend2's test seed does not look like production. It stores literal accents where production stores entities. Its menu `lft` starts at 1 and is never NULL, while production starts at 2 and has 5 NULLs. It has one object-shaped gallery and one null-author post, but none of the NULL index image, NULL bodies or duplicate canteen days of the real data (research: QUESTIONS Q25, SYNTHESIS §5.18). The maintainer accepted that new tests replace the dump-diff harness, on the condition that these production-only shapes are in the fixtures (research: DECISIONS 25b). [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §2 lists the shapes; this section turns each into concrete fixtures. A fixture listed here is mandatory; the PR that implements an endpoint adds the fixtures its tests need, under the name used here.

All fixture content is invented. Counts in the "Production" column are aggregates from the 2026-10-23 dump (research: SYNTHESIS §4.6.5, §5.4.2), except where a cell names the research's 500-post harvest. They show why the shape matters; no production row is copied.

### 17.1 Seed fixtures (written into backend3's schema)

These are shapes the new schema allows. The endpoint specification tests (16.1) load them.

Each fixture is registered under its name in this section's tables in `tests/support/fixtures.rs`, whose module documentation gives the rules: a fixture writes its rows directly, through the models, never through `/api/admin`, with explicit ids; and for every row of a trashable public type it also writes a soft-deleted twin, the same row again in the trash, as [ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) asks of every public row type. A twin's id is its row's id plus a fixed offset that no live row reaches, so the global tests (16.3) find a twin in any answer without knowing its type, and every endpoint test asserts that its twins are absent.

**Posts, authors, labels**

| Fixture | Shape | Pins |
|---|---|---|
| Backdated post | a published post whose `date` is older than that of a published post with a lower id | the keyset condition (5.3); full paging with `limit=2` |
| Same-day posts | three published posts on one date | `id DESC` tie-break; the `date = d AND id < i` branch of the cursor |
| Featured posts | three featured published posts and one featured draft | `featured=true` filter and its page info |
| No index image | a draft without an index image, read through its preview token | `indexImage: null` |
| Published post without index image | not a seed fixture: a database test writes one directly and asserts that `CHECK (NOT published OR index_image IS NOT NULL)` ([ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md)) refuses it | no published post reaches the API without an index image |
| Empty body | a published post with an empty body | `content: ""` (28 published legacy posts) |
| No description | a published post without a description | `description: null` (139 published legacy posts) |
| Gallery | a post with three gallery files in a set order, one with an upper-case `.JPG` extension and one non-image file (`.pdf`) | `images` order, URL building, case kept; non-image entries exist in legacy data |
| Label counts | a post with no labels and a post with six labels | `labels: []`; order by label id descending |
| Trashed label | a published post that carries a label in the trash | the label is dropped from `labels`; `/labels/{id}` is `404` |
| Trashed author | an author in the trash whose only post is in the trash too | `/authors/{id}` and `/authors/{id}/posts` are `404`; the post appears nowhere |
| Busy author and label | an author and a label with more posts than the test's `limit` | complete paging, page info within the filter |
| Lonely label | a label with exactly one post | `hasPreviousPage: false` |
| Author without posts | an author with no posts | `200` with empty `items` |
| Draft with legacy token | an unpublished post with an 80-character alphanumeric token | preview with the legacy format |
| Draft with new token | an unpublished post with a token generated the new way | preview with the new format |
| Undated draft | an unpublished post without a date | preview shows today's Budapest date |
| Draft without author | an unpublished post without an author | preview shows `author: null` |
| Trashed posts | a published post and a draft with a token, both in the trash | excluded everywhere, preview `404` |
| Search texts | a title `Ünnepség`; a description `ŐSZI KIRÁNDULÁS`; a body `<p>Eredm&eacute;nyek</p>`; a body `<p><b>Ün</b>nep</p>`; a body whose only `ünnep` is inside an attribute value; a title `50% kedvezmény`; a title `a_b` | 7.2 folding, decoding, tag stripping, literal wildcards |
| Month edges | published posts on 2025-12-31, 2026-01-01, 2026-01-31 and 2026-02-01 | archive counts and month bounds |

**Canteen**

| Fixture | Shape | Pins |
|---|---|---|
| New-year week | days on 2025-12-22, 2025-12-29, 2025-12-31, 2026-01-02 and 2026-01-05 | 2025-W52, 2026-W01 across two calendar years, 2026-W02 |
| Long year | days in 2026-W53 (2026-12-28 to 2027-01-01) and 2027-W01 | week 53 exists in 2026 |
| Day without dishes | a day with no dishes | `menus: []` (one legacy day) |
| Day with one dish | a day with only a main dish | one entry (15 legacy days) |
| Same course twice | a day with two main dishes whose slot positions are the reverse of their id order | ordered by position |
| Trashed dish | a dish in the trash still linked to a day (written directly; the admin refuses it) | absent from `menus` |
| Trashed day | a day in the trash | absent |
| Weekend row | a Saturday row | returned inside its week |

**Events**

| Fixture | Shape | Pins |
|---|---|---|
| Last grid Sunday | an event on 2026-10-04 | included in September 2026 |
| Across the grid start | an event from 2026-08-25 to 2026-09-01 | included |
| Touching the edges | an event that ends exactly at the grid start; one that starts exactly at the grid end; beside each, one a second on the other side of the bound | inclusive start, exclusive end |
| All-day convention | an event from `00:01:00` to `23:59:00` local time | rendered unchanged |
| Odd seconds | an event at `00:00:52` local time | seconds kept (136 legacy events) |
| Summer and winter | one event in July, one in January | `+02:00` and `+01:00` conversions both render the local wall time |
| Autumn overlap | two events whose stored instants are inside the hour that repeats on 2026-10-25, one in each pass; the later one has the earlier text and the lower id | renders `2026-10-25 02:xx:xx`; ordered by the instant |
| Same start | two events with equal `dateFrom` | `id ASC` |
| Trashed event | an event in the trash | absent |

**Colleagues**

| Fixture | Shape | Pins |
|---|---|---|
| Hungarian order | inserted shuffled: `Ábrahám Éva`, `Adorján Kata`, `Dr. Cinege Bálint`, `Cukor Dénes`, `Csonka Ilona`, `Ormos Péter`, `Őszi Gábor`, `Zala Ottó`, `Zsoldos Mária` | returned in exactly this order; byte order would put `Ábrahám` and `Őszi` last and `Csonka` before `Cukor` |
| Categories | at least one colleague in each category 0 to 4 | `category` values |
| Awards | an `awards` value with two lines | newline kept |
| Colleague photo | an `image` whose file name has a space, accents and an upper-case extension | URL encoding; case kept |
| Trashed colleague | a colleague in the trash | absent |

**Pages and menu**

| Fixture | Shape | Pins |
|---|---|---|
| Visible page | a published page with an internal note that differs from its title and an SEO description | `name` is the title; the note never appears; `seoDescription` |
| Hidden page | a hidden page | `404`; `page_link` to it omitted |
| Trashed page | a page in the trash | `404`; `page_link` to it omitted |
| Hard-coded slug | a page with one of the seven slugs of section 3 | the exact slug answers `200`; an upper-case variant answers `404` |
| Unlinked page | a published page that no menu item links to, plus a hidden page that no menu item links to | the first answers `200` on `/pages/{slug}` and does not appear in `/menu`; the second answers `404` ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) shape 16) |
| Menu tree | two `page_link` roots; under them a `page_link`, an `internal_link` and an `external_link`; positions that differ from id order | order by position; field rules of 6.8 |
| Menu edge cases | a trashed child; a trashed root with children (written directly; the admin refuses it); a `page_link` child to the hidden page | omitted items and subtrees |

**Release-1 additions**

| Fixture | Shape | Pins |
|---|---|---|
| Notices | one `high` with a future expiry, one `medium` without expiry and a newer one that expires a second after the test's "now", one `low`, one expired, one that expires exactly at the test's "now", one in the trash; expiries in winter and in summer; ids in an order other than the answer's | filter, order, UTC rendering |
| Banners | three visible banners whose positions differ from id order and leave a gap, one hidden and one in the trash at places between them, one image path with a space, an accent and an upper-case extension; one with a height and one without | order, visibility, URL encoding, `null` height |
| Site settings | an empty record, and a filled record with two phone numbers (one labelled) and a leading-zero `omIdentifier` | `null` fields, phone shape, string identifier |
| Diáktoll issues | three published issues: two of one date, one of them with a cover image and with spaces and accents in both paths, and one at the legacy path `uploads/diaktoll/ujsag_final_2021osz.pdf`; one unpublished and one in the trash, both later than the others; ids in an order other than the answer's | order, visibility, URL encoding, URL equal to today's hard-coded one |

### 17.2 Import-path fixtures (legacy shapes through the importer)

These shapes exist only in the legacy data; the new schema or the admin forbids most of them. They are written in the legacy source format, run through the import task with a synthetic resolution list ([ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md); the D-numbers below are the defect ids of [data-migration.md](data-migration.md) §8), and then asserted through this API.

The column "Test" names, as `module::function` below `tests/`, the test that asks the API for the row, and beside it the test of a variant whose expected answer is that the import stops. Most rows name one test: it imports one source with every shape once, asks for the exact answers, and fails when a row of either table names it for something that it does not ask for. `tests/domain/legacy_shape_table.rs` fails on a row without a test or without a cell for it, on a name that is no test, and on a row of [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §2 that the second table below does not cover.

| Legacy shape | Production (2026-10-23) | Fixture | Expected through the API | Test |
|---|---|---|---|---|
| Entity-encoded body | 485 of 513 non-empty published post bodies, 27 of 29 non-empty draft bodies and 38 of 39 pages store á é í ó ö ú ü as `&aacute;`-style entities, while ő and ű stay literal | `<p>Eredm&eacute;nyek &ouml;sszes&iacute;t&eacute;se: ő és ű</p>` in a post and in a page | the body is served decoded (`Eredmények összesítése: ő és ű`); `q=eredmenyek` and `q=összesítés` find the post | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Legacy embeds and `<center>` | 20 YouTube and padlet iframes in 19 posts; 8 `div[data-oembed-url]` wrappers in 7 posts (published posts; drafts add 1 iframe and 1 wrapper) | a body with a YouTube iframe inside `<center>`, one with an oEmbed wrapper, and one with a bare padlet iframe 400 px high | the embeds are kept in the editor's form ([ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md); [editor.md](editor.md) §3.7): the YouTube player, and the padlet board with its height; no `<center>` remains | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Inline `data:` images | 16 in 6 posts, 1 in a page | a body with one `data:image/png` image | the body references a file under `/storage/uploads/posts/<id>/` and contains no `data:` URL | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Links to the dead host | on the 2026-10-23 dump, 11 published and 4 draft posts and 1 page contain the host (row level). The 500-post harvest found 15 attributes (14 `img src`, 1 `href`) in 5 posts, plus 1 `href` in a page | `<img src="https://backend.verseghy-gimnazium.net/storage/uploads/a.jpg">` | the reference becomes `/storage/uploads/a.jpg` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Published post without author (D2) | 3 posts | one such post with a resolution entry; a second one without | the first renders the resolved author; the second makes the import stop, because the schema requires an author to publish | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; the import stops: `import_published_posts::apply_stops_at_the_first_post_without_an_entry_and_says_what_to_write` |
| Draft without author | 4 drafts | one such draft | imported; preview shows `author: null` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Published post without index image (D3) | 1 post | one such published post without an image; and a variant where the image was set in the source and the resolution entry's precondition matches | the first makes the import stop and name the post; the second imports, and the API serves its `indexImage` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; the import stops: `import_published_posts::apply_stops_at_the_first_post_without_an_entry_and_says_what_to_write` |
| Published post with NULL body (D4) | 28 posts | one such post | `content: ""` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Object-shaped gallery | 36 published posts, numeric-string keys up to `"191"`, up to 173 entries | `{"10": "c.jpg", "2": "b.jpg", "0": "a.jpg"}` | `images` lists `a.jpg`, `b.jpg`, `c.jpg`: numeric key order, which is the order backend2 serves (research: SYNTHESIS §4.10 R8) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Non-image gallery entries | 5 entries (`.pdf`, `.mp3`, an unknown extension) | an array with a `.pdf` entry | kept as a URL | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Menu items without a position (D9) | 5 of 23 items have NULL `lft`, `rgt` and `depth`; today they are served first in their section, in physical table order, not id order | a section with three positioned children and two unpositioned ones whose served order is not their id order | the two unpositioned children come first in today's served order, then the positioned ones by `lft`. How the importer learns that order is set by [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.6 and [data-migration.md](data-migration.md) §6.11. | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| `internal_link` with a dangling `page_id` | 3 items | one such item | `slug: null`, `link` kept, item present | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Duplicate canteen days (D6) | 8 dates, 16 rows; 4 pairs with identical dishes, 4 with different dishes | one identical pair and one differing pair, with resolution entries; a third pair without one | one day per date with the resolved dishes; the unresolved pair makes the import fail | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; the import stops: `import_canteen::an_unresolved_duplicate_date_stops_apply_and_fails_the_dry_run_at_its_end` |
| Days breaking the 2-3 dish rule (D7) | 1 day with no dish, 15 with one | one of each | imported as they are; the 2-3 dish rule applies to new writes in the admin (research: DECISIONS 39) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Duplicate label names (D8) | 2 groups, 5 rows (same name under the legacy collation) | two labels whose names differ only in case, on different posts | merged by the import rule (D8): one label; each post carries it once, also a post that had both; the merged id is `404` (7.5) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 1970 and NULL dates on drafts (D5) | 11 and 5 drafts | one of each | both have no date; preview shows today | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 1970 date on a published post (D5) | none; D5 lists one all the same (research: DECISIONS R53 (D233)) | one such published post with a resolution entry that gives its date, and the same post without one | the first is served with the entry's date and counted in its archive month; the second makes the import stop and name the post, because a published post keeps a date | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; the import stops: `import_post_dates::without_entries_a_dry_run_lists_every_instance_and_apply_stops_at_the_first` |
| Posts dated one day early (D1) | posts created before 2022-01-21; 181 rows in scope of the repair | a post created on 2021-10-01 10:00 UTC with date 2021-09-30 | `date` is `2021-10-01`; the archive counts it in 2021/10 | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Event wall times | 293 events stored as naive Budapest wall time, 136 with odd seconds | events at `2019-03-15 00:00:52`, `2019-07-01 23:59:00` and `2019-12-01 00:01:00`, and one on the day of a daylight-saving change | rendered byte-identical | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Legacy preview token | 573 drafts and posts, 80 characters of `[A-Za-z0-9]` | one draft with such a token | preview works with the token unchanged | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Page `extras` | the all-null meta triple on all 39 pages | one page | `extras: {}`, `template: "page"` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| `Dr. ` prefix | 3 colleagues | two colleagues, one with the prefix | sorted ignoring the prefix | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Upper-case extensions | 20 `.JPG`, 1 `.PNG` index images | one `.JPG` index image | the URL keeps the case | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Tables stretched to 1000 px | 114 tables | `<table style="width:1000px">` with one cell | the content-v1 table shape, without a width ([editor.md](editor.md) §3.7) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Floated images | 7 images | an image with `float:left`, 300 px wide, in front of text | the image centred in a paragraph of its own, 300 px wide, and the text after it | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| Images wider than 700 px | not counted yet; the first full dry run reports them | an image 1200 px wide | the width is kept | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |

Every shape of [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §2 has a named fixture in §17.1 or in the table above, and a test:

| # | Shape of ADR 0019 §2 | Fixture | Test |
|---|---|---|---|
| 1 | Rich-text bodies with HTML named entities in text nodes | 17.2 Entity-encoded body; 17.1 Search texts | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 2 | Published post with NULL content | 17.2 Published post with NULL body (D4); 17.1 Empty body | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 3 | Post without an author | 17.2 Published post without author (D2); 17.2 Draft without author; 17.1 Draft without author | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; the import stops: `import_published_posts::apply_stops_at_the_first_post_without_an_entry_and_says_what_to_write` |
| 4 | Published post without an index image | 17.2 Published post without index image (D3) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; the import stops: `import_published_posts::apply_stops_at_the_first_post_without_an_entry_and_says_what_to_write` |
| 5 | Gallery stored as a JSON object, not an array | 17.2 Object-shaped gallery | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 6 | Gallery entries that are not images | 17.2 Non-image gallery entries; 17.1 Gallery | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 7 | Draft with a NULL date or the `1970-01-01` sentinel | 17.2 1970 and NULL dates on drafts (D5); 17.1 Undated draft | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 8 | Posts dated one day early | 17.2 Posts dated one day early (D1) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 9 | Posts whose date order differs from their id order | 17.1 Backdated post | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; `public_posts_list::paging_with_limit_2_visits_every_visible_post_once_in_order_the_backdated_one_included` |
| 10 | Menu items without a position | 17.2 Menu items without a position (D9) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 11 | Internal-link menu items that reference a missing page | 17.2 `internal_link` with a dangling `page_id` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 12 | Two canteen days on one date | 17.2 Duplicate canteen days (D6) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; the import stops: `import_canteen::an_unresolved_duplicate_date_stops_apply_and_fails_the_dry_run_at_its_end` |
| 13 | Canteen day with fewer than 2 dishes | 17.2 Days breaking the 2-3 dish rule (D7); 17.1 Day without dishes; 17.1 Day with one dish | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 14 | Label names that differ only by case or accents | 17.2 Duplicate label names (D8) | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 15 | Pages with one template and an all-null `extras` | 17.2 Page `extras` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 16 | Pages linked from no menu item | 17.1 Unlinked page | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; `public_pages::hidden_trashed_and_unknown_pages_are_not_found` |
| 17 | Event times in Budapest wall time, including odd seconds, all-day 00:00-23:59 spans and a DST change | 17.2 Event wall times; 17.1 Odd seconds | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 18 | Canteen weeks at a year boundary in a 53-week year | 17.1 Long year; 17.1 New-year week | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; `public_canteen::week_53_exists_in_2026_and_not_in_2025_or_2027` |
| 19 | Colleague names that start with "Dr. " | 17.2 `Dr. ` prefix; 17.1 Hungarian order | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 20 | Post with several labels | 17.1 Label counts | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api`; `public_posts::labels_are_ordered_by_id_descending_without_the_trash` |
| 21 | Base64 images inside bodies | 17.2 Inline `data:` images | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 22 | Links to the retired backend host | 17.2 Links to the dead host | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 23 | Legacy embeds | 17.2 Legacy embeds and `<center>` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 24 | Tables stretched to a fixed 1000 px | 17.2 Tables stretched to 1000 px | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 25 | Floated images | 17.2 Floated images | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 26 | YouTube iframes with fixed legacy sizes | 17.2 Legacy embeds and `<center>` | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |
| 27 | Images wider than 700 px | 17.2 Images wider than 700 px | `import_public_api::one_import_answers_every_legacy_shape_through_the_public_api` |

Expected menu order on the rehearsal import (today's served order, research: SYNTHESIS §4.3.7; the same table is in [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.6):

| Root | Children in order |
|---|---|
| Rólunk | Az iskola nyitvatartása · Iskolatörténet · Archívum · Tablók · Alapítvány · Iskolapszichológus · Fejlesztők · Munkatársak |
| További információk | Versenyeredmények · Szegő-verseny 1994-2023 · Egyetemi tanárok lettek · Adatvédelem · Tagozatok · Búvárkodj a biológiában verseny · Tarján Imre Emlékverseny · Szegő Gábor Matematikaverseny · Közösségi szolgálat · OKTV eredmények · Statisztikák · Dokumentumok · Beiskolázás |

The first child of Rólunk and the first four children of További információk are the five items without a legacy position.

## 18. Notes for the Angular switch

The switch happens in website_frontend, in a PR left for human review (research: DECISIONS R2). Its image is built ahead and promoted in the cut-over window ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md)). The file-by-file plan is in research: SYNTHESIS §5.17.1; these are the points where this specification constrains it.

| Area | What the adapter must do |
|---|---|
| Base URL | `environment*.ts` get `apiURL: 'https://backend3.microshift.verseghy-gimnazium.net/api/v1'` in place of `gqlURL`. `environment.origin` stays, because the media host does not change. |
| Query encoding | Percent-encode every value with `encodeURIComponent` (or a custom `HttpParameterCodec`). The cursor contains `#`, and a search term may contain `+`; Angular's standard codec un-escapes some characters, and its handling of `+` in 14.2.12 is not verified (research: gap-10 §13). |
| Home | `GET /posts?limit=20[&before=…]` and `GET /posts?featured=true&limit=20`; keep the public service methods so components do not change. |
| Author and label pages | To keep "all posts at once", loop with `before` while `hasPreviousPage` is true. `limit=100` alone will not be enough for long: the busiest author already has 88 posts. |
| Canteen | `GET /canteen/current`, mapping `weeks[0].days` and `weeks[1].days` to the two weeks the page shows. This removes the year-end defect without touching the component. |
| Errors | HTTP errors now carry `.status`, so `404` reaches the "Nincs találat!" branch on the search page and the `/404` redirect on the information page. |
| Release-1 data | The alert service, the banners component, the footer and the Diáktoll viewer read `/notices`, `/banners`, `/settings` and `/diaktoll` instead of hard-coded values (research: DECISIONS 29). |
| Dependencies | `apollo-angular`, `@apollo/client`, `graphql` and `crypto-hash` go. |
| Service worker | Optional: remove the four dead `dataGroups`. If `dataGroups` are added for `/api/v1`, use the `freshness` strategy; `performance` would serve stale content for days after an admin edit. |
| SSR double fetch | Optional: `TransferHttpCacheModule` can now reuse the server's `GET`s in the browser, which also brings read counts (section 15) closer to page views. |
| Catalogue | `catalog-info.yaml` `consumesApis` points at the backend3 API entity instead of `backend2-graphql`. |

## 19. Open items

### 19.1 Unknowns and unverified mechanisms

| ID | Item | Why it matters | How it will be settled |
|---|---|---|---|
| O-1 | Settled: the utoipa 6 x Loco 1.2.0 spike of [ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) §5 passed P1-P5 ([openapi-spike.md](openapi-spike.md)), so utoipa generates the document from the DTOs. | It decides how `openapi.json` is produced, not what this API returns. | Nothing is left to settle. The row stays so that the other items keep their numbers. |
| O-2 | Settled by the bootstrap PR (Verseghy/website_backend3#186): the trailing-slash mechanism. `App::serve` wraps the finished router in tower-http's `NormalizePathLayer::trim_trailing_slash()` (`trim_trailing_slash` in `src/app.rs`), so the slash is trimmed before routing. `/api/v1/posts/` is served like `/api/v1/posts`, with no redirect, and `/admin/` is served as before. The request tests in `tests/requests/trailing_slash.rs` cover both path families. | DEC-10 | Nothing is left to settle. The row stays so that the other items keep their numbers. |
| O-3 | Settled. The bootstrap PR (Verseghy/website_backend3#186) settled the JSON `404`: Loco's `fallback` middleware is a development welcome page, not the JSON envelope, so it is off, and the router's own fallback answers unknown `/api/v1` paths with the `404` of section 8, including `Access-Control-Allow-Origin: *`. The first `/api/v1` slice settled the `CorsLayer`, scoped as [ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) decides: the one builder `controllers::v1::routes` puts tower-http's `CorsLayer` on every `/api/v1` route through Loco's `Routes::layer`, and Loco's global `cors` middleware stays off (2.1). | 2.1, section 8 | Nothing is left to settle. `tests/requests/public_router.rs` and `tests/requests/not_found.rs` pin the header on the routes and on that `404`, and its absence on `/admin` and `/api/admin`. The row stays so that the other items keep their numbers. |
| O-4 | Settled: the production PostgreSQL image provides `unaccent` and an ICU `hu` collation (research: SYNTHESIS §8 O16). Under [ADR 0002](adr/0002-postgresql-as-the-database.md), the PostgreSQL deployment PR (`Verseghy/website_k8s#58`, website_k8s@f0286dc:verseghy-website/postgres/) chose the official `docker.io/library/postgres` image, PostgreSQL 18. Its local run created both objects in that image as the database owner, which is not a superuser, and checked the database behaviour that the search and colleague fixtures of 17.1 rely on: accent folding, Hungarian order with one leading `Dr. ` ignored, and literal `%`, `_` and `\`, including the six code points `unaccent` folds to them. The fixtures themselves are loaded by the endpoint tests (16.1). CI runs the same image family, major and locale (`compose.yaml`: PostgreSQL 18 initialised with the builtin `C.UTF-8` locale, as production is; research: DECISIONS R13), so the [ADR 0020](adr/0020-search-and-hungarian-ordering.md) migration test runs against it on every PR. A local container keeps the environment it was created with: `podman-compose up -d postgres` recreates one created from an older `compose.yaml` because the service changed (`--force-recreate` forces it), while `podman start` and `podman-compose restart` reuse it with its old locale. | 7.2 and 7.13 depend on both. | Nothing is left to settle. The row stays so that the other items keep their numbers. |
| O-5 | Server-side renders reach the router from one in-cluster source. Per-source router limits could throttle the SSR pod. | Section 10; the public site would fail under its own SSR traffic. | [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §7 puts per-source connection and request limits on the `backend3-api-v1` Route from day one (initial values: 100 concurrent connections, 100 new connections per 3 s, 1000 requests per 10 s). The SSR source address and peak rate are measured in production before the flip, because hub staging has its own router and no production traffic ([ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), follow-up work; [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §7). The limits stay at least 3 times above that peak. |
| O-6 | Settled: a preview of a draft without an author returns `author: null`, which the Angular post template cannot render, so the admin offers a draft's preview link only once the draft has a stored author. `GET /api/admin/posts/{id}/link` answers `url: null` for such a draft, and the post form's „Közzététel” tab disables „Előnézeti link másolása” under a Hungarian hint until an author is saved. Asked whether the posts slice of [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) should require an author before the admin offers a preview link or keep this documented limitation, the maintainer answered "Require an author before offering the link" (research: DECISIONS R9 (D14)). A link handed out while the draft had an author keeps working after the author is removed, so 7.3 still documents `author: null` for it; „Előnézeti link újragenerálása” ends that link. | Previews of such drafts would fail. | Nothing is left to settle. `tests/requests/admin_posts_links.rs` and the admin's `src/resources/posts/PostLink.test.tsx` pin the rule. The row stays so that the other items keep their numbers. |
| O-7 | The fields of `Banner`, `SiteSettings` and `DiaktollIssue` extend ADR 0019 §5 (19.2), but the Angular components that will read them are not written yet. | They may need a field that is missing here. | The slice that needs one adds it here as an additive change, and to ADR 0019 §5 in the same PR. |
| O-8 | Settled: the storage type of calendar days. [ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md) point 2 applies decision 9 (research: DECISIONS 9) to `posts.date`, `canteen_days.date`, the Diáktoll issue date and the `day` of `public_read_counts`: each is a `timestamptz` that holds the Europe/Budapest midnight of the day. | The wire format stays `YYYY-MM-DD`; every derivation of a day goes through the ADR 0010 conversion module, or is done in SQL that names the zone (section 4). | Nothing is left to settle. The row stays so that the other items keep their numbers. |
| O-9 | Settled: post 70, the one published post without an index image. Option A of research: QUESTIONS 20, which research: DECISIONS 20 chose, gives it an index image. [ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md), [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md), [data-migration.md](data-migration.md) D3, [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §2 row 4 and [parity.md](parity.md) POS-H13 agree: editors set the image in the current admin before the final dump, and the importer refuses a published post without one. | No published post is served with `indexImage: null` (6.1, DEC-5d). | Nothing is left to settle. The row stays so that the other items keep their numbers. |
| O-10 | Settled: `OPTIONS` on an `/api/v1` route gets the CORS preflight answer of tower-http's `CorsLayer`, which [ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) names and which answers every `OPTIONS` request to a route itself, not the `405` that every other method except `GET` and `HEAD` gets. An unknown `/api/v1` path is not a route: it answers the JSON `404` of section 8 for `OPTIONS` too. Asked on 2026-10-25 whether `OPTIONS` should answer that preflight or `405` with `Allow: GET,HEAD`, the maintainer answered: "Preflight through the CorsLayer (as built)" (research: DECISIONS R15, D72). ADR 0014 holds as written; 2.1 and section 8 record `OPTIONS` as the one exception to their `405`. | The site's simple requests send no preflight, and the answer allows only `GET` and `HEAD` and no request header, so it grants nothing beyond a simple request. The media server of [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) answers the CORS preflight on `OPTIONS` too. | Nothing is left to settle. `tests/requests/public_router.rs` pins the answer, with and without the preflight request headers, and the `404` of a preflight to an unknown path. The row stays so that the other items keep their numbers. |

### 19.2 Choices this document makes

These points are not fixed by an ADR or by a recorded REST-draft default. This document settles them so that the specification tests can be written; each can change in review without touching an ADR, except that a change to the release-1 fields also updates ADR 0019 §5. ADRs 0011, 0014 and 0018 settle the trash rules, CORS scoping, the page fields and dish order, and ADR 0019 §5 settles which release-1 features exist; they are not repeated here.

| Choice | Where | Why |
|---|---|---|
| Strict parameter parsing: digits only, ids up to 2^53 − 1, U+0000 rejected, tokens up to 255 characters, a cursor's day only as `YYYY-MM-DD`, a fixed check order | 2.5, 5.2, 8 | Deterministic `400`s, and no user input that reaches the database as an error. |
| Percent-encoding of media path segments | 2.3 | Media-library paths contain spaces and accents; legacy URLs stay byte-identical. |
| A preview of an undated draft shows today's date | 7.3 | Keeps `date` non-null on the wire; it is the value the admin sets on save. |
| An empty `description` is emitted as `null` | 6.1 | One empty value instead of two. |
| Weak `ETag` computed by backend3 | 9 | Loco's middleware does not compute one; compression changes the bytes. |
| Wire names of the release-1 endpoints: the paths `/notices`, `/banners`, `/settings` and `/diaktoll`, and fields such as `contactEmail`, `footerEmail`, `phones[].label`, `issueDate`, `coverImage` | 6.11 to 6.14, 7.14 to 7.17 | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §5 sets the stored fields and leaves paths and wire shapes to this document. |
| Release-1 fields that research: DECISIONS 29 does not name: the Banner visible flag; the Diáktoll published flag and optional cover image; a second e-mail, `footerEmail`, for the website-feedback line at the bottom of the Angular footer (`website_frontend@f74c765:apps/frontend/src/app/components/footer/footer.component.html`); optional phone labels | 3, 6.12 to 6.14, 7.15, 7.17 | DECISIONS 29 names the features but not these fields. The flags let editors hide a banner or an issue without moving it to the trash, and the footer's bottom line shows a different address from its contact block. [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) §5 and [parity.md](parity.md) NEW-02 to NEW-04 list these fields, so the admin slices build them. |

## 20. References

Research (private, Verseghy/runbooks, `verseghy-website-rewrite/`):

- research: SYNTHESIS §1.4 (data flows), §4.3 to §4.10 (tables, anomalies, risk list), §5 (public API contract, in full), §6.6 (Loco HTTP layer), §7.9.7 (hard-coded frontend content), §8 (open items O16, O61)
- research: gap-10 (the REST draft, decisions register DEC-1 to DEC-18, OpenAPI draft)
- research: frontend-contract (per-page needs of the Angular site, field assumptions)
- research: backend2-api (query-by-query semantics, pagination model)
- research: gap-12 (preview tokens and `+` decoding)
- research: DECISIONS (the maintainer's answers of 2026-10-24) and QUESTIONS (the options offered)

Public code:

- `website_backend2@7ba71da:src/graphql/resolvers/` and `src/utils/paginate.rs`: backend2's deployed semantics
- Verseghy/website_backend2 PRs #248 to #259: the fix branches (`fix/posts-cursor-backdated`, `fix/canteen-invalid-week`, `fix/events-calendar-grid-end`, `fix/calendar-grid-earliest-month` and others)
- `website_frontend@f74c765:apps/frontend/src/app/modules/`: the services listed in section 11
- `website_backend@0dead98:app/Models/Posts.php`: the legacy preview token and link

Design documents in this repository:

- [ADR index](adr/README.md); in particular ADRs [0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md), [0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md), [0010](adr/0010-all-instants-stored-as-timestamptz.md), [0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md), [0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), [0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md), [0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md), [0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md), [0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md), [0020](adr/0020-search-and-hungarian-ordering.md) and [0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)
