# 0081. What an anonymised account keeps

- Status: Accepted (2026-12-11)
- Decision questions: none: records the maintainer's answers of 2026-12-11 to items D253 to D257 of the third decision register (research: DECISIONS R56 (D253, D254, D255, D256, D257)), on what the permanent delete of an account, its anonymisation, leaves as it was: the sign-in throttle's counter of its e-mail address, the credentials that it issued for other accounts, the columns of its row that ADR 0011 §6 does not name and the client addresses of the entries that other accounts wrote about it, and on the notice after it. It amends the user row of [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §6, as [ADR 0050](0050-account-locked-entries-for-known-accounts-only.md) §4 gives it, and the Trash row of ADR 0011 §8.

## Context

| Fact | Source |
|---|---|
| The permanent delete of an account anonymises it instead of deleting its row. The name becomes „Törölt felhasználó #`<id>`”; the e-mail address, the password hash, the TOTP secret, the recovery codes, the reset tokens, the roles and the extra grants are removed; the revisions of the account record itself are deleted. The `ip` of "the activity entries that record the user's own sign-ins and account actions (`actor_id = <id>`, and `login_failed` entries for the account)" is set to NULL. "Otherwise, revisions and activity entries the user authored (`revisions.created_by`, `activity_log.actor_id`) are kept unchanged." | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §6 |
| The `account_locked` entries about the account lose their `ip` too. Their actor, like that of `login_failed`, is the system. | [ADR 0050](0050-account-locked-entries-for-known-accounts-only.md) §2, §4 |
| An activity entry holds a client address only for sign-in and account events. | ADR 0011 §5 |
| The sign-in throttle counts failures per e-mail address and per client address in PostgreSQL, and a daily task purges the rows that no longer count. The counter of an e-mail address is keyed by the SHA-256 of the folded address and holds no account id. An address without a live account, a trashed account's included, is counted and locked like any other. Clearing a lock („Zárolás feloldása”) answers `404 not_found` for an id that names no live account. | [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; `src/models/login_throttle.rs` ("The key is hashed by PostgreSQL"); ADR 0050 §1; [ADR 0071](0071-sign-in-locks-cleared-only-for-others-with-no-more-rights.md) §2 |
| A reset link names its issuer (`password_reset_tokens.issued_by`), and so does a pending temporary password (`users.temp_password_issued_by`): "Accounts are anonymised, never deleted (ADR 0011 §6), so the reference always holds." Using either asks whether the issuer is live and active, holds `edit users` and passes the issue's guards with both accounts' current grants. | [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §7; [ADR 0070](0070-temporary-passwords-checked-at-sign-in-and-ending-the-lock.md) §1, §2; [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) §2 |
| „Végleges törlés” in the trash asks first, "with a confirmation that names the record". | ADR 0011 §8 |
| The anonymisation was built and merged as `POST /api/admin/users/{id}/purge` and in the global trash, with the readings below. With the password hash it also clears what belongs to the password (`must_change_password`, and the pending temporary password's expiry and issuer), and with the TOTP secret the instant two-factor sign-in was turned on and its last used step. | Verseghy/website_backend3#466 |

ADR 0011 §6 lists what the anonymisation removes. It does not say what happens to the throttle's counter of the account's e-mail address, to the credentials that the account issued for others, or to seven columns of its row: `pid`, `token_version`, `last_login_at`, `created_at` and `created_by`, `updated_at` and `updated_by`. Its words on the client addresses, "the user's own sign-ins and account actions", leave open the entries that another account wrote about the deleted one, such as an admin's `reset_link_issued`. ADR 0011 §8 does not say what the admin shows after a permanent delete that keeps the row. The anonymisation was built with a reading for each.

The maintainer answered on 2026-12-11, each time with the recommended option, "Keep it as built":

- **D253**, "When an account is permanently deleted (anonymised), may its sign-in counters stay until the daily clean-up removes them?" (research: DECISIONS R56 (D253)).
- **D254**, "When an account is permanently deleted, may the reset links and temporary passwords it issued to other accounts keep naming it as their issuer?" (research: DECISIONS R56 (D254)).
- **D255**, "May an anonymised account keep its internal id, its session counter, its last sign-in time and who created and last changed it, and when?" (research: DECISIONS R56 (D255)).
- **D256**, "When an account is permanently deleted, may the client (IP) addresses stay on activity entries that another account wrote about it?" (research: DECISIONS R56 (D256)).
- **D257**, "After an account's permanent delete, may the admin show the same notice as for other records, „Véglegesen törölve: „`<name>`”.”?" (research: DECISIONS R56 (D257)).

## Decision

The anonymisation stays as ADR 0011 §6 and ADR 0050 §4 give it, one transaction that keeps the row and its id, with these five readings.

### 1. The sign-in throttle's counters stay

The anonymisation removes no row of the sign-in throttle (D253). The counter of the account's former e-mail address holds no readable personal data: the SHA-256 of the folded address, never the address itself or the account's id. The daily `purge_login_throttle` task removes it once its failures no longer count (ADR 0023 §3). Since the account went to the trash, its address has been counted and locked like an address without an account (ADR 0050 §1), and nobody clears such a lock by hand (ADR 0071 §2). Removing the counter at the anonymisation would end a running lock early, so it stays. The windows of the client addresses belong to no account and stay too.

### 2. The credentials it issued keep naming it

The reset links that the account issued for other accounts keep it in `password_reset_tokens.issued_by`, and a pending temporary password that it issued keeps it in that account's `users.temp_password_issued_by`, now naming „Törölt felhasználó #`<id>`” (D254). Neither is cleared or deleted, so the history still shows who issued them, as ADR 0070 §1 has it. None of them works any more: their use asks whether the issuer is live and active (ADR 0070 §2), which an anonymised account never is again, and they stopped working when the account went to the trash. The account's own reset links and recovery codes are deleted, as ADR 0011 §6 and ADR 0006 §7 say.

### 3. The row keeps its identifiers and its history columns

Beside its id, the anonymised row keeps `pid`, `token_version`, `last_login_at`, `created_at`, `created_by`, `updated_at` and `updated_by` as they were (D255). It also keeps `deleted_at`, as ADR 0011 §6 already says, and with it `deleted_by`. None of them identifies the person once the name and the e-mail address are gone:

- `pid` is a random UUID and the id a serial number, so neither says anything about the person;
- `token_version` opens nothing: the account's sessions ended when it went to the trash (ADR 0006 §2), and the session check refuses a trashed or inactive account, which an anonymised one always is (ADR 0006 §1);
- `last_login_at` is the instant of the account's newest `login` entry, which the activity log keeps, so the two stay consistent;
- `updated_at` and `updated_by` keep the last save's, because the anonymisation changes nothing that a revision of the account holds: those revisions are deleted with it.

### 4. Which entries lose their client address

The anonymisation sets `ip` to NULL (D256):

- on every entry whose actor is the account: its own sign-ins and account actions, and the account actions that it took on other accounts, such as a reset link that it issued;
- on the `login_failed` and `account_locked` entries about the account, whose actor is the system (ADR 0050 §4).

An entry about the account that another account wrote, such as an admin's `reset_link_issued`, `user_deactivated` or `roles_changed` for it, keeps its address: the address is the writer's, not the deleted person's (D256), and ADR 0011 §6 does not name these entries. As before, only the anonymisation may change an activity entry, and only its `ip`, to NULL (ADR 0011 §5).

### 5. The notice after it is the shared one

Before an account's permanent delete, the admin asks the question that every permanent delete asks, with an account's own text under it: that the account stays as „Törölt felhasználó #`<id>`”, what is deleted, and that it cannot be undone. The users list's trash asks it for one account, and the global trash for one or several, also when they are selected beside records of other types. After it, the admin shows the notice of every permanent delete (D257): „Véglegesen törölve: „`<name>`”.”, with the record named as the trash row names it, or „`<n>` elem véglegesen törölve.” after several. The question already says what happens to an account; the notice only confirms it.

### 6. What this amends

| Text | Change |
|---|---|
| ADR 0011 §6, the user row | Also says what stays: the throttle's counters (section 1), the issuer of the credentials that the account issued for others (section 2), and `pid`, `token_version`, `last_login_at`, `created_at`, `created_by`, `updated_at` and `updated_by` (section 3). |
| ADR 0011 §6, the user row, as ADR 0050 §4 gives it: "the user's own sign-ins and account actions (`actor_id = <id>`, and `login_failed` and `account_locked` entries for the account)" | Every entry whose actor is the account, and its `login_failed` and `account_locked` entries; an entry that another account wrote about it keeps its address (section 4). |
| ADR 0011 §8, the Trash row: „Végleges törlés” "with a confirmation that names the record" | For an account, the confirmation also says what stays of it; the notice after it is the one of every permanent delete (section 5). |

Everything else in ADR 0011, ADR 0006, ADR 0023, ADR 0050 and ADR 0070 holds.

## Consequences

- Positive: the anonymisation removes the person's data and nothing that other people's records, the history or the sign-in throttle still need. Every reference to the account stays valid, the history still says who issued a credential, and a running lock on the former address is not ended by the delete.
- Positive: the admin shows one notice for every permanent delete, so the code and the message file keep one string.
- Negative: the counter of the former address, keyed by its hash and without an account id, stays after the anonymisation until the daily task removes it, within a day after its failures stop counting (ADR 0023 §3).
- Negative: an admin's address stays on the entries that the admin wrote about the deleted account, as on all their other entries.
- Follow-up work:
  - The model test of the anonymisation compares `last_login_at`, `created_by` and `updated_by` before and after it only on an account whose three are NULL: the system created it, and its `login` entry was written straight into the log rather than by a sign-in. A test-only change gives that account a creator, a last editor and a recorded sign-in, so that the comparison holds real values, and has the request test of the purge compare the three as well. Done: in both tests a user editor creates the account, another account saves it last, and it signs in through the sign-in's own step, before it goes to the trash and an admin anonymises it.
- What must be true in code and tests:
  - an anonymisation leaves the throttle's rows as they were (`tests/models/users_anonymise.rs`);
  - a reset link and a temporary password that the account issued for another account keep naming it (`tests/models/users_anonymise.rs`), and a reset link or a temporary password whose issuer is in the trash no longer works (`tests/requests/auth_reset_password.rs`, `tests/requests/admin_temporary_password.rs`);
  - the anonymised row keeps `pid`, `token_version`, `last_login_at`, `created_*`, `updated_*` and `deleted_*` (`tests/models/users_anonymise.rs`, where `created_by` and `updated_by` name two accounts other than the one that anonymises and `last_login_at` is the instant of a recorded sign-in; `tests/requests/admin_users_anonymise.rs` compares those three as well);
  - the entries whose actor is the account, and its `login_failed` and `account_locked` entries, lose their address, and every other entry, those that other accounts wrote about it included, keeps its own (`tests/models/users_anonymise.rs`, `tests/requests/admin_users_anonymise.rs`);
  - the admin asks the account's question before the permanent delete and shows the shared notice after it, from the users list's trash and from the global trash (`admin/src/resources/users/users.test.tsx`, `admin/src/resources/trash/global-trash.test.tsx`, `admin/e2e/user-anonymise.spec.ts`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Also delete the counter of the account's e-mail address | research: DECISIONS R56 (D253) | Not chosen: "Keep it as built". The counter holds no readable personal data and expires on its own; deleting it early only ends a lock sooner. |
| Clear or void the reset links and temporary passwords that the account issued | research: DECISIONS R56 (D254) | Not chosen: "Keep it as built". They cannot be used anyway, and keeping the issuer shows in the history who issued them. |
| Clear some of the kept columns, such as `last_login_at` | research: DECISIONS R56 (D255) | Not chosen: "Keep it as built". None of them identifies the person once the name and the e-mail address are gone, and the history stays consistent. |
| Clear the address on every entry about the account | research: DECISIONS R56 (D256) | Not chosen: "Keep it as built". Those addresses belong to the accounts that acted, so clearing them removes no data of the deleted person. |
| A notice of its own for an account | research: DECISIONS R56 (D257) | Not chosen: "Keep it as built". The question before the delete already says what happens to an account. |

## References

- research: DECISIONS R56 (D253, D254, D255, D256, D257); research: third decision register D253 to D257 (the questions, their context and the options)
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §6 (as [ADR 0050](0050-account-locked-entries-for-known-accounts-only.md) §4 gives it), §8
- Related: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §1, §2, §7; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [ADR 0050](0050-account-locked-entries-for-known-accounts-only.md) §1, §2; [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) §2; [ADR 0070](0070-temporary-passwords-checked-at-sign-in-and-ending-the-lock.md) §1, §2; [ADR 0071](0071-sign-in-locks-cleared-only-for-others-with-no-more-rights.md) §2; Verseghy/website_backend3#466; [parity.md](../parity.md) RBAC-02, NEW-05
