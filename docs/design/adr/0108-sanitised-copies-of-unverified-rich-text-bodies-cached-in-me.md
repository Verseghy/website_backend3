# 0108. Sanitised copies of unverified rich-text bodies cached in memory

- Status: Accepted (2026-12-21; research: DECISIONS R69)
- Decision questions: Q1 to Q6 (end of the Context), on the first use of Loco's cache, which [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §2 allows only with a measurement that shows the need, and on five answers of the read path that [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §6 and [editor.md](../editor.md) §8.2 leave open. The slice that built `serve_content` (parity POS-C10) built it as proposed here while the questions were open. The maintainer answered all six on 2026-12-20, each with the recommended option, as items D320 to D325 of the third decision register (research: DECISIONS R69 (D320 to D325)); each answer stands under its question. It amends nothing: ADR 0013 §6 already names the cache and its key, and this ADR gives the reason, the bounds and the measurement that ADR 0016 §2 asks for. It also records how that slice reads ADR 0013 §6, editor.md §7.5, §8.2 and §12.4 where they ask nothing new (§6).

## Context

| Fact | Source |
|---|---|
| `serve_content` returns the stored bytes only when the tag verifies with a key in the ring and the policy is the current one. "Otherwise it returns `S(content)`, caches that result by `(sha256(content), POLICY_VERSION)` in Loco's in-memory cache (ADR 0016), increments `rich_text_read_resanitized_total{entity}` and logs the row id once." | ADR 0013 §6, editor.md §8.2 |
| "The cache is an optimisation only. Every code path must behave correctly with the `Null` cache, and a test proves it." "Every insert has an expiry. Public content expires within 60 seconds." "Values stay well below 64 KiB serialized." "A cache error is logged and treated as a miss." | ADR 0016 §2 |
| "Release 1 starts with nothing cached. The first use of the cache must come with a measurement that shows the need, such as p95 latency or database load." | ADR 0016 §2 |
| `cache: kind: InMem, max_capacity: 1000` in development, e2e and production; `Null` in test. Loco 1.4.0's `InMem` counts entries, not bytes, evicts the least recently used one when full, and drops an expired entry when it is read. | `config/*.yaml`; loco-rs 1.4.0 `src/cache/drivers/inmem.rs` |
| A write's body is sanitised on Tokio's blocking pool under one of `settings.rich_text.permits` permits (2 in every committed configuration), and a write that gets none within `wait_secs` (5) is refused with `503 server_busy`. | editor.md §7.7 |
| Bodies reach about 150 KB. A body at the limits of the policy can take about 5 seconds in a release build under a 2 CPU limit. | editor.md §5 (R9), §7.4 |
| Every body takes the fallback at once after a lost key, a backup restored into another environment, or a change of `POLICY_VERSION`, until `content_normalize` re-tags the rows; a row changed outside the write service takes it until then too. | editor.md §8.3 |
| When the read-time sanitise is refused, the read serves an empty body, raises the alert metric and logs once per row and process (research: DECISIONS R15 (D97), "Same as §7.5"). | editor.md §7.5 |

**The measurement.** On 2026-12-19, a build that optimises backend3 and the crates that parse, sanitise and hash a body (`opt-level = 3`; the other crates unoptimised), on a shared development machine under load, timed `S` and the work of a cache hit (the key's SHA-256 and the reading of the stored JSON value), 31 runs of each, over canonical bodies made of the editor's golden files repeated to each size (`tests/fixtures/e1/regression-canonical-shapes.html` and `paste-roosterjs-excel-online-text-colour.html`). The timing program, a scratch binary that called `serve::make_copy`, `serve::cache_key` and `serde_json::from_str` with `std::time::Instant`, is not committed:

| Body | `S`, median | A hit, median |
|---|---|---|
| 4 to 7 KB | 2.7 to 4.4 ms | 0.08 to 0.15 ms |
| 10 to 14 KB | 4.8 to 9.8 ms | 0.21 to 0.28 ms |
| 17 to 21 KB | 8.6 to 16.4 ms | 0.39 to 0.46 ms |
| 32 to 35 KB, over the bound | 11.5 to 23.9 ms | not cached |
| 155 to 160 KB, over the bound | 70 to 84 ms | not cached |

A hit costs about a thirtieth of `S` and takes no permit. With the two permits, the sanitiser makes at most about 500 copies a second of a 4 KB body and about 25 of a 150 KB one, and the editors' saves wait for the same permits, at most `wait_secs`, before they answer `503`. Release 1 has no traffic yet on which to measure a p95 latency or the load: the public routes do not exist, so this is the cost of one read, and the follow-up work below asks for the comparison once release 1 runs.

Without a cache, every read of a body that does not verify runs the sanitiser again and takes one of the two permits that the writes use. In the cases of editor.md §8.3, that is every read of every post on the public site, the admin's edit reads and the history's display copies, until an operator has run `content_normalize`. A cache hit takes no permit and costs the SHA-256 of the body and the reading of a JSON string.

The slice that built `serve_content` built it with the cache, as ADR 0013 §6 says, and asked the maintainer:

- **Q1, the cache.** "The read path keeps the sanitised copy of a body that does not verify in Loco's in-memory cache, as ADR 0013 §6 says: under the kind of copy, the policy and the SHA-256 of the stored body, for 60 seconds, and only when the stored value is at most 32 KiB, so the 1,000 entries take at most about 32 MiB. With the `Null` cache it answers the same. Accept this as the first use of the cache, with the measurement above?"
  - Answered on 2026-12-20: "Confirm as built" (research: DECISIONS R69 (D320)).
- **Q2, a busy read.** "A read whose body needs the sanitiser takes one of the two permits that the editors' saves use, so a burst of such reads, for example after a lost key, can make a save wait and answer `503` as well. A read that gets no permit within `wait_secs` answers `503 server_busy` with `Retry-After`, as a write does: never the stored bytes, which did not verify, and never an empty body, which an editor could save over the real one. Keep both?"
  - Answered on 2026-12-20: "Keep as built" (research: DECISIONS R69 (D321)).
- **Q3, the admin's edit read.** "The post's record answer holds no body, so the admin loads the body from its own route, `GET /api/admin/posts/{id}/content`, answering `{content}` with `edit posts`, rather than from a new member of the record answer, which every list row would carry too. Keep it?"
  - Answered on 2026-12-20: "Keep as built" (research: DECISIONS R69 (D322)).
- **Q4, the once-log's bound.** "editor.md §8.2 logs a row once per process. The process remembers at most 16,384 rows and revisions (about 1.6 MB); after that it logs no further one, says so once in a warning, and the metrics go on counting. Keep the bound, rather than forgetting the oldest rows and logging them again?"
  - Answered on 2026-12-20: "Keep as built" (research: DECISIONS R69 (D323)).
- **Q5, what counts.** "Every read of a row that does not verify counts once in `backend3_rich_text_read_resanitized_total`, also when its copy comes from the cache and when the read then answers `503`. A revision's display copy does not count there, since a revision has no tag; only its refusal counts, in `backend3_rich_text_sanitize_failed_total`. Keep it?"
  - Answered on 2026-12-20: "Keep as built" (research: DECISIONS R69 (D324)).
- **Q6, a refused body in the editor.** "D97 has a read serve `""` for a body that the sanitiser refuses. On the admin's edit read, `{"content": ""}` cannot be told from an empty body, so once the body editor exists, a save from it would replace the stored body with nothing (the revision keeps the old one). Should `ContentResponse` also say that the body was refused, with its reason, so that the body editor warns before such a save? As built: it does not; the body editor's slice would add it."
  - Answered on 2026-12-20: "Tell the editor and warn before saving" (research: DECISIONS R69 (D325)), which the body editor's slice built (§5).

Editorial note (2026-12-21, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6): this ADR was written as Proposed (2026-12-19), with Q1 to Q6 open. The maintainer answered all six on 2026-12-20, each with the recommended option (research: DECISIONS R69 (D320 to D325)), and this note records the ADR's acceptance. The answers to Q1 to Q5 confirm what was built and change nothing; the answer to Q6 is the `refusal` member and the body editor's warning of §5. R69's seventh answer, which removes an iframe whose address the sanitiser refused (D326), is a rule of the sanitiser, recorded in ADR 0013 §5 and editor.md §7.5, not of this ADR. Two later sets of answers refine this ADR without changing what it decides:

- **R70 (D327), 2026-12-20.** Asked whether a version of the history whose body the sanitiser refuses should be marked as D325 marks the current body, and what a revert to it should do, the maintainer answered "Mark it and warn before a revert" (research: DECISIONS R70 (D327)). The slice that followed that answer built it: a refused display copy of §1 and §6 carries its reason in the revision's answer too, and §5's editorial note and editor.md §4.5 and §12.4 ("As built") record how.
- **R76 (D352 to D355), 2026-12-21.** The page body reads through the same `ContentServing` as the post body (§3), and the maintainer confirmed four choices of it as built (research: DECISIONS R76 (D352 to D355)): a page's create takes no body, so a new page starts with the empty body and its editor appears after the first save (D352); a page version saved before page versions kept the body reads as the empty body (D353); the copy of a page whose unverified body the sanitiser refuses is refused, rather than made with an empty body (D354); and only `edit pages` reads a page's body through the admin API, not the menu form's `edit menu` (D355).

## Decision

### 1. What is cached (Q1)

- **The value.** The copy that a read makes of a stored body that does not verify: `S(content)` for a row (editor.md §8.2), and for the history's display copy of a revision `S(content)` or, for an `import_original` revision, `S(normalise(raw))` (editor.md §12.4). A refusal is cached too, as its reason, so a body that the sanitiser refuses is not sanitised again on every read either. A body that verifies is never cached: it needs no work.
- **The key.** `rich_text_copy:<kind>:<POLICY_VERSION>:<hex SHA-256 of the stored body>`, the kind being `sanitised` or `normalised` (`domain::rich_text::serve::cache_key`). The value depends on the key alone, because `S` and the normaliser are pure: two rows with the same body share it, and an entry is never stale; a new policy makes new keys.
- **The bound.** An entry's serialized value is at most 32 KiB (`MAX_CACHED_BYTES`), half the 64 KiB of ADR 0016 §2; a larger copy is made again on every read. With `max_capacity: 1000`, the cache holds at most about 32 MiB of these values, whatever their expiry, because Loco's `InMem` keeps an expired entry until it is read or evicted.
- **The expiry.** 60 seconds (`CACHE_TTL`), the limit that ADR 0016 §2 sets for public content, on every insert. It bounds how long a copy that no one reads stays in a full cache, not its correctness.
- **The `Null` cache.** Every read makes its copy again and answers the same; the model tests prove it with both drivers (`tests/models/content_serve.rs`). A cache read that fails is logged as a warning and taken as a miss. A failed insert is logged at `debug`, because the `Null` cache refuses every insert, and a warning on every read would bury the real ones.

Editorial note (2026-12-23, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6): one copy is an exception to "The value" and "The key" above, since the import turns the inline `data:` images of a legacy body into files ([data-migration.md](../data-migration.md) §7.4, N4). The display copy of an `import_original` revision with such an image names the files that the import wrote for that record (`/storage/uploads/posts/<id>/inline-<n>.<ext>`), so its value depends on the record too, while two records with the same legacy bytes have one key. Neither that copy nor a refusal because of such an image is cached: it is made again on every read, as a copy over the bound is (`domain::rich_text::serve::MadeCopy::of_one_record`, [editor.md](../editor.md) §8.2, "As built"). The key and everything else of this section stay as they are, and only the history reads such a copy. That the copy names the record's files, and not none, is confirmed as built: "Keep both as built", the maintainer's answer of 2026-12-23 (research: DECISIONS R87 (D391 (b)); data-migration.md §7.4, N4, "The history").

### 2. A read that gets no permit (Q2)

The copy is made on Tokio's blocking pool under one of the content write service's permits (`ContentSanitising::run`), so reads and writes share one bound on the sanitiser's CPU. A burst of reads that need the sanitiser can therefore hold both permits for a while, and an editor's save that waits longer than `wait_secs` answers `503` too; a cache hit takes no permit, so a body that many readers ask for holds a permit once a minute per pod. A read that gets none within `settings.rich_text.wait_secs` answers `503 server_busy` with `Retry-After`, as a write and a password hash do (editor.md §7.7). It never answers the stored bytes, which did not verify (ADR 0013 §6), and never an empty body, which an editor's save could store over the real one. A cache hit, a body that verifies and a NULL body need no permit.

### 3. The admin's edit read (Q3)

`GET /api/admin/posts/{id}/content`, with the record's own requirement for an edit (`edit posts`, ADR 0007 §5), answers `ContentResponse`, `{"content": string | null}`: the stored bytes or the copy of §1. A NULL body answers `null`, as editor.md §8.2's table has it, and the editor opens it empty; the public routes serve `""` in its place ([public-api.md](../public-api.md) DEC-5a). A post that is missing or in the trash is `404`. The record answer stays without the body. A page's record holds no body either; its read comes with the page body slice, through the same `ContentServing`, as do the public routes of editor.md §8.2.

### 4. What is counted and logged (Q4, Q5)

- **What counts.** Every read of a row that does not verify counts once in `backend3_rich_text_read_resanitized_total{entity}`, from the cache or not, and also when it then answers `503`: the count says how many reads met a body that `content_normalize` must re-tag. A display copy does not count there: a revision has no tag. A copy that the sanitiser or the normaliser refuses counts in `backend3_rich_text_sanitize_failed_total{reason}`, a row's and a revision's alike.
- **Once per row and process.** The first fallback of a row logs a warning with the entity, the id and the verdict's reason, and the first refusal of a row or a revision an error with its numbers and the reason; never the body. The process remembers at most 16,384 rows and revisions (`ONCE_LOG_CAPACITY`): a key takes 48 bytes, and a hash set of 16,384 of them has 32,768 slots, about 1.6 MB. A row beyond that is not logged, once with a warning that says so, and the counts go on. A restart forgets them, which is what "once per process" allows.

### 5. A refused body in the editor (Q6)

The slice that built the read answered `""` for a refused body, as D97 has every read do, and said nothing more, while no admin screen saved a post's body. Asked Q6, the maintainer answered "Tell the editor and warn before saving" on 2026-12-20 (research: DECISIONS R69 (D325)). As built by the body editor's slice (parity POS-C02): the edit read still serves `""` for a refused body, and `ContentResponse` gains the optional member `refusal`, the reason as `ContentRefusal` (`content_too_large`, `content_too_deep`, `content_not_normalisable` or `invariant_violated`, the four reasons of §6), only beside that `""` and left out otherwise, so an answer without it reads as before. The body editor shows the Hungarian warning with the reason above an empty editor, and a save that would store a new body over the refused one is held back at the input until the editor ticks that it replaces the stored body (`editor.refused.*`); a save of the post's other fields sends no body and needs no tick, and each new reading of the body asks again. The warning promises no copy of the refused body: a revision holds it only where a write stored it with that revision (an import, or a save under an older policy), and the history serves such a copy as `""` too (§6), so the warning sends the editor to the site's operator. A history revert of a refused revision loads `""`: loaded over a stored body that holds something, it warns and asks before a save empties the body (editor.md §12.4, "As built").

Editorial note (2026-12-21): the revision answer marks such a version too. Asked whether versions should be marked as D325 marks the current body, and what a revert to one should do, the maintainer answered "Mark it and warn before a revert" on 2026-12-20 (research: DECISIONS R70 (D327)). As built by the unit that follows that answer: each rich-text field of a revision's answer (`RevisionFieldResponse`) carries the same optional `refusal` beside its `""`, left out otherwise, for posts and pages alike; the history panel marks the version where it shows its fields, with the reason in the words of `editor.refused.*`, and its „Visszaállítás erre a változatra” asks before it loads the empty body, loading nothing when the editor cancels (editor.md §4.5 and §12.4, "As built"). The editor's answer to that question is the warning before the save, as the option's consequence kept the client-side warning only "until it lands": the body editor does not ask its own question about an empty copy (`editor.empty_copy.*`) for that `""` while the form holds the version, and asks it again once the stored body is read anew. The question stays for every other loaded version whose body is `""` over a body that holds something, such as a page's version 1 (research: DECISIONS R76 (D353)).

### 6. Readings that ask nothing new

- **A refused copy (D97).** When the sanitiser refuses the stored body (`content_too_large`, `content_too_deep`, an invariant violation, `invariant_violated`) or does not settle (`content_not_normalisable`), the read serves the empty body (editor.md §7.5), counts it and logs it once (§4). A display copy that is refused is `""` in the history in the same way, with its reason beside it (§5).
- **The names.** The read families take the prefix `backend3_`, as every new family that only backend3 has (`AGENTS.md`, "Metrics"; research: DECISIONS R43 (D195)): `backend3_rich_text_read_resanitized_total{entity}`, `posts` or `pages`, and `backend3_rich_text_sanitize_failed_total{reason}`, the four reasons above. ADR 0013 §6 and its follow-up 6 name the first without it, as they were written before that answer. Every series exists from the start, at 0.
- **The previous key.** A body tagged by the previous key of a rotation verifies and is served verbatim, as one of the current key is (editor.md §8.3); only a NULL body is served as NULL.

## Consequences

- Positive:
  - After a lost key, a restored backup or a policy change, a body that many readers ask for is sanitised once a minute per pod, not once per read, and its readers do not wait for the writes' permits.
  - The cache cannot serve a wrong body: its key is the stored body's hash and the policy, and the value depends on nothing else.
  - The `Null` cache stays a correct configuration, which the tests run.
- Negative:
  - A body whose copy is over 32 KiB is sanitised on every read until `content_normalize` re-tags it. The bound follows ADR 0016 §2; a bigger one would let 1,000 entries take more memory than a small node should give a cache.
  - Up to about 32 MiB of memory per process go to the cache when many large bodies fall back at once.
  - A read can now answer `503` when the sanitiser is busy, which a public client must retry, and a burst of such reads can make the editors' saves answer `503` too (§2).
  - Every read checks the tag on the async executor's thread, one HMAC-SHA256 pass over the body, and a fallback also hashes the body there for its cache key: at the rate that `models::content::StoredContent::for_row` cites (about 70 ms for 8 MiB on a CPU without SHA instructions), about 1.3 ms a pass for a body of 150 KB and about 35 ms at the admin API's 4 MiB request limit. The admin's reads are rare; a public route reads on every request.
  - A refused body reaches the editor as `""` with its reason (§5): the editor shows an empty body, and an editor who ticks the question replaces it with what was typed there.
- Follow-up work:
  - The public routes of editor.md §8.2 (`/api/v1` posts, the draft preview and pages) and the page body's admin read call `ContentServing::serve_content` in their slices (the page body's admin read: done, `GET /api/admin/pages/{id}/content`, editor.md §8.2, "As built"; the published post, the draft preview and the published page: done, editor.md §8.2, which has the measurement and the reason why the check stays on the executor). Before a public route does, its slice measures the hashing above and decides whether a large body is hashed on a blocking thread instead.
  - The body editor's slice follows the answer to Q6 (§5), and loads a display copy, from the edit read or a revert, through the loss guard of editor.md §4.5 (done: editor.md §4.5 and §12.4, "As built").
  - The history marks a version whose body was refused and asks before its revert (§5; research: DECISIONS R70 (D327); done: editor.md §4.5 and §12.4, "As built").
  - The hub-monitoring ADR alerts on any increase of `backend3_rich_text_read_resanitized_total` and `backend3_rich_text_sanitize_failed_total` (ADR 0013, follow-up 6).
  - Once release 1 runs, compare the read path's p95 latency with and without hits before the cache gets a second use.
- What must be true in code and tests:
  - `src/domain/rich_text/serve.rs` decides what a read serves and makes the copy, purely, matching every verdict by name, with proptests of the plan (a body is NULL only when it is NULL, and a tag of either key of a rotation is verbatim), the copy's fixed point, the refusals' names, the key and the bound.
  - `tests/models/content_serve.rs` runs every case with the `Null` cache and the in-memory one and compares the answers, shows that a copy over the bound is not kept, that every insert has the expiry, that a failing cache is a miss, and that a full once-log says so once while the metrics count on.
  - `tests/requests/admin_posts_body.rs` covers P7 (b), (g) and (h) for the admin's edit read, the `404`s and the `503`, the history's display copies with the reason of a refused one, and the log lines of a fallback and of a refusal, once each and never with the body; `tests/requests/admin_pages_content.rs` covers a page's refused display copy.
  - `tests/requests/metrics.rs` holds the two families in its snapshot.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No cache: sanitise on every read | ADR 0016 §2, "Release 1 starts with nothing cached" | Every read after a lost key or a restored backup takes a permit of the writes; the measurement above shows the cost per read. |
| Cache by the row (`entity`, `id`, tag) | this slice | A copy then goes stale when the row changes outside the write service, and two rows with one body hold two copies; the body's hash has neither problem. |
| Cache values up to 64 KiB | ADR 0016 §2 | 1,000 entries could take about 64 MiB, which ADR 0016 §2 names as the worst case to stay below. |
| Serve the stored bytes, or an empty body, when the sanitiser is busy | this slice | The first breaks ADR 0013 §6; the second could make an editor's save empty a post. |
| Permits of the reads' own | this slice | The sanitiser's CPU bound would double, on a small node that also serves the writes. |
| Forget the oldest logged rows when the once-log is full | this slice | A row would be logged again and again in a restored backup larger than the bound; the metrics already count every read. |
| A crate of its own for the cache (`moka`) | `AGENTS.md`, "Use the batteries" | Loco's cache is there, and ADR 0016 §2 names it. |

## References

- research: DECISIONS R15 (D97), R43 (D195), R69 (D320 to D325), R70 (D327), R76 (D352 to D355)
- [ADR 0001](0001-record-architecture-decisions.md) §5, §6; [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5, §6, §8; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §2; [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9
- [editor.md](../editor.md) §4.5, §7.5, §7.7, §8.2, §8.3, §12.3, §12.4, §13.6 (P7); [public-api.md](../public-api.md) DEC-5a
- loco-rs 1.4.0, `src/cache/mod.rs` and `src/cache/drivers/inmem.rs`
