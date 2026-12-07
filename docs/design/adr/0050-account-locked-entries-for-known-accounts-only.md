# 0050. account_locked entries, for known accounts only

- Status: Accepted (2026-12-08)
- Decision questions: none: records the maintainer's answers of 2026-10-25 (research: DECISIONS R9 (D09)) and 2026-11-15 (research: DECISIONS R32 (D149)) on which failed sign-ins and locks the activity log records, and the answers of 2026-12-08 to two items of the third decision register: D188 (research: DECISIONS R41 (D188)), which accepts this ADR with the three details of section 2, and D189 (research: DECISIONS R41 (D189)), which adds the rule for IPv6 clients (section 3). It amends [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5 and §6 and the "Per client address" and Audit rows of [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3.

## Context

Two accepted ADRs say different things about the activity log of the sign-in throttle:

| ADR | Text |
|---|---|
| ADR 0023 §3, Audit | "Every failure, lock and unlock writes an activity-log entry with the account identifier and the client address" |
| ADR 0011 §5, Accounts | Lists `login_failed` "(known accounts only)" and `account_unlocked`, and no action for a lock |

ADR 0023 §3 also counts and locks an address that belongs to no account exactly like a known one. An entry for it would have no account to name, and it would keep what somebody typed into the e-mail field in a log that nobody can delete from. The import needs an empty activity log too ([ADR 0017](0017-legacy-data-import-normalisation-and-defect-resolution.md)), and sign-ins are answered before it runs.

The maintainer answered both questions that follow from this:

- On 2026-10-25: "Known accounts only, new account_locked action" (research: DECISIONS R9 (D09)).
- On 2026-11-15, for an account in the trash: "Write nothing for a trashed account (as built)" (research: DECISIONS R32 (D149)).

ADR 0023 §3 also limits failed sign-ins "per client address", and does not say what that means for IPv6, where one connection usually gets a whole /64 network and not a single address.

The maintainer answered two more questions on 2026-12-08, each with the recommended option ("[…]" marks an omission):

- **D188**, "You already decided that a lock writes an `account_locked` entry, for existing accounts that are not in the trash (D09, D149). ADR 0050 records this. Do you accept it, with the three details below?": "Accept as built" (research: DECISIONS R41 (D188)). Section 2 holds the three details.
- **D189**, "The new limit counts failed sign-ins per internet address. With IPv6, one connection usually gets a whole /64 network […]. Should IPv6 be counted per /64 instead?": "Count per /64" (research: DECISIONS R41 (D189)). Section 3 holds the rule.

## Decision

### 1. A lock of a live account writes `account_locked`

- **The action.** `account_locked` joins the account actions of ADR 0011 §5, before `account_unlocked`. Like them it may carry the client address, and it has no label.
- **Live accounts only.** Failed sign-ins write `login_failed`, and locks `account_locked`, only for an account that exists and is not in the trash. An address without an account, or with a trashed one, is still counted and locked like any other and gets the same answers. It writes neither entry.
- **The same work.** The entry follows the rule of ADR 0023 §3 for `login_failed`: a failure that locks runs the same statements for every address, and the inserts of one without a live account are rolled back to a savepoint.

### 2. Three details of the entry

D188 accepts these, which the earlier answers did not spell out.

1. **Every lock writes an entry**: the fifth consecutive failure, and each later failure, because each of them starts the next, longer lock. The entry comes right after the `login_failed` of the same failure, with the same request id.
2. **The actor is `system`, and the record is the account**, as for `login_failed`: the caller has not signed in, so the entry is not put on the account's owner. The anonymisation of ADR 0011 §6 therefore covers these entries too (section 4).
3. **A full window of a client address writes no entry.** It refuses attempts from that address and locks no account.

### 3. An IPv6 client is counted by its /64 network

- **The rule.** The limit per client address counts an IPv4 client by its full address and an IPv6 client by its /64 network, the first 64 bits of its address. The reason is that one IPv6 connection usually gets a whole /64. An IPv4 address in its IPv6 form (`::ffff:192.0.2.1`) counts as that IPv4 address.
- **One place.** The rule is one pure function in `src/domain/`. The throttle's storage holds its result, an IPv4 address or an IPv6 /64 network without host bits, and refuses anything else. The /64 is fixed, not a setting.
- **Only the throttle.** The `ip` of an activity entry stays the full client address (ADR 0011 §5). The limit itself (20 failures in 15 minutes), the throttle per account and the router's limits (ADR 0023 §7) do not change.

### 4. What this amends

| Amended text | Change |
|---|---|
| ADR 0011 §5, the Accounts row | Adds `account_locked` (known accounts only). "Known" means a live account, for `login_failed` too. |
| ADR 0011 §6, the user row: "and `login_failed` entries for the account" | Reads "and `login_failed` and `account_locked` entries for the account": their `ip` is set to NULL too. |
| ADR 0023 §3, Per client address | The same limit and window, counted per IPv4 address and per IPv6 /64 network. |
| ADR 0023 §3, Audit | Every failure and lock of a live account, and every unlock, writes an activity-log entry with the account and the client address. Other failures and locks are kept only in the throttle's own storage and counted in the metrics. |

Everything else in both ADRs holds.

## Consequences

- Positive: an administrator sees in the activity log when an account was locked, and from which address, without working it out from the failures.
- Positive: the activity log never holds an address that somebody typed, and sign-in attempts before the import leave it empty.
- Positive: the limit per client address means about the same for IPv4 and IPv6: one connection, one window.
- Negative: the activity log shows nothing of attempts on addresses without an account. Only the throttle's storage, which is purged, and the metrics do.
- Negative: the people on one IPv6 network share one limit, as those behind one IPv4 address already do.
- Negative: once an `account_locked` entry exists, the migration that adds the action cannot be reverted, because no entry can be deleted.
- Follow-up work: the slice that anonymises accounts clears the `ip` of both actions.
- What must be true in code and tests:
  - a failure that locks a live account writes `login_failed` and then `account_locked`, with the client address and the request id;
  - a trashed account's address is locked, and neither entry is written;
  - failed and refused sign-ins with unknown addresses against an empty database leave the accounts, the activity log and the revisions empty;
  - a failure that locks runs the same statements with and without an account;
  - failures from several addresses of one /64 reach the limit together, and another /64 is not refused;
  - two IPv4 addresses never share a window, and an IPv4 address has the same one in either form;
  - the entry of a failure from an IPv6 client holds its full address.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Entries for unknown addresses too, as ADR 0023 §3 reads | research: DECISIONS R9 (D09) | Not chosen: "Known accounts only". |
| Entries for a trashed account | research: DECISIONS R32 (D149) | Not chosen: "Write nothing for a trashed account (as built)". |
| An entry for the first lock only | research: DECISIONS R41 (D188) | Not chosen: "Accept as built". The log would not show that an account stays under attack after the first minute. |
| The account as the actor of `account_locked` | not offered; considered while writing this ADR | ADR 0011 §6 would need no change, but the log would say that the owner locked the account. |
| Counting each full IPv6 address | research: DECISIONS R41 (D189) | Not chosen: "Count per /64". An IPv6 address does not stand for one connection as an IPv4 address does. |

## References

- research: DECISIONS R9 (D09), R32 (D149, D150), R41 (D188, D189)
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5, §6; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §4; [ADR 0017](0017-legacy-data-import-normalisation-and-defect-resolution.md); [parity.md](../parity.md) AUTH-03, PLT-38
