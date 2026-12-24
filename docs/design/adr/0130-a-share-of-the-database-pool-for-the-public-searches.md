# 0130. A share of the database pool for the public searches

- Status: Accepted (2026-12-23; [§3](#3-a-started-search-runs-to-its-end-q2) accepted 2026-12-24, D397)
- Decision questions: Q1 and Q2 (end of the Context). The maintainer answered both as items of the third decision register, each with the recommended option: Q1, the limit, on 2026-12-23 as D387 (research: DECISIONS R87 (D387)), and Q2, a search whose visitor has left, on 2026-12-24 as D397 (research: DECISIONS R88 (D397)). Each answer stands under its question. Section 3 was built as proposed here while Q2 was open. It amends [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3.

## Context

| Fact | Source |
|---|---|
| All requests, the readiness probe's included, take their connections from one pool: 5 in production. A request that gets none within `connect_timeout` fails. | `config/production.yaml` |
| The public search folds the texts of the posts in the query, without an index: "At this size a sequential scan is cheap." Among the public reads it is still the one that keeps a connection, and the database's processor, for the longest. | [ADR 0020](0020-search-and-hungarian-ordering.md) §3, "No index" |
| The sign-ins, which can keep a connection for long too, use the pool only under a few places, so that they leave connections to the other requests. A step that has started runs to its end after its client has disconnected, because a place that were free before its connection is would bound nothing. | [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) |
| The database works on a search to its end in any case. sqlx 0.9.1 sends the server no cancel request when a query is dropped. The connection goes back to the pool only after the server has ended the statement. | sqlx-core 0.9.1 `src/pool/connection.rs`; sqlx-postgres 0.9.1 `src/connection/mod.rs` |
| "A further exception needs its own ADR": work in the database that may run on with nobody awaiting it. | ADR 0057 §3 |
| `503 server_busy` with `Retry-After` is already an answer of the public API. | [public-api.md](../public-api.md) §8 |

The questions to the maintainer:

- **Q1, the limit** (D387). "How should the public search be kept from slowing down everything else?"
  - Answered on 2026-12-23: "A limit inside backend3" (research: DECISIONS R87 (D387)). The register gave the consequence of that option: "Only one or two searches run at the same moment. Others wait a short time and then get the answer 'busy, try again in a few seconds'. Everything else always finds a free connection."
- **Q2, a visitor who leaves** (D397). "May a public search that has started run to its end after its visitor has left, as a started step of a sign-in does (ADR 0057 §1)? It only reads, and there are never more of them than places." Recommended: yes. Otherwise the place would be free while the database still works on the search, and more searches than places could run.
  - Answered on 2026-12-24: "Yes, it runs to its end, as built" (research: DECISIONS R88 (D397)). The register asked it as "When a visitor leaves while their search is still running, may the search run to its end?" and gave the consequence of that option: "The limit always holds, also when somebody starts many searches and leaves at once. A search only reads, and there is never more than one of them in production."

## Decision

### 1. Why the searches get a share

The searches get places of their own for the reason that the sign-ins have theirs: they can keep connections of the one pool in use for long. The places of both together leave at least one connection for the readiness probe and everything else.

### 2. The searches' share

| Setting | Value |
|---|---|
| Places | Half of what the sign-ins' places and one connection for everything else leave of the pool, rounded down, at least 1 and at most 2: 1 in production's pool of 5, which leaves two connections beside the two places of the sign-ins. |
| Order | The order in which the searches arrive. A client that leaves while its search waits gives its turn back. |
| Wait for a place | 2 seconds, or half of the pool's own timeout where that is shorter. |
| Smallest pool | 3 connections: one place each for a sign-in and a search, and one connection for the rest. A smaller pool still works, one request after the other, but nothing is left while a sign-in and a search are both at work. The server says so in a warning when it starts. |

They are computed from `database.max_connections` and need no setting of their own (`src/domain/connection_share.rs`). The sign-ins' places and their wait do not change.

One place, not two, in a small pool: a search is work for the database's processor, so a second one at the same time makes both slower and answers no more of them, and it would take a connection from the other requests. Two in a larger pool let a quick search pass a slow one.

A search asks for its place once its parameters are accepted, so a refused parameter answers its `400` at once.

There is no statement timeout for searches. The size of the table bounds a search, and the places bound how many run. A timeout would refuse the search of a visitor who is waiting when the database is slow, and setting it would cost every search a transaction.

### 3. A started search runs to its end (Q2)

The place belongs to the search, not to its request. A search that has started runs to its end after the client has disconnected, and its place is free only then. It reads and changes nothing. There are never more such searches than places, and only `SearchConnections::read` starts one.

This is a further exception to the purpose of ADR 0016 §3, as ADR 0057 §1 is for the sign-ins:

| Amended text of ADR 0016 | Change |
|---|---|
| §3: "`BackgroundAsync` and `tokio::spawn` are not used outside tests." | Still holds. A started public search is a further accepted exception to its purpose, beside the database steps of ADR 0057. |

### 4. What a visitor sees

- A search waits its turn for at most the wait of section 2. Without one it answers `503 server_busy`, with the wait in `Retry-After`, rounded up to a second. The answer is never stored. The visitor can repeat the search.
- The same answer is given when a search has its place and the pool then has no connection in time, or the database accepts none. It was a `500`.
- Every other route answers as before.

### 5. What the log and the metrics hold

- backend3 logs a warning when a search with a place found no connection. That warning does not hold the visitor's term.
- The framework logs every `5xx` answer, "response failed", at `ERROR` inside its request span, which holds the address with its query; `src/controllers/logger.rs` keeps only preview tokens from it. So each refused search also writes that line, with its term. This ADR does not change that.
- The refusals need no metric of their own. The sign-ins' have none either, and the request metric counts them under the route, the method and the status ([ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9).

## Consequences

- Positive: the readiness probe, the admin and the other public routes find a connection however many searches there are, also when clients disconnect.
- Negative: when many visitors search at the same time, some are asked to try again.
- Negative: a refused search is a server error to those who watch the server. It counts in the alert "backend3 answers with server errors" of [ADR 0112](0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §4, whose instruction names only the sanitiser and the password hashing as the causes of a `503 server_busy`: on the route of the search it means that the searches' places were taken. In the last phase of the cut-over window, which expects no `5xx` answer and no `ERROR` line ([cutover.md](../cutover.md) §6), the route tells a refused search from a fault in the same way.
- Neutral: another kind of request that keeps connections for long can use the same mechanism (`src/models/connection_places.rs`), with its share in `src/domain/connection_share.rs`, where a test holds the sum below every pool size. Whether it gets one, and whether its work may outlive its request (ADR 0057 §3), is a decision of its own.
- Follow-up work, in this ADR's PR: the Status line of ADR 0016 and both ADR indexes. If searches are refused in ordinary use, the first step is the index that ADR 0020 §3 describes, not more places.
- What must be true in code and tests:
  - for every pool of 3 connections or more, the places of the sign-ins, those of the searches and one connection fit;
  - with every place of both taken and more requests of both waiting than the pool has connections, `/_readiness` and another public route are answered;
  - a refused search is the `503` above, and a refused parameter takes no place;
  - searches run in the order in which they arrive, and one that leaves the queue runs nothing;
  - a search whose client has left keeps its place until the database has ended it (section 3).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| The limit inside backend3, and a lower one at the router too | research: DECISIONS R87 (D387) | Not chosen. The router's limits of ADR 0023 §7 stay as they are. They count per client address and do not know how many connections the pool has, so they cannot keep one free. |
| The limit inside backend3, and a prepared copy of the texts | research: DECISIONS R87 (D387) | Not chosen. It makes a search cheaper, but does not bound how many run. |
| A second pool for the searches | this ADR | The same limit, with more connections to the database and a second set of settings. |
| An index for the search | ADR 0020 §3 | A separate decision, which that ADR leaves for later. It makes a search cheaper, but does not bound how many run. |
| Give the place back when the client disconnects | research: DECISIONS R88 (D397); ADR 0057, Alternatives | Not chosen. The place would be free before its connection is, so the number of places would bound nothing (Q2). |
| Wait as long as the sign-ins do, for the pool's own timeout | ADR 0057 | A visitor who searches again after a few seconds would only make the queue longer. |

## References

- research: DECISIONS R87 (D387), R88 (D397)
- Amends: [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0008](0008-code-layout-a-pure-src-domain-beside-loco-models.md), rule 5; [ADR 0014](0014-one-host-backend3-microshift-verseghy-gimnazium-net.md); [ADR 0020](0020-search-and-hungarian-ordering.md) §3; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §7, §9; [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md); [ADR 0112](0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §4; [public-api.md](../public-api.md) §7.2, §8
