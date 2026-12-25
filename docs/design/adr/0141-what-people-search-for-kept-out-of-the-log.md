# 0141. What people search for, kept out of the log

- Status: Accepted (2026-12-25)
- Decision questions: none: records the maintainer's answer of 2026-12-25 to item D418 of the third decision register (research: DECISIONS R90 (D418)): "Hide them too". It amends [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9, "Logs", and the `Referrer-Policy` row of its §6.

## Context

| Fact | Source |
|---|---|
| "Request bodies, cookies, tokens and connection strings are never logged." The sentence names no search, and a search is in no body: it is part of the address. | [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9 |
| Loco's `logger` opens a span around each request that holds the whole address, and the JSON format writes that span on every line inside it. At the `info` level of production those are the warnings, the errors and the framework's line about every answer of 500 or above. | loco-rs 1.4.0 `src/controller/middleware/logger.rs`; `src/controllers/logger.rs` |
| Two queries are kept from that span: one with a draft's preview token, and that of the public search, which is hidden whole. | [public-api.md](../public-api.md) §7.2, §7.3 |
| The lists of the admin and the dish picker take what an editor searches for as the parameter `q`. It can be a person's name. | [ADR 0020](0020-search-and-hungarian-ordering.md) §3; `src/domain/list_query.rs`, `src/domain/dish_picker.rs` |
| The admin keeps the state of a list, its search included, in the address of the list's screen (`/admin/authors?filter=...`). A browser asks the server for that address on a reload or from a bookmark. | ra-core; `admin/src/router.tsx` |
| The media library names a folder or a file, whose name somebody typed, in the parameter `path`. | [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5 |
| A browser names the page that a request comes from in the header `Referer`. With the policy `strict-origin-when-cross-origin`, a request to the page's own host carries the page's whole address, the query included; a request to another host carries the scheme and the host only. | W3C Referrer Policy |
| The media server serves `/storage` on the backend3 host, where the admin's lists show its images, and on the public site's host, whose search page has the words in its path (`/search/term/:term`). | [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §2; [public-api.md](../public-api.md) §7.2 |
| nginx's predefined access-log format has the referrer. Its error log adds the referrer to every line about a request, and no directive changes that. | nginx 1.26 `ngx_http_log_module`, `ngx_http_request.c` |

The maintainer was asked "Should what an editor types into the search box of an admin list also stay out of the server's log?" and answered "Hide them too" on 2026-12-25. The register gave the consequence of that option: "When an admin list fails, the log still shows which list, when and with which error, but not the words that were searched."

## Decision

1. **The rule.** What a person types into a search box, public or in the admin, reaches no log. It holds for the servers whose configuration this repository has: backend3 (points 2 to 6) and the media server (points 6 and 7). Consequences names the one line that no setting covers, nginx's own error line.
2. **The whole query is hidden, not the value of `q`.** The span shows the path with `redacted` in the place of the query (`/api/admin/authors?redacted`) for
   - the public search, as before;
   - every route under `/api/admin`, whether it is a list or not, and whatever its method;
   - every address of the admin UI under `/admin`.
3. **The route decides, not the parameter.** The request is recognised by the route that the router matched. So no spelling of the parameter or of the path brings the words back, and a new list is covered on the day it is added.
4. **An address that no route answers** (`404`) keeps its query in the span. No search box sends a request there, and such an answer logs its lines below the level of production only. An answer to a method that the route does not take (`405`) comes from the route, and its query is hidden.
5. **No other line of backend3 repeats the words.** The request log names the route's template, a database failure is logged by its kind and its names (ADR 0023 §9), and a search term reaches PostgreSQL as a bound value. Code that logs a refusal or a warning about a list names the list, a row's id or the parameter, never the value.
6. **A page of the admin sends no address.** Every `/admin` answer has `Referrer-Policy: strict-origin`, so a browser puts the scheme and the host into `Referer`, and never the address of a list. Other hosts get what they got before, and a write still carries its `Origin`. The policy is never `no-referrer`, which would make that `Origin` `null` ([ADR 0044](0044-cookie-authenticated-admin-writes-need-the-admin-origin.md)).
7. **The media server's access log has no referrer.** A line of `deploy/media/nginx.conf` holds the router's address, the client chain, the time, the request, the answer, the duration and the user agent. So it names no page of the public site either, whose address can hold a search or a draft's preview token.

### What this amends

| Amended text of ADR 0023 | Change |
|---|---|
| §9, "Logs": "Request bodies, cookies, tokens and connection strings are never logged." | Holds, and so does point 1 beside it. |
| §6, the headers on `/admin` responses: `Referrer-Policy`, `strict-origin-when-cross-origin` | `strict-origin` (point 6). The value for every other answer stays. |

The media contract of ADR 0015 §1 says where the media server's logs go and not what a line holds, so point 7 amends nothing in it. ADR 0044 names the admin's referrer policy as a fact and asks for one under which a write carries its origin. `strict-origin` is one.

[ADR 0130](0130-a-share-of-the-database-pool-for-the-public-searches.md) §5 describes the address of a refused public search in the log. It decided nothing about it, and point 1 holds there too.

## Consequences

- Positive: one rule for every search, and nobody has to remember it when a list is added.
- Negative: a fault that only one search causes must be found with the editor's help. The log says which list failed, when and with which error, and the editor says what was searched for.
- Negative: the same holds for a fault that only one page, sort or filter of a list causes, because the whole query is hidden. A warning about a stored row names the row's id, and the address of a record holds its id in the path, so both are found without the query.
- Negative: the media server's log no longer says which page asked for a missing file, nor which other site shows one.
- Negative: nginx names the referrer in an error line itself, for example when it may not open a file; a missing file writes no such line. For a page of the admin that is the scheme and the host. The policy of the public site's pages is set where that site is served, and this ADR decides nothing about it.
- Neutral: the preview token of a draft is still found by its name, on every path whose query is not hidden whole.
- Follow-up work, in this ADR's PR: the Status line of ADR 0023, both ADR indexes, the security table of the overview, `AGENTS.md` ("The request log"), recipes 10 and 11 of the project skill and `deploy/media/README.md`.
- Follow-up work, after it: a website_k8s copy PR, for human review, with `deploy/media/nginx.conf` at the commit that merges this ADR (`deploy/media/README.md`, "How website_k8s copies the configuration"), as after every change of that file. The image of the media server does not change.
- What must be true in code and tests:
  - no line at any log level holds the words of a search that is answered, refused or fails, in the lists and in the dish picker (`tests/requests/admin_search_log.rs`), as in the public search (`tests/requests/public_search_log.rs`);
  - every route under `/api/admin` of Loco's route table logs its path without the query, checked route by route;
  - the handler still reads the address that was sent (`src/controllers/logger.rs`);
  - every `/admin` answer has the policy `strict-origin` (`tests/requests/security_headers.rs`, `tests/requests/admin_origin.rs`);
  - no directive of `deploy/media/nginx.conf` names the referrer and no access log has nginx's predefined format (`tests/media_contract/nginx/config.rs`), and the running media server writes no page's address into its access log (`tests/media_contract/nginx.rs`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Leave the words in the log | third decision register D418 | Not chosen: "Hide them too". They could help to find a fault that only one search causes, but a name would stand in the log for as long as the log is kept. |
| Replace only the value of `q` and keep the page, the sort and the filters | this ADR | The query would be read and written again for the log, and each spelling that this misses (an encoded name, a `;`, a repeated or misspelt parameter) shows the words. What it saves is seldom needed (Consequences). |
| Keep a fixed set of parameters, such as the page, when their values are plain numbers | this ADR | It leaks nothing, but it is one more list to keep in step with every list's parameters, for the same small gain. |
| Hide the query only on the routes that have a search box | this ADR | A list of routes that somebody has to keep, and the media library's `path` and an admin screen's address would need entries of their own. |
| Take the referrer out of the media server's access log and leave the admin's policy | this ADR | nginx's error lines have the referrer whatever the access log has, and the policy also covers any other server on the admin's host. |
| Change the admin's policy and leave the media server's access log | this ADR | The pages of the public site are on the media server's host too, and their policy is not set here. |
| Log only the scheme and the host of the referrer in the media server | this ADR | It would show which site uses a file. That is seldom asked, and it needs a pattern that takes a referrer apart, where leaving it out cannot leak. |
| `Referrer-Policy: no-referrer` on `/admin` | ADR 0044 | Every write of the admin would be refused. |

## References

- research: DECISIONS R90 (D418), the answer of 2026-12-25; research: third decision register D418 (the question, its context and the options)
- W3C Referrer Policy (`strict-origin`, `strict-origin-when-cross-origin`); WHATWG Fetch standard, "append a request `Origin` header"
- Amends: [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9, "Logs", and §6, the `Referrer-Policy` of `/admin`
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §1, §2, §5; [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §4.3 (the dish picker); [ADR 0020](0020-search-and-hungarian-ordering.md) §3; [ADR 0044](0044-cookie-authenticated-admin-writes-need-the-admin-origin.md) (the `Origin` of a write); [ADR 0130](0130-a-share-of-the-database-pool-for-the-public-searches.md) §5; [public-api.md](../public-api.md) §7.2, §7.3
