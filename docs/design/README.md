# website_backend3 design

This is the architecture overview of website_backend3 and the index of `docs/design/`. It describes the target system: what it replaces, how its parts fit together, how requests move through it, and where each decision is recorded.

The design was written on 2026-10-24, before any code. Every decision in it comes from the maintainer's answers of that day (research: DECISIONS) and is recorded as an [architecture decision record](#architecture-decision-records). When this overview and an ADR disagree, the ADR wins ([ADR 0001](adr/0001-record-architecture-decisions.md#5-the-source-of-truth-and-precedence)).

## Documents in this directory

| Document | What it is for |
|---|---|
| `README.md` (this file) | Architecture overview, diagrams, index |
| [adr/README.md](adr/README.md) | ADR index, ADR template, how to add or change a decision |
| [adr/](adr/) | The architecture decision records, one file per decision |
| [public-api.md](public-api.md) | The public read REST API (`/api/v1`) that replaces backend2's GraphQL API |
| [openapi-spike.md](openapi-spike.md) | The utoipa spike of ADR 0005 §5: its result, its measurements and the rules for public DTOs |
| [parity.md](parity.md) | The backend1 feature inventory as parity IDs, and which features are retired |
| [data-migration.md](data-migration.md) | How the MySQL data and the stored HTML are imported into PostgreSQL |
| [editor.md](editor.md) | content-v1, the rich-text editor, the Office paste filter, the server sanitiser and the integrity rule for stored HTML |
| [cutover.md](cutover.md) | The rehearsals, the flip, rollback and the read-only parallel run |
| [image-encoders.md](image-encoders.md) | The measurements that chose the image encoders of upload optimisation ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §7), the PNG presets by size, and what each optimiser keeps |

## Purpose and scope

website_backend3 is the new backend of the Verseghy Ferenc Gimnázium website. It is one [Loco](https://loco.rs) 1.4.0 application (Rust, Sea-ORM 2, axum) that serves three things from one host, `backend3.microshift.verseghy-gimnazium.net`:

1. the **admin API** at `/api/admin`;
2. the **admin UI** at `/admin`, a React single-page app built on ra-core and shadcn-admin-kit, kept in `admin/` and shipped in the same container image;
3. the **public read API** at `/api/v1`, a REST API that the live Angular site (`website_frontend`) calls instead of backend2's GraphQL endpoint.

It owns a new PostgreSQL database. A separate media server serves the uploaded media under `/storage`, provided a co-mount test passes; otherwise backend3 serves `/storage` itself at 1 replica ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md)). Scheduled work runs as Kubernetes CronJobs that call backend3's own tasks.

The scope rule: **every backend1 admin feature is ported unless an ADR retires it.** Parity is tracked per feature ID ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md), [parity.md](parity.md)).

## What is replaced, and what is not touched

| Today | Role today | After the cut-over |
|---|---|---|
| **backend1**: `website_backend`, Laravel 7 + Backpack 4.1 | The only admin UI (`backend.microshift.verseghy-gimnazium.net/admin`); serves uploaded files under `/storage` on two hosts; an old JSON API with no consumer since 2022 | Admin UI and admin API move to backend3. `/storage` moves to the separate media server. backend1 stays up **read-only** as a reference view until the maintainer decides to decommission it ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md)). The old JSON API is not ported. |
| **backend2**: `website_backend2`, Rust axum + async-graphql | The public read API (`POST /graphql` with persisted queries, 13 operations used by the Angular site), plus a Redis that holds only persisted query documents | Replaced by backend3's `/api/v1`, which keeps backend2's field names and its fixed semantics. The rewrite makes no change in website_backend2. backend2 and its Redis keep running, unchanged, after the flip: they serve the frozen MySQL data to the website_frontend2 hub beta, to browsers still on the old Angular bundle and to the rollback path, and retire together with backend1 and MySQL when the maintainer decides to decommission them ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)). No GraphQL compatibility layer is built. |
| **MySQL 8.4**, database `verseghy` | Shared by backend1 (writes) and backend2 (reads); about 6 MiB in 6,677 rows | Imported into PostgreSQL. Not altered before the cut-over: no engine conversion, no charset change and no data fixes; every data fix lives in the importer. Every dump, for backup or rehearsal, is taken with `mysqldump --lock-all-tables`. Kept read-only during the parallel run ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md)). |

Not touched by this project:

- **website_frontend** (the Angular 14 SSR site at `verseghy-gimnazium.net`). Only its read API calls change: GraphQL to `/api/v1`, plus the new endpoints for notices, partner banners, site settings and Diáktoll issues ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)). Its pages, routes and templates stay as they are. Those changes land as PRs in that repository, reviewed by a human.
- **website_frontend2** (the SolidStart beta) is out of scope. Its hub beta keeps working against backend2 until backend2 retires at decommissioning, and is scaled down then ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)). The REST shape stays backend2-compatible, so a later port is mostly a transport change.
- The legacy `static` Deployment that serves `/docs` and `/images`, cert-manager, the External Secrets Operator and the other platform pieces stay as they are. Changes to `website_k8s` are separate PRs, left for human review.

## Goals and non-goals

### Goals

| # | Goal | Where |
|---|---|---|
| G1 | Port every backend1 admin feature, unless an ADR retires it, and track each one by its parity ID. | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md), [parity.md](parity.md) |
| G2 | Replace backend2 with a REST API that keeps backend2's field names, so the Angular switch is a transport change, and carry backend2's semantics with the fixes from its open fix branches. backend2's retirement is proven by new tests written from the REST spec, with synthetic fixtures that include the production-only data shapes (entity-encoded bodies, NULL authors, unpositioned menu items); there is no dump-diff harness and no ported backend2 snapshot ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)). | [ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md), [public-api.md](public-api.md) |
| G3 | Check permissions on the server for every operation: list, read, create, update, delete. | [ADR 0007](adr/0007-authorization-four-roles-enforced-on-every-operation.md) |
| G4 | Never lose an editor's work: soft delete, revisions and an activity log for every admin-editable entity. One registry of the record types (`tests/support/record_types.rs`) holds every type, table and public endpoint to it. | [ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) |
| G5 | Keep every public URL stable: post, author and label ids, page slugs, and every `/storage` path on both hosts. | [ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md), [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) |
| G6 | Clean the stored content once at import, so that search finds accented words and the new editor round-trips every body. | [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md), [ADR 0020](adr/0020-search-and-hungarian-ordering.md) |
| G7 | Give editors a Hungarian admin with a rich-text editor that keeps Word and Excel styling, a media library open to every content role, a canteen week editor and a menu tree editor. | [ADR 0021](adr/0021-hungarian-only-admin-ui.md), [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md), [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md), [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) |
| G8 | Ship the release-1 additions: notices, partner banners, site settings and a list of Diáktoll issues, each with an admin screen and a public endpoint. | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) |
| G9 | Replace the static dashboard card with usage statistics: content and editor activity, and self-hosted traffic counts without cookies. | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) |
| G10 | Fit a small single-node edge cluster: one application image, no Redis, no monitoring stack on the node. | [ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md), [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |
| G11 | Keep admin edits visible on the public site on the next request, as they are today. | [public-api.md](public-api.md) |
| G12 | Make the code safe and productive for AI agents: tracked instruction files, the vendored Loco skill, committed guardrails, and these ADRs. | [ADR 0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md), [ADR 0001](adr/0001-record-architecture-decisions.md) |

### Non-goals

| Not doing | Why, and where it is decided |
|---|---|
| A GraphQL endpoint, even a temporary one | One rehearsed flip instead ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md)). |
| Changing the Angular site beyond its read API calls | Only its read API calls are in scope; its pages, routes and templates stay as they are. |
| Porting website_frontend2 | Out of scope ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)). |
| E-mail of any kind: SMTP, self-service password reset, the newsletter | Admins issue reset links or temporary passwords ([ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md)); the newsletter is retired ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)). |
| Logs and Backups screens in the admin | Retired as a documented parity exception; operators use `oc logs` and the runbook ([ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md)). |
| Resizing images or validating their size and width | Images are re-encoded without changing format, dimensions, name or extension ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md)). |
| A full file manager (archives, chmod, network mounts) | A minimal media library instead ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md)). |
| Scheduled publishing in release 1 | A nullable `publish_at` column exists but is unused ([ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)). |
| A raw HTML view in the editor | [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md). |
| Single sign-on or the iam service | Loco JWT with local accounts ([ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md)). |
| react-admin Enterprise code | Soft delete, history, audit log and tree are clean-room open-source implementations ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md), [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md)). |
| Production images built by GitHub Actions | Production images come only from the hub's PAC pipeline ([ADR 0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md)). |

## Components

```mermaid
flowchart TB
  visitor(["Visitors and crawlers"])
  editor(["Editors"])

  subgraph gh["GitHub, Verseghy organisation"]
    repo["website_backend3 repository"]
    gha["GitHub Actions: PR checks"]
    k8srepo["website_k8s repository: GitOps manifests"]
    ghcr[("ghcr.io: website_backend3 images, tagged with the commit SHA, and the editor check's, tagged editor-check-SHA")]
  end

  subgraph hubcluster["Hub cluster: home lab, LAN-only"]
    pac["Pipelines-as-Code, Tekton, Shipwright buildah-ubi9: master builds"]
    updater["Argo CD Image Updater"]
    argocd["Argo CD"]
    monitoring["OpenShift Monitoring"]
    staging["Staging: cut-over rehearsals, developers only"]
  end

  subgraph edgenode["Edge node: single-node MicroShift"]
    msapi["MicroShift API"]
    router["HAProxy router: edge TLS, Routes, request limits"]
    frontend["website_frontend: Angular SSR"]
    backend3["backend3: Loco 1.4.0, one image<br/>/admin: admin SPA via ServeDir<br/>/api/admin: admin API<br/>/api/v1: public read API<br/>/metrics, /_ping, /_readiness"]
    cronjobs["CronJobs: backend3 tasks, same image"]
    media["Media server: unprivileged ubi9/nginx-126<br/>(if the co-mount test passes)"]
    postgres[("PostgreSQL Deployment and PVC")]
    uploads[("Uploads PVC: the /storage files")]
    secret["Secret backend-secrets, from the External Secrets Operator"]
    legacy["backend1 and MySQL: read-only reference view after the flip"]
  end

  visitor -->|HTTPS| router
  editor -->|HTTPS| router
  router -->|"verseghy-gimnazium.net/"| frontend
  router -->|"backend3.microshift.verseghy-gimnazium.net"| backend3
  router -->|"/storage on verseghy-gimnazium.net, backend.microshift.verseghy-gimnazium.net and backend3.microshift.verseghy-gimnazium.net"| media
  router -.->|"backend.microshift.verseghy-gimnazium.net/admin"| legacy
  frontend -->|"GET /api/v1 through the public host name"| backend3
  backend3 --> postgres
  backend3 -->|"writes uploads"| uploads
  media -->|"reads files"| uploads
  cronjobs --> postgres
  secret -.-> backend3
  secret -.-> cronjobs

  repo -->|"pull request"| gha
  repo -->|"push to master"| pac
  pac -->|"push image"| ghcr
  updater -->|"reads tags"| ghcr
  updater -->|"opens image bump PR"| k8srepo
  argocd -->|"reads"| k8srepo
  argocd -->|"applies manifests"| msapi
  msapi -.->|"pulls images"| ghcr
  monitoring -.->|"scrapes /metrics, transport still to design"| backend3
```

| Component | What it is | Decided in |
|---|---|---|
| backend3 | One Loco 1.4.0 binary (`loco-rs = "=1.4.0"`, committed `Cargo.lock`). It serves the admin API, the public API and the admin SPA. Health routes are Loco's `/_ping` (static) and `/_readiness` (checks the database, queue and cache). | [ADR 0004](adr/0004-admin-ui-lives-in-admin-and-ships-in-the-backend3-image.md), [ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), [ADR 0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) |
| Admin SPA | React with ra-core and shadcn-admin-kit, built by a Node stage of the Containerfile, served same-origin at `/admin` by a tower-http `ServeDir` (`index.html` not cached, hashed assets immutable). A custom data provider talks to `/api/admin`. | [ADR 0004](adr/0004-admin-ui-lives-in-admin-and-ships-in-the-backend3-image.md), [ADR 0021](adr/0021-hungarian-only-admin-ui.md) |
| PostgreSQL | A new Deployment with its own PVC on the edge node. It holds the clean domain schema, Loco's job queue table and the safety-net tables. | [ADR 0002](adr/0002-postgresql-as-the-database.md), [ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md) |
| Media server | An unprivileged `ubi9/nginx-126` that serves `/storage/**` on both public hosts, and on the backend3 host for the admin's media previews: `Access-Control-Allow-Origin: *`, real 404s, no directory listing, range requests. Its configuration is [`deploy/media/nginx.conf`](../../deploy/media/README.md) in this repository, which website_k8s copies without its comment lines (Verseghy/website_k8s#83), and the media contract suite tests it in CI (research: DECISIONS R9, D15). backend3 co-mounts the same uploads volume to write uploads. This layout holds only if a co-mount test on a throwaway PVC passes; otherwise backend3 serves `/storage` itself through a dedicated `ServeDir` router at 1 replica with the `Recreate` strategy. | [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) |
| Uploads PVC | The existing uploads volume. Paths do not change, so every `/storage` URL in stored content, the Angular build and external caches keeps working. | [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) |
| CronJobs | Kubernetes CronJobs that run backend3 tasks from the same image, for example queue housekeeping and the daily sitemap backstop, which only enqueues the sitemap job. Running scheduled work outside the Deployment means extra replicas never run it twice. | [ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) |
| Cache and queue | Loco's in-memory cache and Loco's Postgres queue. No Redis. | [ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) |
| Router | The MicroShift HAProxy router terminates TLS with the existing wildcard certificate, which already covers `backend3.microshift.verseghy-gimnazium.net`. Route-level connection and request limits apply to backend3's Routes from day one; the media Routes start without them, so that a classroom behind one address can load a whole gallery. | [ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |
| Hub | Builds images (PAC, Tekton, Shipwright, pushed to ghcr.io), promotes them (Image Updater opens a PR on `website_k8s`, Argo CD syncs it to the edge node), runs staging for rehearsals and runs monitoring. | [ADR 0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md), [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |

### Hosts and paths after the cut-over

| Host and path | Served by | Notes |
|---|---|---|
| `verseghy-gimnazium.net/` | website_frontend (Angular SSR) | Unchanged. |
| `verseghy-gimnazium.net/storage/**` | Media server | URL contract: relative `/storage` links in stored content. The sitemap stays at `/storage/sitemap.xml`. |
| `backend.microshift.verseghy-gimnazium.net/storage/**` | Media server | URL contract: absolute image URLs, the Angular build, its service worker and links shared outside the site. |
| `backend3.microshift.verseghy-gimnazium.net/storage/**` | Media server | Lets the admin show the root-relative `/storage` URLs stored in content and returned by the admin API ([ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md)). |
| `backend3.microshift.verseghy-gimnazium.net/admin` | backend3 (`ServeDir`) | The new admin address for editors. |
| `backend3.microshift.verseghy-gimnazium.net/api/admin/**` | backend3 | Admin API: session cookie, or a Bearer token for scripts. |
| `backend3.microshift.verseghy-gimnazium.net/api/v1/**` | backend3 | Public read API. OpenAPI 3.1 at `/api/v1/openapi.json`. |
| `backend.microshift.verseghy-gimnazium.net/**` (other paths) | backend1, read-only | Reference view during the parallel run. |
| `backend2.microshift.verseghy-gimnazium.net/graphql` | backend2, unchanged, until decommissioning | The Angular site stops calling it at the flip. It keeps serving the frozen data to the website_frontend2 hub beta, to browsers still on the old Angular bundle and to the rollback path ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)). |

## Request flows

### Public read

The Angular site renders on the server and then hydrates in the browser. Both call `/api/v1` on the backend3 host, as the SSR pod calls backend2 today: through the public host name and the router.

```mermaid
sequenceDiagram
  autonumber
  participant V as Visitor's browser
  participant R as Router
  participant F as Angular SSR
  participant B as backend3 /api/v1
  participant P as PostgreSQL
  participant M as Media server
  V->>R: GET https://verseghy-gimnazium.net/posts/123
  R->>F: apex host, path /
  F->>R: GET https://backend3.microshift.verseghy-gimnazium.net/api/v1/posts/123
  R->>B: backend3 host
  B->>P: read post 123 if published, or a draft with a valid preview token
  P-->>B: row
  Note over B: counts the read of a published post or page, without cookies. Preview reads are not counted
  B-->>F: 200 JSON with backend2's field names
  F-->>V: server-rendered HTML
  V->>B: later requests to /api/v1 from the browser (CORS, no credentials)
  V->>R: GET https://verseghy-gimnazium.net/storage/posts_images/...
  R->>M: path /storage
  M-->>V: the file, or a real 404
```

Rules that hold for every public endpoint (details in [public-api.md](public-api.md)):

- Read-only. No cookies are read or set. No account data is returned: no admin users, editor e-mail addresses, roles, preview tokens or audit fields. Staff-directory entries and author bylines are published content.
- Paged lists are capped at 100 items; other lists are bounded by their content. Inputs are validated and errors use one JSON error shape.
- Only published content is returned; a draft is shown only with its preview token.
- Event times leave the API as naive Europe/Budapest `YYYY-MM-DD HH:MM:SS`, so the Angular calendar does not change ([ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md)).
- An admin edit is visible on the next public read.

### Admin write

The SPA and the admin API share one origin, so the session cookie can be `SameSite=Strict` and no CORS is needed.

```mermaid
sequenceDiagram
  autonumber
  participant E as Editor's browser
  participant R as Router
  participant B as backend3
  participant P as PostgreSQL
  E->>R: GET https://backend3.microshift.verseghy-gimnazium.net/admin/
  R->>B: backend3 host
  B-->>E: SPA index.html (not cached) and hashed assets (immutable)
  E->>B: POST /api/admin/auth/login with e-mail and password, then POST /api/admin/auth/totp if two-factor is on
  B->>P: load the user and check the active flag (login throttling applies first)
  Note over B: verify Argon2id, or a legacy bcrypt hash once, then rehash to Argon2id
  B-->>E: Set-Cookie with the Loco JWT (HttpOnly, Secure, SameSite=Strict, about 2 h)
  E->>B: PUT /api/admin/posts/123 with the cookie
  B->>P: load the user by pid, compare the token_version claim, check active
  Note over B: check the permission for this resource and action, validate the input, sanitise HTML with ammonia
  B->>P: one transaction: update the row, write a revision, append to the activity log
  B-->>E: 200 with the saved record, session refreshed on activity
```

- Logout, a password change and deactivating a user bump `token_version`, which revokes every token of that user ([ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md)).
- The SPA hides what the user may not do, but the server is the gate ([ADR 0007](adr/0007-authorization-four-roles-enforced-on-every-operation.md)).
- Scripts use the same API with a Bearer token.

### Media upload and serving

```mermaid
sequenceDiagram
  autonumber
  participant E as Editor's browser
  participant B as backend3
  participant U as Uploads PVC
  participant M as Media server
  participant V as Visitor's browser
  E->>B: multipart upload to /api/admin (media-library button, drag and drop, or the editor's image-upload button)
  Note over B: requires manage media, MIME allow-list (images, PDF, Office), about 128 MiB at most
  Note over B: images: visually lossless re-encode (about q85) and metadata strip, same format, dimensions, name and extension
  B->>U: write the file under the unchanged folder layout
  B-->>E: the public /storage URL, ready to insert into the editor
  V->>M: GET /storage/uploads/... on either host
  M->>U: read the file
  M-->>V: 200 or 206 with Access-Control-Allow-Origin *, or a real 404
```

Images from outside sources are never pasted: pictures in pasted Word, Excel or web content and pasted image files are dropped, and the editor points to the image upload instead. Images copied or cut inside the editor, already under `/storage`, paste normally, and a file dropped from disk is uploaded like one chosen with the image button (research: DECISIONS 15d, 15f; [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md)).

Large uploads need two limits raised on purpose: Loco's request body limit (2,000,000 bytes by default; research: SYNTHESIS §6.6) and the router's timeout for that Route. The router annotations are checked against the MicroShift documentation for the node's confirmed version before they are used ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md)).

### Background and scheduled work

| Work | How it runs | Decided in |
|---|---|---|
| Sitemap (`/storage/sitemap.xml`, from published posts and visible pages) | A Postgres-queue job that the backend3 worker runs after every change of a published post or a visible page (publish, unpublish, trash, restore, slug, visibility, or an edit, which moves its `lastmod`), and writes atomically to the uploads volume; a daily CronJob runs the `enqueue_sitemap` task, which only enqueues the same job as a backstop; the job writes nothing before the import | [ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md), [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md), [ADR 0136](adr/0136-no-sitemap-before-the-import-of-the-posts-and-pages.md) |
| Media storage (the size and the number of the uploaded files per folder, for the dashboard) | A Postgres-queue job, `ScanMediaStorage`, that the backend3 worker runs, because it has the uploads volume; a daily CronJob is to run the `enqueue_media_storage_scan` task, which only enqueues the job. website_k8s has no such CronJob yet. | [ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md), [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) |
| Legacy import and body normalisation | A backend3 task. A CronJob on hub staging runs it every night against the newest `--lock-all-tables` dump; the maintainer runs it once in the flip. It is idempotent and has a dry-run diff. | [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md), [data-migration.md](data-migration.md) |
| Durable background jobs | Loco's Postgres queue | [ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) |

### Delivery

1. A PR runs the checks on GitHub Actions: format, clippy, tests against Postgres, ts-rs and OpenAPI drift, admin lint, typecheck and unit tests, and end-to-end tests, plus the PR-title conventional-commit check and the session-link check ([ADR 0012](adr/0012-delivery-review-commits-and-licensing.md)), the vendored Loco skill equality check ([ADR 0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md)), the toolchain pin, the licence checks and the workflow policy check. [ADR 0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md) has the full list of required checks.
2. After the merge, Pipelines-as-Code on the hub builds the image with Shipwright and pushes `ghcr.io/verseghy/website_backend3:<commit SHA>`, then the small image of the editor's check for the same commit, `editor-check-<commit SHA>` ([ADR 0145](adr/0145-a-small-image-for-the-editor-s-check.md)). Only master is built.
3. Argo CD Image Updater opens a PR on `website_k8s` that bumps the tag. A human approves it.
4. Argo CD syncs the manifests to the edge node.

## Data model overview

backend3 owns a clean domain schema in PostgreSQL ([ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md)). Tables have snake_case plural names. Primary keys are integer identity columns whose legacy values are preserved, because ids are public in URLs, and every sequence is reset past the highest imported id. Only `users` also has a UUID `pid`, which Loco's JWT carries. The importer is the only coupling to the old MySQL schema ([data-migration.md](data-migration.md)).

```mermaid
erDiagram
  authors |o--o{ posts : writes
  posts ||--o{ post_labels : has
  labels ||--o{ post_labels : tags
  canteen_days ||--o{ canteen_day_dishes : serves
  dishes ||--o{ canteen_day_dishes : "appears in"
  pages |o--o{ menu_items : "linked from"
  menu_items |o--o{ menu_items : "parent of"
  users ||--o{ user_roles : holds
  roles ||--o{ user_roles : "granted as"
  users ||--o{ user_permissions : "extra grants"
  users |o--o{ revisions : "saved by"
  users |o--o{ activity_log : "done by"

  posts {
    int id PK "legacy id kept"
    int author_id FK "nullable"
  }
  post_labels {
    int post_id PK, FK
    int label_id PK, FK
  }
  labels {
    int id PK
  }
  authors {
    int id PK
  }
  canteen_days {
    int id PK
  }
  canteen_day_dishes {
    int canteen_day_id PK, FK
    int dish_id PK, FK
  }
  dishes {
    int id PK
  }
  pages {
    int id PK
  }
  menu_items {
    int id PK
    int parent_id FK "nullable"
    int page_id FK "nullable"
  }
  users {
    int id PK
    uuid pid UK "carried by the JWT"
  }
  roles {
    int id PK
  }
  user_roles {
    int user_id PK, FK
    int role_id PK, FK
  }
  user_permissions {
    int user_id PK, FK
    string permission PK
  }
  revisions {
    int id PK
    string entity_type
    int entity_id
    int created_by FK "the user who saved"
  }
  activity_log {
    int id PK
    string entity_type
    int entity_id
    int actor_id FK "NULL for system and import"
  }
  events {
    int id PK
  }
  colleagues {
    int id PK
  }
  notices {
    int id PK
  }
  banners {
    int id PK
  }
  site_settings {
    int id PK
  }
  diaktoll_issues {
    int id PK
  }
  public_read_counts {
    timestamptz day PK "Europe/Budapest midnight"
    string resource PK
    int resource_id PK
  }
  media_storage_scans {
    int id PK
  }
  media_storage_folders {
    string kind PK
    string name PK
  }
```

The diagram shows keys only. ADR 0011 fixes the safety-net tables, and ADR 0019 the read-count table and the two tables of the media storage. Each of the four release-1 content tables takes its name from the migration of its slice PR: `site_settings`, `banners`, `diaktoll_issues` and `notices` are built under the names shown.

| Entity | Holds | Notes | Decided in |
|---|---|---|---|
| `posts` | News posts | Draft or published. The admin requires a date on every save (default today, Europe/Budapest). The column stays nullable for the 16 imported drafts without a date, and `CHECK (NOT published OR date IS NOT NULL)` keeps published posts dated. Featuring needs `publish posts`. A preview token is created with the draft and can be regenerated. A nullable `publish_at` exists but is unused. A derived plain-text column feeds search. | [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md), [ADR 0020](adr/0020-search-and-hungarian-ordering.md) |
| `labels`, `post_labels` | Post labels | Duplicate labels are resolved at import. | [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md) |
| `authors` | Post authors | Posts 55, 61 and 66, which have no author today, get one from the editor-signed resolution list. | [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md) |
| `canteen_days`, `dishes`, `canteen_day_dishes` | The canteen menu | Unique dates; 2 or 3 dishes per day; dishes grouped by course in the week editor. | [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) |
| `events` | Calendar events | Stored as `timestamptz`; rendered as Budapest wall time. | [ADR 0010](adr/0010-all-instants-stored-as-timestamptz.md) |
| `colleagues` | Staff directory | Ordered with ICU `hu` collation, "Dr." stripped. | [ADR 0020](adr/0020-search-and-hungarian-ordering.md) |
| `pages` | Information pages | One page type with a published/hidden flag: title, unique slug, internal note, content (widened column), optional SEO description. Clone makes a unique slug. The API still returns `template = 'page'` and empty extras. | [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) |
| `menu_items` | The "Információk" navigation | A tree by `parent_id` and `position`, capped at 2 levels. The import keeps today's served order. | [ADR 0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) |
| `users` | 40 imported admin accounts | Argon2id hashes, `token_version`, an active flag, last login, must-change flag, optional TOTP with recovery codes. | [ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md) |
| `roles`, `user_roles`, `user_permissions` | Authorization | 4 roles; the role-to-permission map is defined in code and migrations; per-user extra grants. | [ADR 0007](adr/0007-authorization-four-roles-enforced-on-every-operation.md) |
| Audit columns, `deleted_at`, `revisions`, `activity_log` | The safety net | One generic soft-delete convention, one revisions table of JSON snapshots and one append-only activity log for every admin-editable entity. | [ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) |
| `notices`, `banners`, `site_settings`, `diaktoll_issues` | Release-1 additions | Each with an admin screen and a public read endpoint; `banners` holds the partner banners. | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) |
| `public_read_counts` | Dashboard read counts | Daily public API reads per post and page (day, resource, resource_id, reads); no cookies, no IP or user agent. No foreign key: a permanently deleted record keeps its counts. Nothing deletes a row today. Added to every 60 seconds and at shutdown ([public-api.md](public-api.md) §15). | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) |
| `media_storage_scans`, `media_storage_folders` | Dashboard media storage | What the daily scan of the uploads volume measured: the size and the number of the files in each folder at the top of the served tree, beside them and in the media trash, and when the last good and the last failed scan began. | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) |
| Loco's queue table | Durable jobs | Created by Loco's Postgres queue, at every start and by `backend3-cli db migrate` after the migrations, whose set-up waits at most 2 s for its locks (ADR 0076). | [ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md), [ADR 0075](adr/0075-loco-s-job-queue-table-set-up-after-the-migrations.md), [ADR 0076](adr/0076-a-bounded-lock-wait-for-the-job-queue-s-set-up-after-the-mig.md) |

Not carried over: the Laravel bookkeeping table, password reset rows, remember-me tokens, the newsletter table, the page template and "extras" machinery, and the old `deleted_at` columns that were never written (the generic soft-delete convention replaces them). Media files stay on the uploads volume under their existing paths ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md)).

## Security model

| Concern | Design | Decided in |
|---|---|---|
| Transport | HTTPS only. The router terminates TLS and redirects plain HTTP. | [ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) |
| Admin login | E-mail and password (at least 12 characters everywhere), plus TOTP with recovery codes for every account that enrols; TOTP is optional for all and mandatory for none. Throttling per IP and per account, with lockout and backoff. | [ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md), [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |
| Session | Loco JWT in an httpOnly, Secure, `SameSite=Strict` cookie on the same-origin admin host. About 2 h, refreshed on activity. A per-user `token_version` revokes every token on logout, password change or deactivation. Bearer tokens for scripts. A write with the session cookie needs exactly the admin origin in its `Origin` header, a missing one included: the control against pages on sibling hosts of the same site. | [ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md), [ADR 0044](adr/0044-cookie-authenticated-admin-writes-need-the-admin-origin.md) |
| Account lifecycle | Admin-issued one-time reset links or temporary passwords, with a forced change at first login. No e-mail. An active flag with bulk deactivation; last login is visible; deactivated users keep their authorship and history. | [ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md) |
| Authorization | 4 roles and named permissions, checked on the server for list, read, create, update and delete of every resource. Roles are defined in code. Per-user extra grants. | [ADR 0007](adr/0007-authorization-four-roles-enforced-on-every-operation.md) |
| Input | Explicit validation at the API boundary, with error messages that say what to fix. Every stored HTML body is content-v1 and passes a server-side ammonia allow-list; iframes are allowed only for YouTube and padlet embeds. A stored body is served verbatim only when its integrity tag shows that backend3's write path stored it; any other row is served sanitised. | [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) |
| Uploads | `manage media` for the media library, and the entity's own permission for an entity image field; a MIME allow-list (images, PDF, Office documents; entity image fields and the editor's image upload take images only); a size limit of about 128 MiB. The media server only serves static files, with no directory listing. Every `/storage` response carries `nosniff`, and every response except PDF a sandboxing CSP, so no file runs script on any host that serves it. | [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md), [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) |
| Public API | Read-only, no credentials, CORS for any origin, capped list sizes. | [public-api.md](public-api.md) |
| Abuse limits | In code: login throttling, capped lists, and `remote_ip` trusting only the router hop. At the edge: HAProxy connection and request limits on backend3's Routes. | [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |
| Headers | Loco's `secure_headers` and a Content Security Policy for the admin. | [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |
| Log | JSON lines on stdout that never hold a request body, a cookie, a token or a connection string, nor what a person typed into a search box, public or in the admin. The media server's access log has no referrer. | [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md), [ADR 0141](adr/0141-what-people-search-for-kept-out-of-the-log.md) |
| Secrets | Delivered as the `backend-secrets` Secret by the External Secrets Operator. Never in the repository or the image. backend3's keys go into the shared `backend-secrets` ExternalSecret, next to the existing apps' keys. Every credential the website's workloads use is rotated once, as the first phase of the cut-over window, before the write freeze; a rollback does not undo it ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md)). | [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |
| Data safety | Soft delete, revisions and an activity log for every admin-editable entity. Production volumes keep their data when a claim or an Argo CD Application is deleted (reclaim policy `Retain`). The existing backup process is kept unchanged; the new PostgreSQL database and volumes are added to it. backend3 runs no backup job and has no backup screen ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md)). | [ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md), [ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) |
| Agents | Committed deny rules and a PreToolUse hook, which fails closed, block database resets, PV, PVC, Application, namespace and project deletes, the deleting `argocd` commands, finalizer patches and Delete or Recycle reclaim-policy patches, also through `argocd app patch-resource`, Argo CD deletion approvals, forced pod deletes, `kubectl`, port-forwards to cluster databases and Redis, Redis clients (`redis-cli`, `redis-benchmark`, `valkey-cli`, `keydb-cli`) run in cluster pods through `oc exec`, `oc rsh` or `oc debug` or as the command of a pod the agent starts (`oc run`, `oc create job` and the like, an inline manifest), `argocd app patch` of an Application's finalizers, the deletion-approved annotation in an inline manifest, and database commands against anything but localhost. The test harness also refuses non-local databases, a non-local `PGHOSTADDR` beside a local URI included, and in production `backend3-cli` refuses the data-wiping `db` commands and `doctor --config`, which would print every secret. | [ADR 0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md), [ADR 0028](adr/0028-guardrails-as-built-wider-checks-and-a-fail-closed-hook.md), [ADR 0035](adr/0035-guardrails-for-in-cluster-redis-argo-cd-patches-and-deletion.md), [ADR 0036](adr/0036-guardrails-for-redis-clients-in-new-pods-argocd-app-patch-an.md), [ADR 0039](adr/0039-doctor-config-refused-in-production.md), [ADR 0051](adr/0051-pghostaddr-counted-as-a-database-target-beside-every-uri.md) |
| Public repository | No secrets, no description of live weaknesses, no personal data, no session links. CI greps for session links. | [ADR 0001](adr/0001-record-architecture-decisions.md#8-what-a-public-adr-may-contain), [ADR 0012](adr/0012-delivery-review-commits-and-licensing.md) |

## How the cut-over works

1. **Rehearse.** Every night the importer loads the newest `--lock-all-tables` dump into PostgreSQL on the hub's LAN-only staging, normalises it, writes a machine-readable import report, and runs the read-only smoke suite, the task `smoke_public_api`, against staging's `/api/v1` ([cutover.md](cutover.md) §5.2).
2. **Stage.** The Angular build that calls `/api/v1` is built ahead of time and its image bump PR waits. The rewrite makes no change in backend2 ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)): the fixed posts paging and ISO-week handling reach visitors with backend3's `/api/v1` at the flip.
3. **Flip.** In one evening window, every credential is rotated first. Then, with an admin write freeze of about 1-3 h, MySQL goes read-only, the final dump is imported and verified, the Angular REST build is promoted, and after the maintainer's go/no-go the new admin opens.
4. **Point of no return.** The first content change (create, update or delete) in the new admin; logins and rehashes do not count. Before it, rollback is free: revert the Angular tag, so the site reads backend2 again, which never stopped; close the new admin and reset its database; undo any media change made in the window; then lift read-only on MySQL. After it, PostgreSQL is the source of truth and backend3 is fixed forward ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) §8). Only the maintainer may order the manual reverse move, for which the task `export_activity` lists what has to be redone by hand ([cutover.md](cutover.md) §9.2).
5. **Parallel run.** backend1 and MySQL stay up read-only as a reference view, and backend2 and its Redis keep running, unchanged, on the frozen data. All four retire together when the maintainer decides to decommission them ([ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md)).

[ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) records the decision, and [ADR 0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md) amends its backend2 parts. [cutover.md](cutover.md) is the step-by-step plan.

## Repository layout

Planned top-level layout after the bootstrap PR. Paths below the top level are indicative; the bootstrap and slice PRs fix them.

```text
website_backend3/
├── AGENTS.md                Loco's generated agent guide, extended for this project
├── CLAUDE.md                @AGENTS.md plus project rules, incl. the src/domain/ doctrine override
├── Cargo.toml, Cargo.lock   loco-rs = "=1.4.0"; the lock file is committed
├── Containerfile            UBI 9 multi-stage: Node stage for admin/, Rust stage, runtime stage
├── Containerfile.editor-check  the small image of the editor's check: Node.js and one program file (ADR 0145)
├── LICENSE                  AGPL-3.0 text; SPDX identifier AGPL-3.0-only (research: DECISIONS R1)
├── THIRD_PARTY.md           index of vendored code and its own licence files
├── OWNERS, README.md
├── rust-toolchain.toml      exact Rust release, at least 1.94
├── deny.toml, clippy.toml   cargo-deny licence policy; clippy bans (std::env::var, tokio::spawn)
├── about.toml, about.hbs    cargo-about configuration and template for the binary's licence notices (ADR 0042)
├── compose.yaml             throwaway local PostgreSQL for tests and development; the import's MySQL source (profile import)
├── .claude/
│   ├── settings.json        committed deny rules; registers the PreToolUse hook
│   ├── hooks/               guard-bash.sh, the PreToolUse hook
│   └── skills/
│       ├── loco/            Loco skill, vendored verbatim from the locked crate (Apache-2.0)
│       └── backend3/        project skill overrides, if any (never edits to the vendored skill)
├── .github/workflows/       PR checks, and three scheduled runs: advisories, the sanitiser's long run, the live site's drift
├── .tekton/                 Pipelines-as-Code PipelineRun for master builds
├── admin/                   React admin: ra-core + shadcn-admin-kit
│   ├── AGENTS.md            as generated by the kit
│   ├── CLAUDE.md            overrides: Loco data provider, Hungarian i18n
│   └── src/
│       ├── bindings/        ts-rs output, generated and committed
│       ├── components/      shadcn-admin-kit and shadcn/ui code, with its MIT licence
│       ├── data-provider/   the hand-written data provider and the generic reads of the admin list contract
│       └── resources/       one directory of screens per resource, and ResourceList, the list page of every resource
├── config/                  development.yaml, test.yaml, production.yaml
├── data/                    versioned data the tasks read, shipped in the image as /app/data/
│   └── import/              resolutions.toml, the defect resolution list (data-migration.md §8.2)
├── deploy/
│   └── media/               the media server: nginx.conf, which website_k8s copies without its comment lines, and the pinned image
├── docs/
│   └── design/              this documentation
├── examples/                media_contract.rs: the /storage contract suite against a running server
├── migration/               Sea-ORM migrations
├── scripts/
│   ├── crate-notices.sh     writes and checks the binary's licence notices for /app/licenses/ (ADR 0042)
│   ├── sync-loco-skill.sh   re-vendors the skill from the locked loco-rs crate
│   └── sync-parity-issues.sh  one GitHub issue per parity ID
├── src/
│   ├── app.rs               Loco hooks: routes, the ServeDir mounts, initializers
│   ├── controllers/         admin API and public API handlers
│   ├── domain/              pure logic: no I/O, no AppContext, unit and property tests
│   ├── dtos/                request and response types: the API contract (ts-rs, utoipa)
│   ├── models/              Sea-ORM entities and Active Record model logic
│   ├── tasks/               import, normalisation, sitemap and other tasks
│   └── workers/             Postgres-queue jobs
└── tests/                   integration tests against a local PostgreSQL; media_contract/, the /storage contract suite; rich_text/, the sanitiser's black-box tests, a binary of their own
```

| Path | Decided in |
|---|---|
| `src/domain/`, the doctrine override in `CLAUDE.md`, `clippy.toml` | [ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md) |
| `migration/` | [ADR 0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md) |
| `admin/`, `Containerfile` | [ADR 0004](adr/0004-admin-ui-lives-in-admin-and-ships-in-the-backend3-image.md) |
| `Containerfile.editor-check` | [ADR 0145](adr/0145-a-small-image-for-the-editor-s-check.md) |
| `src/dtos/`, `admin/src/bindings/` | [ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) |
| `LICENSE`, `THIRD_PARTY.md` | [ADR 0012](adr/0012-delivery-review-commits-and-licensing.md) |
| `about.toml`, `about.hbs`, `scripts/crate-notices.sh` | [ADR 0042](adr/0042-licence-notices-of-the-crates-linked-into-the-backend3-binary.md) |
| `data/` | [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md) §3, [ADR 0045](adr/0045-versioned-task-data-in-the-image-at-app-data.md) |
| `.github/workflows/`, `.tekton/`, `rust-toolchain.toml`, `deny.toml`, `compose.yaml` | [ADR 0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md); for `.github/workflows/`, also [ADR 0029](adr/0029-no-filters-or-job-conditions-on-required-ci-jobs.md) |
| `scripts/sync-parity-issues.sh` | [ADR 0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) |
| `AGENTS.md`, `CLAUDE.md`, `.claude/`, `scripts/sync-loco-skill.sh` | [ADR 0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md), [ADR 0028](adr/0028-guardrails-as-built-wider-checks-and-a-fail-closed-hook.md), [ADR 0035](adr/0035-guardrails-for-in-cluster-redis-argo-cd-patches-and-deletion.md), [ADR 0036](adr/0036-guardrails-for-redis-clients-in-new-pods-argocd-app-patch-an.md) and [ADR 0051](adr/0051-pghostaddr-counted-as-a-database-target-beside-every-uri.md) (`.claude/settings.json`, `.claude/hooks/`) |

The Containerfile stays on UBI 9 because the hub's build nodes cannot run UBI 10 userlands, and it uses a Rust toolchain of at least 1.94, the minimum for `loco-rs` 1.4.0 and Sea-ORM 2 (research: SYNTHESIS §1.8.2, §6.1).

## Architecture decision records

ADRs 0001 to 0024 were accepted on 2026-10-24.
ADR 0013 was accepted once the maintainer had also answered the follow-up questions on the detailed editor design (research: DECISIONS 15a-15g).
ADR 0025 was accepted on 2026-10-25; it amends ADR 0012 §1 and one sentence of ADR 0005 §5.
ADR 0026 was accepted on 2026-10-25; it amends ADR 0003, two consequences of ADR 0012, and ADR 0019.
ADR 0027 was accepted on 2026-10-25; it amends ADR 0022 §4 and two sub-bullets of ADR 0012 §4.
ADR 0028 was accepted on 2026-10-25; it amends ADR 0024 §4 and carries the updated recipe list of ADR 0024 §2.
ADR 0029 was accepted on 2026-10-25; it amends the `Workflow policy` and `Toolchain` rows of ADR 0022 §3.
ADR 0030 was accepted on 2026-10-25; it amends ADR 0021 §2.
ADR 0031 was accepted on 2026-10-25; it amends ADR 0012 §1 item 5 (and item 1 for this ADR only) and five parts of ADR 0025 (§2 rule 1, the §1 rows for ADR 0012 §1 items 5 and 1, the first positive consequence, and the follow-up to re-measure the estimates), so that about 500 hand-written lines is guidance, slices ship as built and only a human reviewer may ask for a split.
ADR 0032 was accepted on 2026-10-25; it amends ADR 0019 §3.
ADR 0033 was accepted on 2026-10-26; it amends ADR 0015 §7 and its "What must be true in code and tests".
ADR 0034 was accepted on 2026-10-25; it amends public-safety rule 1 of ADR 0024 §1 and ADR 0001 §8.
ADR 0035 was accepted on 2026-10-26; it amends ADR 0028 §3 to §7 and its risks.
ADR 0036 was accepted on 2026-10-26; it amends ADR 0035 §2 to §5, its risks and its follow-up work.
ADR 0037 was accepted on 2026-10-31; it amends the structural-pass bullet of ADR 0013 §5.
ADR 0038 was accepted on 2026-11-01; it amends one bullet of ADR 0012 §4.
ADR 0039 was accepted on 2026-10-25; it amends the CLI pre-check of ADR 0024 §4 layer 3 and the "What must be true in code and tests" list under ADR 0024's Consequences.
ADR 0040 was accepted on 2026-11-01; it amends the account-creation rule of ADR 0006 §4 and the CLI pre-check of ADR 0024 §4 layer 3, and adds the seed account's password to the values that public-safety rule 1 allows in ADR 0034 §2.
ADR 0041 was accepted on 2026-11-01; it amends point 2, the tz-data procedure in the Consequences and the "What must be true in code and tests" of ADR 0010.
ADR 0042 was accepted on 2026-11-01; it amends one bullet of ADR 0012 §4, two rows of ADR 0022 §2 and two rows of ADR 0022 §3, one of them as ADR 0029 §3 gives it.
ADR 0043 was accepted on 2026-11-01; it amends ADR 0013 §1 (the YouTube canonical shape and `POLICY_VERSION`), §2 (the YoutubeEmbed row) and follow-up 7.
ADR 0044 was accepted on 2026-11-15; it amends the third bullet and the Bearer exemption of ADR 0006 §3, one test item of ADR 0006's Consequences, and the flowchart and the status codes of ADR 0007 §5.
ADR 0045 was accepted on 2026-11-15; it amends the `Runtime` row of ADR 0022 §2, as ADR 0042 §4 gives it.
ADR 0046 was accepted on 2026-11-15; it amends the CORS row of the media contract in ADR 0015 §1, the matching line of that section's nginx sketch and the CORS item of ADR 0015's "What must be true in code and tests".
ADR 0047 was accepted on 2026-11-15; it amends the second, third and fourth bullets of ADR 0017 §3.
ADR 0048 was accepted on 2026-12-08; it amends ADR 0030 §2 and §3.
ADR 0049 was accepted on 2026-11-15; it amends the lone-URL list of ADR 0043 §2 and the notice of ADR 0043 §4.
ADR 0050 was accepted on 2026-12-08; it amends ADR 0011 §5 and §6 and the "Per client address" and Audit rows of ADR 0023 §3.
ADR 0051 was accepted on 2026-12-08; it amends layer 3 of ADR 0024 §4, the "What must be true in code and tests" list under ADR 0024's Consequences, and the first row of the table in ADR 0028 §4.
ADR 0052 was accepted on 2026-12-08; it amends the second and third bullets of ADR 0047 §3.
ADR 0053 was accepted on 2026-12-08; it amends ADR 0011 §1 and §5.
ADR 0055 was accepted on 2026-12-08; it amends ADR 0004 §3.
ADR 0056 was accepted on 2026-12-08; it amends ADR 0011 §8.
ADR 0057 was accepted on 2026-12-08; it amends ADR 0016 §3.
ADR 0060 was accepted on 2026-12-08; it amends ADR 0057 §1 and §2.
ADR 0061 was accepted on 2026-12-08; it amends ADR 0006 §6 and settles a reading of its §5.
ADR 0062 was accepted on 2026-12-09; it amends ADR 0006 §5 and ADR 0007 §6.
ADR 0063 was accepted on 2026-12-09; it amends the "Revert" bullet of ADR 0011 §4 for posts.
ADR 0064 was accepted on 2026-12-09; it amends ADR 0018 §4.4 and ADR 0021 §4.
ADR 0065 was accepted on 2026-12-09; it amends ADR 0057 §1 and §2, as ADR 0060 gave them.
ADR 0066 was accepted on 2026-12-09; it amends ADR 0057 §1 and §2, as ADR 0060 and ADR 0065 gave them, and the "Per account" row of ADR 0023 §3.
ADR 0067 was accepted on 2026-12-09; it amends ADR 0057 §1 and §2, as ADR 0060, ADR 0065 and ADR 0066 gave them.
ADR 0068 was accepted on 2026-12-09; it amends ADR 0011 §2 and §4.
ADR 0069 was accepted on 2026-12-09; it amends ADR 0006 §6, and ADR 0065 §1 and its "What must be true in code and tests".
ADR 0070 was accepted on 2026-12-10; it amends ADR 0062 §2, ADR 0006 §5 and §7, ADR 0066 §3 and the "Per account" row of ADR 0023 §3, as ADR 0066 gave it.
ADR 0071 was accepted on 2026-12-10; it amends ADR 0007 §6 and ADR 0006 §5.
ADR 0072 was accepted on 2026-12-10; it amends ADR 0057 §1, as ADR 0060, ADR 0065, ADR 0066 and ADR 0067 gave it, and the "Not covered" bullet of ADR 0067 §1.
ADR 0073 was accepted on 2026-12-10; it amends ADR 0063 §2 and, for pages, the "Revert" bullet of ADR 0011 §4.
ADR 0074 was accepted on 2026-12-10; it amends the "How" and "Both bodies of the route" bullets of ADR 0067 §1 and, for a recovery code, its positive consequence.
ADR 0075 was accepted on 2026-12-10; it amends ADR 0016 §3.
ADR 0076 was accepted on 2026-12-11; it amends ADR 0075 §2 and §3.
ADR 0077 was accepted on 2026-12-11; it amends ADR 0018 §2.1 and §2.4 for the slug of a copied page, and the validation table of ADR 0018 §3.2.
ADR 0078 was accepted on 2026-12-11; it amends the "Lost device and lost codes" row of ADR 0006 §6, and ADR 0007 §6.
ADR 0079 was accepted on 2026-12-11; it amends no ADR, and bounds the lock waits of the migrations that `db migrate` applies with a key of its own beside ADR 0076's.
ADR 0080 was accepted on 2026-12-11; it amends the Move row of ADR 0018 §3.3 and, for the move of a menu item among its siblings, ADR 0011 §2 and §4.
ADR 0081 was accepted on 2026-12-11; it amends the user row of ADR 0011 §6, as ADR 0050 §4 gives it, and the Trash row of ADR 0011 §8.
ADR 0082 was accepted on 2026-12-18; it amends ADR 0011 §2 and §4 for the steps that change a partner banner's place, and ADR 0019 §5 for the rules of the banners' `position`.
ADR 0090 was accepted on 2026-12-18; it amends the Move row of ADR 0018 §3.3, as ADR 0080 gives it, and, for the move of a menu item to another parent, ADR 0011 §2, §4 and the `details` row of §5, and decides what ADR 0080 §1 left to that move.
ADR 0092 was accepted on 2026-12-18; it amends ADR 0073 §2 and, for partner banners and Diáktoll issues, the "Revert" bullet of ADR 0011 §4.
ADR 0093 was accepted on 2026-12-18; it amends the `validate_content` bullet of ADR 0013 §5.
ADR 0094 was accepted on 2026-12-18; it amends ADR 0021 §4.
ADR 0097 was accepted on 2026-12-19; it amends ADR 0092 §2, the "Revert" bullet of ADR 0011 §4 for notices, ADR 0010's "Wire formats" table and the sentence after it, and the row "Instants other than event start and end (admin API)" of ADR 0005 §3.
ADR 0098 was accepted on 2026-12-19; it amends the History and Activity log rows of ADR 0011 §8, and the negative consequence and one bullet of the follow-up work of ADR 0090.
ADR 0099 was accepted on 2026-12-19; it amends ADR 0011 §2, §3 and §4 and the Trash and Restore rows of ADR 0018 §3.3 for the menu item trash, and marks done the depth check on a restore of ADR 0090's follow-up work.
ADR 0108 was accepted on 2026-12-21; it amends no ADR, and is the first use of Loco's cache, which ADR 0016 §2 allows with the measurement that it records.
ADR 0109 was accepted on 2026-12-19; it amends ADR 0015 §5 and §6.
ADR 0110 was accepted on 2026-12-19; it amends ADR 0056 §4.
ADR 0111 was accepted on 2026-12-21, once the maintainer had answered its questions (research: DECISIONS R70 (D328 to D334)); it amends ADR 0015 §5.
ADR 0112 was accepted on 2026-12-21; it amends ADR 0023 §9, whose scrapes it designs without backend2's endpoint, ADR 0003 §4 and §6, to which its monitoring adds one more prerequisite of the window and one more go/no-go check, and ADR 0013's follow-up 6, whose alert on a non-zero value becomes one on any increase.
ADR 0113 was accepted on 2026-12-22; it records the maintainer's answer that staging gets a seed (research: DECISIONS R80 (D363)), which ADR 0040 §5 asks for, amends ADR 0040, whose two refusals of `db seed` and whose section 5 stay, and amends one sentence of ADR 0014 for the one host name in the code.
ADR 0114 was accepted on 2026-12-22, once the maintainer had answered its question (research: DECISIONS R83 (D370)); it amends the second and third bullets of ADR 0047 §3.
ADR 0118 was accepted on 2026-12-22; it amends step 5 of ADR 0041 §3 and, with it, the tz-data procedure in the Consequences of ADR 0010.
ADR 0123 was accepted on 2026-12-23; it amends the lock paragraph of ADR 0016 §4 for the task `compare_import_reports` alone.
ADR 0129 was accepted on 2026-12-23; it amends two sentences of ADR 0013 (§2 and Consequences).
ADR 0130 was accepted on 2026-12-23, and its section 3 on 2026-12-24 (research: DECISIONS R87 (D387), R88 (D397)); it amends ADR 0016 §3.
ADR 0133 was accepted on 2026-12-23; it amends the "Key rotation" row of ADR 0006 §6.
ADR 0134 was accepted on 2026-12-23; it amends ADR 0003 §7 and §9 and ADR 0023 §11.
ADR 0136 was accepted on 2026-10-25; it amends ADR 0019 §4.
ADR 0137 was accepted on 2026-12-24; it amends one sentence of ADR 0013's Consequences.
ADR 0138 was accepted on 2026-12-24; it amends ADR 0114 §1 and §2.
ADR 0139 was accepted on 2026-12-24; it amends point 5 of ADR 0018 §3.6 for a dry run of the import, and the first and second bullets of ADR 0047 §3 for D9.
ADR 0140 was accepted on 2026-12-26; it amends the name of the preview's second option in ADR 0013 §9 (research: DECISIONS R92 (D427)).
ADR 0141 was accepted on 2026-12-25; it amends the "Logs" paragraph of ADR 0023 §9 and the `Referrer-Policy` of `/admin` in its §6.
ADR 0142 was accepted on 2026-12-25, once the maintainer had answered its question (research: DECISIONS R91 (D423)).
ADR 0143 was accepted on 2026-12-26, once the maintainer had answered its question (research: DECISIONS R92 (D428)); it amends the lock paragraph of ADR 0016 §4 for `smoke_public_api`.
ADR 0144 was accepted on 2026-12-26; it amends point 4 of ADR 0137's Decision (research: DECISIONS R93 (D435)).
ADR 0145 was accepted on 2026-12-26 (research: DECISIONS R93 (D434)); it amends ADR 0022 §1, two passages of its §3 and §4, one bullet of ADR 0012 §4 and one limit in ADR 0038 §1.
ADR 0148 was accepted on 2026-12-24; it amends, for imported bodies only, ADR 0037 §2 and the structural-pass bullet of ADR 0013 §5.
The [ADR index](adr/README.md) has longer summaries and the template.

| ADR | Decision | Status | Summary |
|---|---|---|---|
| [0001](adr/0001-record-architecture-decisions.md) | Record architecture decisions | Amended | Decisions are numbered ADRs; the 2026-10-24 answers are the source; only a new, maintainer-accepted ADR changes an Accepted one. |
| [0002](adr/0002-postgresql-as-the-database.md) | PostgreSQL as the database | Accepted | A new PostgreSQL Deployment and PVC with a clean schema, filled by an import task. |
| [0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) | Cut-over: one rehearsed flip, then a read-only parallel run | Amended | Nightly rehearsals, production MySQL left unaltered and dumped with `--lock-all-tables`, every credential rotated once at the start of the window, one evening write freeze, no GraphQL shim, backend1 and MySQL kept read-only until the maintainer decommissions them. |
| [0004](adr/0004-admin-ui-lives-in-admin-and-ships-in-the-backend3-image.md) | Admin UI lives in admin/ and ships in the backend3 image | Amended | `admin/` in this repository, one image, served same-origin at `/admin` by `ServeDir`. |
| [0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) | Rust DTOs are the API contract (ts-rs + utoipa OpenAPI) | Amended | Rust DTOs generate the admin's TypeScript types and an OpenAPI 3.1 document at `/api/v1/openapi.json`. |
| [0006](adr/0006-admin-authentication-and-account-lifecycle.md) | Admin authentication and account lifecycle | Amended | Cookie JWT with `token_version`, bcrypt-to-Argon2id rehash, admin-issued resets, 12 characters, optional TOTP, active flag. |
| [0007](adr/0007-authorization-four-roles-enforced-on-every-operation.md) | Authorization: four roles, enforced on every operation | Amended | The 4 roles and their permissions, checked on every operation, defined in code. |
| [0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md) | Code layout: a pure src/domain/ beside Loco models | Accepted | Pure `src/domain/`, explicit arguments for external systems, fat models. |
| [0009](adr/0009-clean-domain-schema-with-preserved-integer-ids.md) | Clean domain schema with preserved integer ids | Accepted | snake_case domain tables, dead tables dropped, legacy ids kept, UUID `pid` on users only. |
| [0010](adr/0010-all-instants-stored-as-timestamptz.md) | All instants stored as timestamptz | Amended | Event times included; the API renders them as naive Budapest time. |
| [0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) | Safety net: soft delete, revisions and an activity log for every entity | Amended | One generic convention for every admin-editable entity, with clean-room trash, history and audit screens. |
| [0012](adr/0012-delivery-review-commits-and-licensing.md) | Delivery, review, commits and licensing | Amended | Design first, vertical slices, self-merge with a final human review, conventional commits, AGPL-3.0-only. |
| [0013](adr/0013-rich-text-editor-and-html-sanitiser.md) | Rich-text editor and HTML sanitiser | Amended | content-v1 as the one stored HTML format; TipTap 3 with MIT packages only; Windows desktop Word and Excel paste that keeps styling; no outside pictures pasted; an ammonia sanitiser on every write; stored bytes served verbatim only with a valid integrity tag; strict image uploads and `/storage` headers; an editor styled like website_frontend2 with an Angular preview. |
| [0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) | One host: backend3.microshift.verseghy-gimnazium.net | Amended | `/admin`, `/api/admin` and `/api/v1` on one host. |
| [0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) | Media: separate static server, media library, image optimisation | Amended | nginx serves `/storage` on both public hosts and for the admin; a minimal media library; a visually lossless re-encode, no resize. |
| [0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) | No Redis: in-memory cache, Postgres queue, CronJob tasks | Amended | No Redis: PostgreSQL backs data, jobs and shared state; scheduled work runs as CronJobs. |
| [0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md) | Legacy data import: normalisation and defect resolution | Amended | Idempotent HTML normalisation and an editor-signed list of data fixes, then constraints. |
| [0018](adr/0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) | Content model: publishing, pages, menu tree, canteen week editor | Amended | Publishing fixes, one page type, a clean-room menu tree, a canteen week editor. |
| [0019](adr/0019-scope-parity-tracking-retired-features-release-1-additions.md) | Scope: parity tracking, retired features, release-1 additions | Amended | Parity issues per ID, three retired features, four additions, frontend2 out of scope; the dashboard shows usage statistics and self-hosted API read counts. |
| [0020](adr/0020-search-and-hungarian-ordering.md) | Search and Hungarian ordering | Accepted | Derived plain-text column with `unaccent`, ICU `hu` ordering. |
| [0021](adr/0021-hungarian-only-admin-ui.md) | Hungarian-only admin UI | Amended | One complete Hungarian message file; English only as a fallback. |
| [0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md) | Builds and CI: PAC for production images, GitHub Actions for PR checks | Amended | Hub builds the images; GitHub Actions checks the PRs. |
| [0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) | Operations: hardening, rate limits, monitoring, backups, secrets | Amended | Hardened internet-facing admin, router limits from day one, hub-only monitoring, backups extended to the new parts, backend3's keys in the shared `backend-secrets`. |
| [0024](adr/0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) | AI maintainability: instruction files, the Loco skill, guardrails | Amended | Tracked instruction files, exact-pinned vendored skill with a CI check, committed guardrails. |
| [0025](adr/0025-delivery-exceptions-for-the-backend3-slice-plan.md) | Delivery exceptions for the backend3 slice plan | Amended | Amends ADR 0012 §1 and ADR 0005 §5: six named slice classes of about 500 lines each, the users screens after labels, the spike endpoints re-added by the two posts slices. |
| [0026](adr/0026-backend2-unchanged-and-running-until-decommissioning.md) | backend2 unchanged and running until decommissioning | Accepted | Amends ADR 0003, ADR 0012 and ADR 0019: no change in website_backend2 (PLT-29 retired); backend2 and its Redis keep running on the frozen data through the parallel run and retire with backend1 and MySQL at decommissioning. |
| [0027](adr/0027-per-package-licence-exceptions-and-the-loco-advisory-ignores.md) | Per-package licence exceptions and the Loco advisory ignores | Accepted | Amends ADR 0022 §4 and ADR 0012 §4: the licences beyond ADR 0022's table only for named crates and packages, in both `deny.toml` and the npm policy; three advisory ignores until the Loco bump. |
| [0028](adr/0028-guardrails-as-built-wider-checks-and-a-fail-closed-hook.md) | Guardrails as built, wider checks and a fail-closed hook | Amended | Amends ADR 0024 §4: the hook as built, namespace, project, Argo CD, patch, port-forward and `mariadb` checks, and a fail-closed exec-form hook entry, in both repositories. |
| [0029](adr/0029-no-filters-or-job-conditions-on-required-ci-jobs.md) | No filters or job conditions on required CI jobs | Amended | Amends ADR 0022 §3: no filter or job-level condition can skip a required PR check, the schedule guard excepted, and no `needs:` or `continue-on-error` can turn its failure into a pass; the `Toolchain` row names all its checks. |
| [0030](adr/0030-app-and-kit-namespaces-in-the-hungarian-message-file.md) | App and kit namespaces in the Hungarian message file | Amended | Amends ADR 0021 §2: `kit.*` for the copied kit files' own strings, `app.*` for backend3's shell; `ra.*` stays exactly the English pack plus three kit-only keys. |
| [0031](adr/0031-slice-size-as-guidance-slices-shipped-as-built.md) | Slice size as guidance; slices shipped as built | Accepted | Amends ADR 0012 §1 item 5 (and item 1 for this ADR only) and five parts of ADR 0025 (§2 rule 1, the §1 rows for ADR 0012 §1 items 5 and 1, the first positive consequence, and the follow-up to re-measure the estimates): about 500 hand-written lines is guidance, not a limit; slices go in as single PRs as built and are split for size only when a human reviewer asks; the estimates are no longer re-measured. |
| [0032](adr/0032-backend1-s-public-rest-api-retired.md) | backend1's public REST API retired | Accepted | Amends ADR 0019 §3: backend1's `routes/api.php` is not ported (PUB-14, retired); the first `/api/v1` slice pins its `404`s. |
| [0033](adr/0033-image-optimisation-ssim-floor-reference-parsing-cpu-limits-a.md) | Image optimisation: SSIM floor, reference parsing, CPU limits and PNG chunks | Accepted | Amends ADR 0015 §7 and its "What must be true in code and tests": a lossy re-encode is kept only when 5 % smaller and at a luma SSIM of 0.98; 4:2:0 JPEG re-encodes, non-YCbCr JPEGs stripped only; parsing follows the reference decoders, a GIF with no image refused, animated lossy WebP stripped only; animation and JPEG scan limits before decoding; a PNG preset by size; APNG and HDR chunks kept, a broken APNG cut at its first defect. |
| [0034](adr/0034-test-hashes-and-throwaway-keys-refused-in-production.md) | Test hashes and throwaway keys, refused in production | Amended | Amends public-safety rule 1 (ADR 0024 §1, ADR 0001 §8): invented test hashes and published throwaway keys are allowed, and production refuses every published key. |
| [0035](adr/0035-guardrails-for-in-cluster-redis-argo-cd-patches-and-deletion.md) | Guardrails for in-cluster Redis, Argo CD patches and deletion approval | Amended | Amends ADR 0028: `redis-cli` through `oc exec`, `oc rsh` or `oc debug`, `argocd app confirm-deletion`, finalizer and reclaim-policy patches through `argocd app patch-resource`, and the `deletion-approved` annotation are blocked in both repositories; the port-forward readings are confirmed. |
| [0036](adr/0036-guardrails-for-redis-clients-in-new-pods-argocd-app-patch-an.md) | Guardrails for Redis clients in new pods, argocd app patch and inline manifests | Accepted | Amends ADR 0035 on D110's answer: a Redis client as the command of a pod the agent starts (`oc run`, `oc create job` and the like, an inline manifest), `redis-benchmark`, `valkey-cli` and `keydb-cli`, `argocd app patch` of an Application's finalizers and the `deletion-approved` annotation in an inline manifest are blocked in both repositories; manifest files and shell-computed words stay recorded gaps. |
| [0037](adr/0037-nested-links-unwrapped-by-the-sanitiser-s-structural-pass.md) | Nested links unwrapped by the sanitiser's structural pass | Amended | Amends ADR 0013 §5: the structural pass unwraps a link nested inside another link unless a table cell lies between them, so the sanitiser settles in at most three passes; output changed in place with no version bump. |
| [0038](adr/0038-licence-notices-of-the-bundled-admin-packages.md) | Licence notices of the bundled admin packages | Amended | Amends ADR 0012 §4: `admin/dist/licenses.txt`, written by Vite's `build.license` and completed by backend3's plugin, lists every bundled npm package and the licence files of the copied code in the bundle, with their texts; backend3 serves it at `/admin/licenses.txt`. The binary's crates get a notices file of their own in the image (D115). |
| [0039](adr/0039-doctor-config-refused-in-production.md) | `doctor --config` refused in production | Accepted | Amends ADR 0024 §4 layer 3: `backend3-cli` refuses `doctor --config` in production, because it prints every secret of the configuration. |
| [0040](adr/0040-local-seed-account-and-every-db-seed-refused-in-production.md) | Local seed account, and every `db seed` refused in production | Amended | Amends ADR 0006 §4, ADR 0024 §4 layer 3 and ADR 0034 §2: one invented seed account for local databases only, every `db seed` refused in production, and rule 1 allowing the account's published password while production refuses every seed. |
| [0041](adr/0041-budapest-midnight-parity-and-a-two-sided-tz-data-procedure.md) | Budapest-midnight parity and a two-sided tz-data procedure | Amended | Amends ADR 0010's stored days, tz-data procedure and tests: a test compares backend3's and PostgreSQL's Budapest midnights on every day to 2099, a snapshot pins backend3's, no later day is stored, and a change to either side's tz data passes them before it merges. |
| [0042](adr/0042-licence-notices-of-the-crates-linked-into-the-backend3-binary.md) | Licence notices of the crates linked into the backend3 binary | Accepted | Amends ADR 0012 §4 and rows of ADR 0022 §2 and §3: every image carries `/app/licenses/`, with the licence texts of the binary's crates that cargo-about writes from `Cargo.lock` in the rust stage, their `NOTICE` files, the standard library's notices and the IJG statement; the image build and a step of the required licence job fail on a gap (D115, with its readings confirmed as built by D125). |
| [0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md) | YouTube embed input, playlists, ids, minimum height and Referer | Amended | Amends ADR 0013 §1, §2 and follow-up 7: YouTube embed code is converted from plain text, share and playlist links on the bare host are read, video ids are exactly 11 characters, `videoseries` needs `list`, the player gets a locked `min-height: 200px` (`POLICY_VERSION` bumped to `"content-v2"`), and public renderers must keep `referrerpolicy`. |
| [0044](adr/0044-cookie-authenticated-admin-writes-need-the-admin-origin.md) | Cookie-authenticated admin writes need the admin Origin | Accepted | Amends ADR 0006 §3 (D08) and ADR 0007 §5: a write with the session or two-factor cookie needs exactly one `Origin` header equal to the admin origin (`HOST` in production), so a missing one is refused too, with `403 origin_mismatch` before the session is opened; Bearer requests without a credential cookie, reads and a sign-in without one (D152) are not checked. |
| [0045](adr/0045-versioned-task-data-in-the-image-at-app-data.md) | Versioned task data in the image at /app/data | Accepted | Amends the `Runtime` row of ADR 0022 §2: the image ships the repository's `data/` at `/app/data/`, among it the import's defect resolution list at `/app/data/import/resolutions.toml` (D12); `tests/image_data/` fails a Containerfile that stops copying it. |
| [0046](adr/0046-only-content-range-exposed-to-cross-origin-storage-readers.md) | Only Content-Range exposed to cross-origin `/storage` readers | Accepted | Amends ADR 0015 §1: `/storage` exposes only `Content-Range` to cross-origin scripts, so a cross-origin pdf.js reads PDFs whole, as from backend1; ranges themselves are unchanged. |
| [0047](adr/0047-import-dry-runs-collect-every-defect-and-refusal.md) | Import dry runs collect every defect and refusal | Amended | Amends ADR 0017 §3: `apply` still stops at the first uncovered defect instance, failed precondition or refused row; a dry run lists them all with the proposed defaults, writes the editors' sign-off sheet `signoff.md`, and exits non-zero at its end (D49); D10's entries are optional and a D3 entry pins the fix made in the source, as data-migration.md §8.1 says, and an N7 entry that is no longer needed is listed without a problem (D161). |
| [0048](adr/0048-shared-form-controls-under-app-form-in-the-message-file.md) | Shared form controls under app.form in the message file | Accepted | Amends ADR 0030 §2 and §3: `app.form.*` for the strings of the controls that every resource form shares, the save buttons and the colour picker's label (D179). |
| [0049](adr/0049-youtube-mix-lists-dropped-from-links.md) | YouTube Mix lists dropped from links | Accepted | Amends ADR 0043 §2 and §4: a YouTube link whose `list` starts with `RD` (a Mix) embeds only its video, with the dropped-options notice, and a `/playlist` link to a whole Mix is refused; embed addresses, stored bodies and the server keep every list (D164). |
| [0050](adr/0050-account-locked-entries-for-known-accounts-only.md) | account_locked entries, for known accounts only | Accepted | Amends ADR 0011 §5 and §6 and ADR 0023 §3: a lock of a live account writes `account_locked`; failures and locks of unknown or trashed accounts' addresses write no entry; the sign-in limit per client address counts IPv6 clients per /64 network (D188, D189). |
| [0051](adr/0051-pghostaddr-counted-as-a-database-target-beside-every-uri.md) | `PGHOSTADDR` counted as a database target beside every URI | Accepted | Amends ADR 0024 §4 layer 3 and ADR 0028 §4: a non-local `PGHOSTADDR` is refused in development, test and e2e, and with a destructive start-up flag elsewhere, whatever host the URI names; the hook counts it for the cargo commands and `sea-orm-cli` too (D174). |
| [0052](adr/0052-duplicate-labels-linked-on-the-sign-off-sheet.md) | Duplicate labels linked on the sign-off sheet | Accepted | Amends ADR 0047 §3: on the editors' sign-off sheet, each label of a duplicate group has the path of its public page, `/search/label/<id>` (D184). |
| [0053](adr/0053-media-folder-create-entries-for-new-media-library-folders.md) | media_folder_create entries for new media library folders | Accepted | Amends ADR 0011 §1 and §5: a new media library folder writes a `media_folder_create` entry (D190). |
| [0055](adr/0055-compressed-copies-of-the-admin-files-written-at-build-time.md) | Compressed copies of the admin files written at build time | Accepted | Amends ADR 0004 §3: the admin build writes a Brotli and a gzip copy of each text file, and backend3 sends the one the client accepts instead of compressing (D197). |
| [0056](adr/0056-deleting-several-records-at-once-from-a-list.md) | Deleting several records at once from a list | Amended | Amends ADR 0011 §8: every resource list with a trash deletes the selected rows together, with one question, one „Visszavonás” and a result per record (D194). |
| [0057](adr/0057-sign-in-database-steps-that-outlive-a-disconnect.md) | Sign-in database steps that outlive a disconnect | Amended | Amends ADR 0016 §3: a started database step of a sign-in or own password change runs to its end after a disconnect, and one that gets no connection in time answers `503 server_busy` (D198, D199). |
| [0060](adr/0060-own-e-mail-change-steps-that-outlive-a-disconnect.md) | Own e-mail change steps that outlive a disconnect | Accepted | Amends ADR 0057 §1 and §2: a started database step of an own e-mail address change runs to its end after a disconnect too, with the same `503 server_busy` (D203). |
| [0061](adr/0061-a-different-password-in-a-forced-password-change.md) | A different password in a forced password change | Accepted | Amends ADR 0006 §6: a forced password change refuses the current password again, with `422 password.unchanged` (D206); a session opened before a temporary password expired may still finish the change (D207). |
| [0062](adr/0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) | Credentials only for accounts with no more rights than the issuer | Amended | Amends ADR 0006 §5 and ADR 0007 §6: no credential for one's own account (D215), and one for another account only when the issuer holds its every permission, with `403 user.more_rights` (D216). |
| [0063](adr/0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md) | A post's publishing switches kept when a version is restored | Amended | Amends ADR 0011 §4 for posts: restoring an old version of a post loads every field but `published` and `featured`, which stay as they are (D209); ADR 0073, ADR 0092 and ADR 0097 extend it to pages, partner banners, Diáktoll issues and notices. |
| [0064](adr/0064-saves-refused-when-the-record-changed-meanwhile.md) | Saves refused when the record changed meanwhile | Accepted | Generalises ADR 0018 §4.4 to every admin update and amends ADR 0021 §4: every update, image upload and single state step states the version (`updated_at`) that it is based on, and a save over a newer one is refused with `409 record_changed` unless it says `overwrite`; the admin keeps what was typed and offers „Újabb változat betöltése” and „Mentés így is” (D211). |
| [0065](adr/0065-own-account-password-check-steps-that-outlive-a-disconnect.md) | Own account password check steps that outlive a disconnect | Amended | Amends ADR 0057 §1 and §2: a started database step of every check of the current password on the own account page, turning two-factor sign-in off included, runs to its end after a disconnect, with the same `503 server_busy` (D217). |
| [0066](adr/0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md) | Reset link steps that outlive a disconnect and end the address lock | Amended | Amends ADR 0057 §1 and §2, as ADR 0060 and ADR 0065 gave them: the database steps of the use of a reset link run on after a disconnect, and answer `503 server_busy` without a connection in time (D219); amends ADR 0023 §3: the use ends the lock on its account's e-mail address (D221); a refused link writes no activity entry (D220). |
| [0067](adr/0067-two-factor-sign-in-code-steps-that-outlive-a-disconnect.md) | Two-factor sign-in code steps that outlive a disconnect | Amended | Amends ADR 0057 §1 and §2, as ADR 0060, ADR 0065 and ADR 0066 gave them: a started database step of the sign-in's code step runs to its end after a disconnect, with the same `503 server_busy` (D229). |
| [0068](adr/0068-a-draft-s-new-preview-link-not-a-content-update.md) | A draft's new preview link, not a content update | Accepted | Amends ADR 0011 §2 and §4: replacing a draft's preview link keeps the post's `updated_at` and `updated_by` and writes no revision, so it makes no open post form stale (D224). |
| [0069](adr/0069-the-current-password-to-turn-two-factor-sign-in-on.md) | The current password to turn two-factor sign-in on | Accepted | Amends ADR 0006 §6 and ADR 0065 §1: turning two-factor sign-in on takes the current password with the first code, checked through the sign-in throttle as a turn-off's is (D228); a wrong first code stays uncounted, as built (D227). |
| [0070](adr/0070-temporary-passwords-checked-at-sign-in-and-ending-the-lock.md) | Temporary passwords checked at sign-in and ending the lock | Accepted | Amends ADR 0062 §2, ADR 0006 §5 and §7 and ADR 0066 §3: the account stores who issued its temporary password, and every sign-in with it asks the issue's rule again, refusing it like a wrong password when the issuer could not issue it now (D231); issuing one ends the lock on the account's e-mail address (D232). |
| [0071](adr/0071-sign-in-locks-cleared-only-for-others-with-no-more-rights.md) | Sign-in locks cleared only for others with no more rights | Accepted | Amends ADR 0007 §6 and ADR 0006 §5: nobody clears their own sign-in lock, an admin included (D234), and an account manager clears only the lock of an account with no more rights than their own, with the comparison of ADR 0062 (D235). |
| [0072](adr/0072-a-script-s-sign-in-code-check-that-outlives-a-disconnect.md) | A script's sign-in code check that outlives a disconnect | Accepted | Amends ADR 0057 §1 and ADR 0067 §1: the check of the TOTP code that a script sends with its password runs inside the step that records its sign-in, which runs to its end after a disconnect, so a right code still signs in and a wrong one that was checked is still counted; it adds no step (D239). |
| [0073](adr/0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md) | A page's publishing switch kept when a version is restored | Amended | Amends ADR 0063 §2 and ADR 0011 §4 for pages: restoring an old version of a page loads every field but `published`, which stays as it is, as for posts (D223). |
| [0074](adr/0074-the-database-steps-of-a-sign-in-with-a-recovery-code.md) | The database steps of a sign-in with a recovery code | Accepted | Amends ADR 0067 §1 and its positive consequence: at the code step, a recovery code's throttle check also reads the unused codes, the comparison runs between the database steps in one hashing permit at the cost of ten verifications, with its own `503 server_busy`, and a code is spent, or counted as a failed sign-in, only once the locked row shows that the sign-in can still complete (D242, D243). |
| [0075](adr/0075-loco-s-job-queue-table-set-up-after-the-migrations.md) | Loco's job queue table set up after the migrations | Amended | Amends ADR 0016 §3: `db migrate` sets up `pg_loco_queue` with Loco's own set-up after the migrations, as a start does, so a recreated and migrated database has the table before any start. |
| [0076](adr/0076-a-bounded-lock-wait-for-the-job-queue-s-set-up-after-the-mig.md) | A bounded lock wait for the job queue's set-up after the migrations | Accepted | Amends ADR 0075 §2 and §3: the set-up of `pg_loco_queue` after `db migrate` waits at most 2 s for its locks and then gives up with a clear error, so the readers of the table, readiness checks included, never wait behind it for longer. |
| [0077](adr/0077-a-copied-page-s-address-and-the-menu-s-link-rules.md) | A copied page's address and the menu's link rules | Accepted | Amends ADR 0018 §2.1, §2.4 and §3.2: a copied page's slug keeps its source's as stored and drops only the hyphens at its end before the number (D244), and three readings of the menu's link rules stay as built: `/\` and control characters refused in an internal link, only the plain `http://` or `https://` form of an external link, and a mismatched save refused on its field (D245). |
| [0078](adr/0078-two-factor-sign-in-reset-only-for-others-with-no-more-rights.md) | Two-factor sign-in reset only for others with no more rights | Accepted | Amends ADR 0006 §6 and ADR 0007 §6: an account manager resets only another account's two-factor sign-in (D247), an admin's only as an admin, and only for an account with no more rights, with the comparison of ADR 0062 (D246); `totp_enabled` is shown to the users' readers (D248); an unfinished set-up counts as off (D249); a deactivated account can be reset (D250). |
| [0079](adr/0079-a-bounded-lock-wait-for-the-migrations-of-db-migrate.md) | A bounded lock wait for the migrations of `db migrate` | Accepted | Every migration that `db migrate` applies waits at most 2 s for each lock and then gives up, rolled back, with an error that names it, its lock and its table, so a table's writers wait behind a migration's lock request for at most that long; the bound is a key of its own beside ADR 0076's (D263). |
| [0080](adr/0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) | A menu move locked to its own list, not a content update | Amended | Amends ADR 0018 §3.3 and ADR 0011 §2 and §4: a move of a menu item among its siblings locks only the live items of its own list, `FOR NO KEY UPDATE`, under `READ COMMITTED` (D261), and writes one `reorder` entry, no revision, and leaves `updated_at`, `updated_by` and the version alone (D262). |
| [0081](adr/0081-what-an-anonymised-account-keeps.md) | What an anonymised account keeps | Accepted | Amends ADR 0011 §6 and §8: an account's permanent delete leaves the sign-in throttle's counters to their daily purge (D253) and the issuer of the credentials that it issued for others (D254); its row keeps `pid`, `token_version`, `last_login_at` and the created and updated columns (D255); the client address goes from the entries whose actor it is and from its failed sign-ins and locks, not from those that others wrote about it (D256); the notice after it is the shared one (D257). |
| [0082](adr/0082-the-partner-banners-order-kept-dense-not-a-content-update.md) | The partner banners' order kept dense, not a content update | Accepted | Reads ADR 0080 for the partner banners and amends ADR 0011 §2 and §4 for them, and ADR 0019 §5 for the rules of their `position`: dense places `0..n-1`, a create and a restore last, a delete closing its gap, and a move under row locks of every live banner that writes one `reorder` entry, no revision, and leaves `updated_at`, `updated_by` and the version alone (D269). |
| [0090](adr/0090-a-menu-move-to-another-parent-under-a-table-lock-not-a-conte.md) | A menu move to another parent under a table lock, not a content update | Amended | Amends ADR 0018 §3.3, ADR 0011 §2, §4 and §5, and ADR 0080 §1: a move of a menu item to another parent takes `LOCK TABLE menu_items IN EXCLUSIVE MODE` under `READ COMMITTED` before it reads the menu, and writes one `reorder` entry, no revision, and leaves `updated_at`, `updated_by` and the version alone; the entry's details name the old and the new parent (D277); a „Fel” or „Le” whose item such a move took meanwhile goes where it names (D278). |
| [0092](adr/0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) | Banners' and Diáktoll issues' public switches kept on restore | Amended | Extends ADR 0063 and ADR 0073 and amends ADR 0073 §2 and ADR 0011 §4 for partner banners and Diáktoll issues: restoring an old version loads every field but the public switch, `visible` or `published`, which stays as it is, as for posts and pages (D270). |
| [0093](adr/0093-at-most-256-attributes-on-one-tag-of-a-rich-text-body.md) | At most 256 attributes on one tag of a rich-text body | Accepted | Amends ADR 0013 §5: a tag of a post or page body carries at most 256 attributes, and so do all its `<html>` start tags together (§6), checked by a linear scan of backend3's own before any parser reads the body, and refused with the existing `content_too_large` (D181, D283). |
| [0094](adr/0094-refused-rich-text-bodies-the-envelope-with-every-finding.md) | Refused rich-text bodies: the envelope with every finding | Accepted | Amends ADR 0021 §4: a refused post or page body answers the error envelope with its first finding and every finding in `problems`, at most 100 (D117). |
| [0097](adr/0097-a-notice-s-end-of-visibility-kept-when-a-version-is-restored.md) | A notice's end of visibility kept when a version is restored | Accepted | Extends ADR 0092 to the home-page notices and amends ADR 0092 §2 and ADR 0011 §4 for them: restoring an old version loads every field but the end of the visibility, `visible_until`, which stays as it is (D280). Also amends ADR 0010's "Wire formats" table and the row of ADR 0005 §3 that restates it (D279, D286): the admin API carries that end as an event's times, as a Budapest wall time that the server converts. |
| [0098](adr/0098-a-menu-move-s-parents-shown-in-the-activity-log-and-history.md) | A menu move's parents shown in the activity log and history | Accepted | Amends ADR 0011 §8 and ADR 0090's consequences: the activity log and a menu item's history show where a move to another parent took the item, „Áthelyezve: Rólunk → felső szint”, each parent by its current name, its last name once in the trash or purged, or its id (D285). |
| [0099](adr/0099-the-menu-item-trash-keeps-each-list-dense-not-a-content-upda.md) | The menu item trash keeps each list dense, not a content update | Accepted | Amends ADR 0011 §2, §3 and §4 and the Trash and Restore rows of ADR 0018 §3.3, and marks done the depth check on a restore of ADR 0090's follow-up work: a delete of a menu item closes its gap, and the items that it moves up get no entry, no revision and no change of `updated_at`, `updated_by` or version (D300); a restore is also refused while its parent has moved under another item or its page is in the trash; every step of the trash runs at `READ COMMITTED` behind `LOCK TABLE menu_items IN EXCLUSIVE MODE`. |
| [0108](adr/0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md) | Sanitised copies of unverified rich-text bodies cached in memory | Accepted | Records the maintainer's answers to Q1 to Q6, each the recommended option (D320 to D325). The first use of Loco's cache (ADR 0016 §2): the read path keeps the sanitised copy of a body whose tag does not verify for 60 seconds, by the body's SHA-256 and the policy, only at most 32 KiB, with the same answers under the `Null` cache (Q1); a busy read answers `503 server_busy`, as reads share the writes' permits (Q2); a post's body for the editor comes from its own admin route (Q3); the once-log's bound (Q4) and what the read metric counts (Q5); a refused body's reason, `refusal` (`ContentRefusal`), beside the empty body of the edit read, which the body editor warns of and asks about before a save replaces it (Q6). |
| [0109](adr/0109-a-file-replaced-by-an-upload-goes-to-the-media-trash.md) | A file replaced by an upload goes to the media trash | Accepted | Amends ADR 0015 §5 and §6: the file that „Csere” replaces goes to the media trash with its `media_delete` entry in the upload's transaction, and can be restored from there (D191). |
| [0110](adr/0110-deleting-several-media-library-entries-at-once.md) | Deleting several media library entries at once | Accepted | Amends ADR 0056 §4: the media library's files and folders are deleted together too, with tick boxes, one question, one „Visszavonás” and a result per entry (D202). |
| [0111](adr/0111-the-media-trash-as-built-folders-whole-the-log-as-its-state.md) | The media trash as built: folders whole, the log as its state | Accepted | Amends ADR 0015 §5: the media trash as built, which the maintainer confirmed (Q1 to Q6, D328 to D334): a delete moves a file or a whole folder into `media.trash_dir` with one rename, the activity log is the trash's state with a random trash id per item, the undo and the checks of each step know its item by the entry that the step holds open, a restore never replaces an entry or creates a folder, and a purge removes only the item and checks no reference of a post or a page; the delete and the purge of a file that a Diáktoll issue or a partner banner names are refused as its rename and move are, the purge only while the library has no other file at the path (D332, D365), and the 30-day purge keeps such an item until no record needs it (D367). |
| [0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) | Hub monitoring of the edge: scrapes through its API server, probes and alerts | Accepted | Amends ADR 0023 §9, ADR 0003 §4 and §6, and ADR 0013's follow-up 6: the hub's monitoring for user-defined projects scrapes the edge's three metrics ports through the edge API server's service proxy with a token whose grant names only those ports, adding nothing on the edge and routing nothing, and leaves backend2's endpoint out (D347, D348); a blackbox exporter on the hub probes the public URLs; starting alerts on server errors, read latency, the job queue, the sign-in families, any increase of the two rich-text read families and a full uploads or database volume (D350), sent through the platform Alertmanager to one receiver, the webhook of a Discord channel of its own (D349, D351; research: DECISIONS R84); all of it is a precondition of the go decision (D346; cutover.md P18, G14). |
| [0113](adr/0113-a-staging-seed-task-with-four-guards-against-production.md) | A staging seed task, with four guards against production | Accepted | Amends ADR 0040 and ADR 0014: the `staging_seed` task fills an empty staging database with invented content after the go-live step, in one transaction and without an account; the switch, the configured addresses, the empty tables and the operator's confirmation each refuse alone (D363). |
| [0114](adr/0114-two-lists-of-the-posts-bodies-on-the-sign-off-sheet.md) | Two lists of the posts' bodies on the sign-off sheet | Amended | Amends ADR 0047 §3: after the defects, the editors' sign-off sheet lists the posts whose body still names the dead host, with the number of occurrences, and those with images without alternative text, with the images' places, by post id, public path and numbers only (D370). |
| [0118](adr/0118-event-times-compared-on-production-after-go-live.md) | Event times compared on production after go-live | Accepted | Amends ADR 0041 §3 and, with it, ADR 0010: after go-live a chrono-tz update is checked against the stored events on production, just before and right after the deploy, instead of on staging before the merge. |
| [0120](adr/0120-the-preview-of-a-body-as-built-dompurify-stylesheet-links.md) | The preview of a body as built: DOMPurify, stylesheet, links | Accepted | Amends ADR 0013 §9: the preview's DOMPurify is pinned at the admin's own version (D372), its frame has website_frontend2's own compiled stylesheet and not `vfg-content.css` (D373), and its links have no address, so that no kind of click opens one (D374). |
| [0123](adr/0123-a-skipped-comparison-of-import-reports-fails.md) | A skipped comparison of import reports fails | Accepted | Amends ADR 0016 §4 for `compare_import_reports` alone: a run that finds its lock held says so and fails, so that the exit code 0 means two equal reports and nothing else (D385). |
| [0129](adr/0129-an-old-picture-needs-its-alt-text-once-the-body-is-changed.md) | An old picture needs its alt text once the body is changed | Accepted | Amends ADR 0013 §2: an imported picture without an alt text holds back only a save that changes the body; the badge shows in every case (D395). |
| [0130](adr/0130-a-share-of-the-database-pool-for-the-public-searches.md) | A share of the database pool for the public searches | Accepted | The public searches use the database pool under one or two places of their own, beside those of the sign-ins, so that the other requests find a connection; one that gets none in time answers `503 server_busy` (D387). Amends ADR 0016 §3: a started search runs to its end after a disconnect (D397). |
| [0133](adr/0133-a-new-second-factor-key-means-enrolling-again.md) | A new second factor key means enrolling again | Accepted | Amends ADR 0006 §6: when the key that encrypts the TOTP secrets is replaced, no task re-encrypts them; everybody with two-factor sign-in on signs in with a recovery code or after a reset, and enrols again (D383). |
| [0134](adr/0134-the-cut-over-s-rotation-and-the-freeze-after-a-leak.md) | The cut-over's rotation, and the freeze after a leak | Accepted | Amends ADR 0003 §7 and §9 and ADR 0023 §11: nine credentials are replaced, the maintainer enters the values, MySQL is not restarted, and a leaked MySQL password may lift the freeze for less than a second (D378 to D382). |
| [0136](adr/0136-no-sitemap-before-the-import-of-the-posts-and-pages.md) | No sitemap before the import of the posts and pages | Accepted | Amends ADR 0019 §4: the sitemap's worker writes nothing until the import has written the posts and the pages, except in the local environments (D54). |
| [0137](adr/0137-ammonia-updates-by-comparison-until-the-corpus-job-exists.md) | Ammonia updates by comparison until the corpus job exists | Amended | Amends ADR 0013's Consequences: until the corpus job exists, an ammonia update may merge when its change was read in full and a comparison of the old and the new version shows no difference at all; one byte of difference means that the maintainer decides (D396). |
| [0138](adr/0138-the-pages-on-the-two-lists-of-the-sign-off-sheet.md) | The pages on the two lists of the sign-off sheet | Accepted | Amends ADR 0114 §1 and §2: each of the two lists gets a second table, for the pages, by the rule for the posts, with the page's id, its path `/information/<slug>` and numbers only (D400). |
| [0139](adr/0139-a-broken-menu-item-listed-in-a-dry-run-of-the-import.md) | A broken menu item listed in a dry run of the import | Accepted | Amends ADR 0018 §3.6 for a dry run only: a menu item whose parent or page does not exist, or a page item with a link, is listed and left out with the items under it, and the run goes on and fails at its end; `apply` still stops before its first table, and a third level or two items with the same place number stop both (D402, D403). Amends ADR 0047 §3 for D9: the sign-off sheet leaves a refused menu item out of the order to sign. |
| [0140](adr/0140-the-name-of-the-second-site-in-the-preview.md) | The name of the second site in the preview | Accepted | Amends ADR 0013 §9: the preview's second option is called „Jelenlegi honlap”, not „Élő oldal (Angular)” (D427). |
| [0141](adr/0141-what-people-search-for-kept-out-of-the-log.md) | What people search for, kept out of the log | Accepted | Amends ADR 0023 §9, "Logs": what a person types into a search box, public or in the admin, reaches no log; the whole query of the public search, of every `/api/admin` route and of the admin UI's addresses is hidden there, and the path stays (D418). Amends ADR 0023 §6: `/admin` is served with `Referrer-Policy: strict-origin`; the media server's access log has no referrer. |
| [0142](adr/0142-the-release-1-seed-as-the-last-step-of-the-import.md) | The release-1 seed as the last step of the import | Accepted | The task `seed_release1` writes the release-1 seed of ADR 0019 §5 once, only after the import has written every one of its tables, and never over anybody's work; its rows are the importer's, its pictures the reviewed files byte for byte, and its report a file of its own. |
| [0143](adr/0143-a-skipped-smoke-run-fails.md) | A skipped smoke run fails | Accepted | Amends ADR 0016 §4 for `smoke_public_api` too: a run that finds its lock held says so and fails, so that the exit code 0 means that every check passed and nothing else (D428). |
| [0144](adr/0144-when-the-rule-for-ammonia-updates-ends.md) | When the rule for ammonia updates ends | Accepted | Amends ADR 0137: its rule ends when the editor's check and a dry run of `content_normalize` have both passed on staging once; from then on an ammonia update needs both (D435). |
| [0145](adr/0145-a-small-image-for-the-editor-s-check.md) | A small image for the editor's check | Accepted | Amends ADR 0022, ADR 0012 §4 and ADR 0038 §1: the build of the backend3 image also makes a small image with Node.js and the program of editor.md §13.4, after it and for the same commit, under the tag `editor-check-<commit>`, with the licence texts of the packages inside (D434). |
| [0148](adr/0148-the-inner-link-kept-and-words-kept-apart-in-imported-texts.md) | The inner link kept, and words kept apart, in imported texts | Accepted | Amends ADR 0037 §2 and ADR 0013 §5 for imported bodies only: the inner of two nested links, and of a `sub` in a `sup`, is kept, while a save keeps the outer one as before; a space takes the place of a removed element that alone parted two words (D408, D409). |

## Specs

| Spec | Covers |
|---|---|
| [public-api.md](public-api.md) | Every `/api/v1` endpoint: parameters, response shapes, errors, paging, caching headers, CORS, and the intended changes from backend2. |
| [openapi-spike.md](openapi-spike.md) | How the OpenAPI document is built from the DTOs, the spike's evidence for the pass criteria P1-P5, the build-cost measurements, and the rules every public DTO and operation follows. |
| [parity.md](parity.md) | Every backend1 feature as a parity ID, its target behaviour, and the documented exceptions. Progress is tracked as one GitHub issue per ID. |
| [data-migration.md](data-migration.md) | Table and column mapping, the HTML normalisation rules, the defect resolution list, verification of an import. |
| [editor.md](editor.md) | content-v1 (elements, attributes, CSS and URL rules), the TipTap schema, the paste filter, the serialiser, the sanitiser, the integrity rule, the editor image upload and `/storage` headers, the editor stylesheet and preview, and the test plan. |
| [cutover.md](cutover.md) | Preconditions, rehearsals, the timed flip, go/no-go, rollback and the parallel run. |

## Open questions

These facts were not known when the design was written (research: SYNTHESIS §8, QUESTIONS 4, DECISIONS 15). Most items only change a setting or pick between two branches that an ADR already names. The utoipa spike of ADR 0005 §5 has passed ([openapi-spike.md](openapi-spike.md)), so ADR 0005's failure path, a Proposed ADR and a choice between its two candidates, is not needed.

| Unknown | Why it matters | How it is settled | ADR |
|---|---|---|---|
| The edge node's MicroShift version, CPU, memory and free storage | Sizes the PostgreSQL PVC and memory limits, and selects the documentation version for router settings. | Settled for the version, CPU and memory by the PostgreSQL deployment PR (`Verseghy/website_k8s#58`, merged 2026-10-25): the hub's ACM reported the edge node as MicroShift 4.20 (Kubernetes 1.33) with 4 CPUs and 7,670,892 KiB (about 7.3 GiB) of memory, so the MicroShift 4.20 documentation applies. That PR sizes the PostgreSQL PVC at 2Gi and its container at 64Mi requested and 256Mi limit (website_k8s@f0286dc:verseghy-website/postgres/). Free storage is still open: the free space in the node's volume group was not read, and that PR only asked the maintainer to check for at least 2 GiB (`sudo vgs`) before merging. The next platform PR that needs storage reads the free space on the node first, with read-only commands, and a later platform PR that depends on the version reads the version again first. | [0002](adr/0002-postgresql-as-the-database.md), [0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |
| Whether two pods can mount the uploads volume at once | Chooses the separate media server or the backend3 `ServeDir` fallback. | Settled: the separate media server (ADR 0015 follow-up 2; research: DECISIONS R9, D43). The co-mount test on a throwaway PVC, never the production claim, ran on 2026-11-01, and the maintainer accepted its result on 2026-11-15 (research: DECISIONS R33). | [0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) |
| Which PostgreSQL image runs under the `restricted-v2` SCC, and whether it has `unaccent` and ICU `hu` | Image choice, and the search and ordering design. | Settled: the PostgreSQL deployment PR (`Verseghy/website_k8s#58`, website_k8s@f0286dc:verseghy-website/postgres/) runs the official `docker.io/library/postgres` image, PostgreSQL 18 (18.6 at that commit), under `restricted-v2` with an arbitrary UID. In a local run with that SCC's constraints, the image created `unaccent` and `hu_icu` as the database owner, which is not a superuser, and passed the database checks behind [ADR 0020](adr/0020-search-and-hungarian-ordering.md): accent folding, the Hungarian order of the probe words and of the colleague list (one leading `Dr. ` ignored), and literal matching of `%`, `_` and `\`, including the six code points `unaccent` folds to them. `compose.yaml`, which CI starts, runs the same image family and major and initialises it with production's locale, the builtin `C.UTF-8` (research: DECISIONS R13); CI's `Test` job checks `template1`'s locale. A local container keeps the environment it was created with: `podman-compose up -d postgres` recreates one created from an older `compose.yaml` because the service changed (`--force-recreate` forces it), while `podman start` and `podman-compose restart` reuse it with its old locale. | [0002](adr/0002-postgresql-as-the-database.md), [0020](adr/0020-search-and-hungarian-ordering.md) |
| Whether utoipa 6 works with Loco's routing | How the OpenAPI document is generated. | Settled: the one-day spike passed all five criteria of ADR 0005 §5 ([openapi-spike.md](openapi-spike.md)), so neither fallback, a hand-maintained OpenAPI 3.1 document (research: QUESTIONS 4 B) or utoipa-axum's `OpenApiRouter`, is needed. | [0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) |
| Whether the Angular SSR pod reaches the backend3 host | The public site renders on the server through `/api/v1`. | A request from the frontend pod to `/_ping` once the Route exists. | [0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md) |
| The real cold build time on the hub | PipelineRun timeouts. A projection put a Loco build at 51-77 min at the current 1 CPU / 2Gi step default, which ADR 0022 raises to about 4 CPU / 6Gi (research: SYNTHESIS §1.8.3). | Settled: a cold `master` build at 4 CPU / 6Gi takes about 10 to 17 minutes. The first successful BuildRun took 10m52s (#196), and the 121 successful PAC runs of `master` from d7ee31ec (2026-12-09) to 30232f80 (2026-12-21) took 10m39s to 16m35s each, median 14m01s, without the time they waited in PAC's queue. From that median the four timeouts follow ADR 0022's shrink rule: 30m0s, 40m, 45m0s and 1h0m0s, the last of them 1h30m0s since the editor check's build runs after it (ADR 0145); the header of `.tekton/push.yaml` records the measurement. | [0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md) |
| Whether quality 85 with 4:2:0 chroma is enough for detailed photographs | ADR 0015 §7 calls quality 85 visually lossless and asks for SSIM ≥ 0.98. 10 of 20 measured photographs and the corpus's quality-95 camera original stay below it at quality 85, and the re-encode halves the chroma resolution of a 4:4:4 original, which a luma SSIM does not see ([image-encoders.md](image-encoders.md)). | Settled: quality 85 stays, and a re-encode below a luma SSIM of 0.98 keeps the stripped original instead; 4:2:0 stays, within the tested chroma bound (research: DECISIONS R15, D73 and D77). | [0033](adr/0033-image-optimisation-ssim-floor-reference-parsing-cpu-limits-a.md) |
| Whether RGB, CMYK and YCCK JPEGs are re-encoded | ADR 0015 §7 re-encodes every JPEG; the optimiser decodes these rare, mostly print-workflow images as the check and keeps their stripped original ([image-encoders.md](image-encoders.md)). | Settled: they keep their stripped original (research: DECISIONS R15, D77). | [0033](adr/0033-image-optimisation-ssim-floor-reference-parsing-cpu-limits-a.md) |
| The pixel count above which a PNG upload is optimised with oxipng's cheaper preset | Keeps a PNG at the pixel budget inside the 120 s `/api/admin` timeout on the node's own cores; the slices measured on another machine. | k8s-backend3-deploy measures the presets on the production node and sets the threshold through `PNG_PRESET_THRESHOLD_PIXELS` (research: DECISIONS R15, D82). Until then `settings.image_optimisation.png` holds a default derived from the slices' measurements: preset 2 up to 6 megapixels, preset 0 above ([image-encoders.md](image-encoders.md)). | [0033](adr/0033-image-optimisation-ssim-floor-reference-parsing-cpu-limits-a.md) |
| HAProxy rate-limit and timeout annotations | Router-level limits and large uploads. | Check them against the MicroShift documentation for the node's confirmed version. | [0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) |
| How the hub's monitoring reaches `/metrics` on the edge node | Monitoring without a stack on the edge. | Settled by ADR 0112, accepted on 2026-12-21: a scrape through the edge API server's service proxy with a token whose grant names only the three metrics ports (research: DECISIONS R74 (D347)). A website_k8s PR builds it, and all of the monitoring, with a working alert receiver, is a precondition of the go decision ([cutover.md](cutover.md) P18, G14; research: DECISIONS R74 (D346)). The receiver is the webhook of a Discord channel of its own (research: DECISIONS R75 (D351), R84). | [0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md), [0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) |
| How Windows desktop Word and Excel put content on the clipboard at the school | Freezes the paste filter: Excel's border weights, the General-alignment rule and the hidden-row format. | Staff run the editor's clipboard recorder on the school's Windows machines in Chrome, Edge and Firefox before the paste filter is frozen ([editor.md](editor.md) §13.2, §16). | [0013](adr/0013-rich-text-editor-and-html-sanitiser.md) |

## Glossary

| Term | Meaning |
|---|---|
| backend1 | `Verseghy/website_backend`: the Laravel 7 + Backpack 4.1 admin. |
| backend2 | `Verseghy/website_backend2`: the Rust GraphQL public read API. |
| backend3 | This repository: the Loco application that replaces both. |
| Edge node | The single-node MicroShift cluster that runs production. |
| Hub | The LAN-only cluster that builds, promotes, monitors and hosts staging. |
| The flip | The one evening window in which data, public API and admin move to backend3. |
| Parallel run | The period after the flip in which backend1 and MySQL stay up read-only as a reference view, and backend2 and its Redis keep running on the frozen data, until the maintainer decommissions all four. |
| Parity ID | A stable identifier for one backend1 feature, tracked as one GitHub issue. |
| Slice | One PR that delivers one entity or feature end to end: migration, model, API, admin screen, tests. [ADR 0025](adr/0025-delivery-exceptions-for-the-backend3-slice-plan.md) names the slice classes that carry part of a feature, within one entity. About 500 hand-written lines is guidance, not a limit: a slice goes in as one PR as built, and is split for size only when a human reviewer asks ([ADR 0031](adr/0031-slice-size-as-guidance-slices-shipped-as-built.md)). |
