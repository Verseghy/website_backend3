# 0051. `PGHOSTADDR` counted as a database target beside every URI

- Status: Accepted (2026-12-08)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D174 of the third decision register (research: DECISIONS R41), on the `PGHOSTADDR` environment variable in the database guardrails. The option that the maintainer chose names this record "ADR 0048": that was the next free number when the question was asked, and it was taken before this ADR was written. It amends [ADR 0024](0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) §4 (layer 3, the start-up guard, and one item of its Consequences) and [ADR 0028](0028-guardrails-as-built-wider-checks-and-a-fail-closed-hook.md) §4 (layer 2, the hook). D23 set the precedent that a guard stricter than its ADR is recorded in an amending ADR (ADR 0028).

## Context

The guardrails keep tests, local commands and agents on a local database. Layer 3, the start-up guard, reads the host in the connection URI. Layer 2, the hook, reads the command and its environment. `PGHOSTADDR` is an environment variable that gives a PostgreSQL client an address to connect to, and whether it goes before the host in the URI depends on the client and its version.

| Fact | Value | Source |
|---|---|---|
| What layer 3 checks | "in the `test` and `development` environments, any database URI whose host is not local", and the destructive start-up flags "when the host is not local". It names no environment variable. The code holds `e2e` to the same rule as `test` and `development`. | [ADR 0024](0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) §4, layer 3; `src/domain/database_target.rs` (`LOCAL_ONLY_ENVIRONMENTS`) |
| What the hook checks | "An environment variable is checked unless the command does not use it". The hook "also reads `PGHOSTADDR`", because "libpq and sqlx connect to `PGHOSTADDR`". | [ADR 0028](0028-guardrails-as-built-wider-checks-and-a-fail-closed-hook.md) §4 |
| sqlx 0.9.0, the version in `Cargo.lock` when this ADR was accepted | `PGHOSTADDR` is only the default host. Any host in the URI replaces it. | sqlx-postgres 0.9.0 `src/options/mod.rs` (`new_without_pgpass`), `src/options/parse.rs` |
| sqlx 0.9.1 | `PGHOSTADDR` is kept apart from the host and is dialled first. Only a Unix socket or the URI's own `hostaddr` goes before it. A value that is not an IP address is ignored. | sqlx-postgres 0.9.1 `src/options/mod.rs` (`new_without_pgpass`), `src/options/parse.rs`, `src/connection/stream.rs` (`PgStream::connect`) |
| Both versions, run with the guard as it was before | With a `localhost` URI and `PGHOSTADDR=127.0.0.2`, sqlx 0.9.0 connected to 127.0.0.1 and sqlx 0.9.1 to 127.0.0.2. | research: third decision register D174 |
| A new stricter point of the hook | It "needs the maintainer's answer or an amending ADR first". | ADR 0028 §4; [ADR 0001](0001-record-architecture-decisions.md) §6 |

The maintainer answered on 2026-12-08, with the recommended option (research: DECISIONS R41). The register's question, the answer, and the consequence that the register gave for it (research: third decision register D174):

- **D174**, "The guard that stops tests and local commands from running against a non-local database now also counts the `PGHOSTADDR` environment variable. That is stricter than the text of ADR 0024 section 4 and ADR 0028 section 4, which ask for your answer first. Do you accept it as within the existing decision, or do you want it recorded in a new ADR?": "Record it in a new ADR 0048 first". Its consequence: "#344 gains an Accepted ADR 0048, the Status lines of ADR 0024 and ADR 0028 and both ADR indexes change, and then it lands. Same behaviour, a little more paperwork."

## Decision

### 1. What this ADR amends

| Amended text | Change | Section |
|---|---|---|
| ADR 0024 §4, layer 3: "in the `test` and `development` environments, any database URI whose host is not local" | Also a `PGHOSTADDR` that holds an IP address other than 127.0.0.1 and ::1, whatever host the URI names. | 2 |
| ADR 0024 §4, layer 3: "in any environment, `dangerously_truncate` or `dangerously_recreate` set to true when the host is not local" | Also when `PGHOSTADDR` holds such an address. | 2 |
| ADR 0028 §4, first row: "An environment variable is checked unless the command does not use it (an inline value of the same variable replaces it, for example)." | For the cargo commands and `sea-orm-cli`, the environment's `PGHOSTADDR` is checked whatever host the URI names, also when the sqlx that the command runs would not use it. An inline value still replaces it. | 3 |
| ADR 0024, Consequences, "What must be true in code and tests" | Two items are added. | Consequences |

Everything else in ADR 0024 and ADR 0028 holds as written.

**ADR 0023 §11 is read, not amended.** Its rule "Only `config/production.yaml` reads the environment, through `get_env`" is about where backend3 takes its configuration and secrets from. `PGHOSTADDR` is neither: the driver reads it by itself, and backend3 reads it only to refuse it. `App::load_config` does so and passes the value on as an argument, so `src/domain/` still reads no environment ([ADR 0008](0008-code-layout-a-pure-src-domain-beside-loco-models.md)). It is the one exception to the `std::env::var` lint, and `clippy.toml` says so.

### 2. Layer 3: the start-up guard

- **What counts.** A `PGHOSTADDR` that holds an IP address other than 127.0.0.1 and ::1. "Local" keeps the guard's one meaning, so 127.0.0.2 is not local here either. An empty value and any other value that is not an IP address are ignored, as sqlx 0.9.1 ignores them.
- **In `development`, `test` and `e2e`** such a value is refused before anything connects.
- **In every other environment** it is refused together with a destructive start-up flag (`database.dangerously_truncate`, `database.dangerously_recreate`, `queue.dangerously_flush`). `production` refuses those flags anyway. Without such a flag nothing changes, in production or elsewhere.
- **With every URI.** The rule applies to `database.uri` and `queue.uri`, whatever host they name, a Unix socket and a `hostaddr` of their own included. It therefore does not depend on the order in which a driver version prefers its inputs.
- **No excuse for the URI.** A local `PGHOSTADDR` does not make a non-local URI, or one without a host, acceptable.
- **The message** names the environment, the variable, its address and the configuration key, and says what to unset or change. It never prints the URI.

### 3. Layer 2: the hook

- **cargo commands and `sea-orm-cli`.** The environment's `PGHOSTADDR` is a target beside every URI, whether the URI comes from `DATABASE_URL` or from `-u`. The hook cannot tell which sqlx a command runs.
- **An inline value replaces the environment's**, and is checked itself, as before. An empty one (`PGHOSTADDR= cargo test`) counts as unset, as it does for sqlx 0.9.1 and libpq.
- **What is local** is the hook's rule for every host. A host name other than `localhost` is therefore blocked here, although layer 3 ignores it.
- **The reason.** When the environment's `PGHOSTADDR` is what blocks a command, the reason says to put an empty `PGHOSTADDR=` before it, or to start the session without the variable. The hook does not read `unset` or `env -u`.
- **Unchanged:** `psql` and `pg_restore`, for which the variable already counted beside every host; `mysql` and `mariadb`; and `PGHOST`, which counts for the cargo commands and `sea-orm-cli` only when the URI names no host or no URI is known.

## Consequences

**Positive**

- In `development`, `test` and `e2e`, backend3 cannot leave the local database through `PGHOSTADDR`, on sqlx 0.9.0 or on 0.9.1, so the sqlx update does not weaken the guard.
- The rule needs no knowledge of the driver's order of preference, so a later change of that order does not change it.
- The rules of the database guardrails stay readable in the ADRs.

**Negative**

- A developer who has `PGHOSTADDR` set for other work must unset it for backend3, also on sqlx 0.9.0, where a host in the URI would have replaced it.
- The hook blocks `unset PGHOSTADDR; cargo test` and `env -u PGHOSTADDR cargo test`, which are safe, and `sea-orm-cli` with a local `mysql://` URL, which does not use the variable.
- The guard covers the connections that the backend3 process opens. The `sea-orm-cli` that `cargo loco db entities` starts also loads a `.env` file, which neither layer reads.
- The guard does not limit production's database host, so without a destructive flag it does not check `PGHOSTADDR` there either. From sqlx 0.9.1 on, a process that has the variable set connects to its address.

**Follow-up work**

- In this ADR's PR (`Verseghy/website_backend3#344`): both layers with their tests, `AGENTS.md`, the "Guardrails" section of `CLAUDE.md`, the Status lines of ADR 0024 and ADR 0028, both ADR indexes and the overview's ADR paragraph.
- The update to sqlx 0.9.1, after this PR.
- A website_k8s PR that a human reviews: the rule of section 3 for `sea-orm-cli` in its copy of the hook (ADR 0028 §7).

**What must be true in code and tests**

ADR 0024's list, under its Consequences, gains the first two items; the others are this ADR's own.

- In `development`, `test` and `e2e`, `App::load_config` refuses every IP address in `PGHOSTADDR` but 127.0.0.1 and ::1, with every local URI. The unit tests and a proptest show it, and a CLI test shows that the refused command connects neither to the URI's host nor to the address.
- In every other environment such an address is refused with each destructive start-up flag and allowed without one.
- A `PGHOSTADDR` that is local or is not an IP address changes no verdict of layer 3.
- The hook tests cover the variable inline, exported and from the environment, for each cargo command and `sea-orm-cli`, with a TCP host, a socket and `-u`; the local and empty inline values that replace it; and the advice in the reason.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Accept as within the existing decision | third decision register D174 | Not chosen: the PR body would cite the answer and no ADR would change. Earlier refusals of the same kind ([ADR 0039](0039-doctor-config-refused-in-production.md), [ADR 0040](0040-local-seed-account-and-every-db-seed-refused-in-production.md)) were recorded in an ADR, so the guard's rules stay readable in one place. |
| Do not count `PGHOSTADDR` | third decision register D174 | Not chosen: sqlx would stay at 0.9.0 until another way is found. |

## References

- research: DECISIONS R41 (D174), the answer of 2026-12-08; research: third decision register D174 (the question, its context and the options)
- `Verseghy/website_backend3#344`
- sqlx-postgres 0.9.0 and 0.9.1 (crates.io): `src/options/mod.rs`, `src/options/parse.rs`, `src/connection/stream.rs`
- Amended: [ADR 0024](0024-ai-maintainability-instruction-files-the-loco-skill-guardrai.md) §4, layer 3, and its Consequences, "What must be true in code and tests"; [ADR 0028](0028-guardrails-as-built-wider-checks-and-a-fail-closed-hook.md) §4
- Read, not amended: [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §11, "Reading the environment" (section 1)
- Related ADRs: [0001](0001-record-architecture-decisions.md) (§6), [0008](0008-code-layout-a-pure-src-domain-beside-loco-models.md), [0039](0039-doctor-config-refused-in-production.md) and [0040](0040-local-seed-account-and-every-db-seed-refused-in-production.md) (which also amend layer 3)
