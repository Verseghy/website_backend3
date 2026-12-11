# 0070. Temporary passwords checked at sign-in and ending the lock

- Status: Accepted (2026-12-10)
- Decision questions: none: records the maintainer's answers of 2026-12-10 to items D231 and D232 of the third decision register (research: DECISIONS R53 (D231, D232)), on a temporary password whose issuer could no longer issue it and on the sign-in lock of an account that gets one. It amends §2 of [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md), §5 and §7 of [ADR 0006](0006-admin-authentication-and-account-lifecycle.md), and §3 of [ADR 0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md), with the "Per account" row of [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3 as ADR 0066 gives it.

## Context

An `edit users` holder can give another account a temporary password ([ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5): 16 characters that backend3 makes and shows once, stored as an Argon2id hash in `users.password_hash`, with `must_change_password` and an expiry of `admin_auth.temp_password_ttl_secs` (72 hours). The first sign-in with it opens only the forced password change (§4), which needs another password ([ADR 0061](0061-a-different-password-in-a-forced-password-change.md) §1).

[ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) §2 issues a credential only for an account none of whose effective permissions the issuer lacks, after the guard of the `admin` role, and the maintainer's answer to D216 applies that rule to temporary passwords too. ADR 0062 §2 asks the rule at the issue, and again "when a reset link is used, ... with the grants of both accounts at that time". A reset link names its issuer (`password_reset_tokens.issued_by`), so its use can ask again. Between an issue and a use, the account may get the `admin` role or a permission that the issuer lacks, and the issuer may lose `edit users`, be deactivated or be moved to the trash. A temporary password works for up to three days. It is a set of the account's own columns, so asking the rule again at its use needs a column of the account that names its issuer.

The sign-in lock is the other point. After 5 consecutive failed sign-ins an e-mail address is locked, for 1 minute at first and up to 15 minutes ([ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3). A used reset link ends that lock, because the person has just proved the right to the account ([ADR 0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md) §3), but ADR 0066 named no other credential. The person for whom an admin issues a temporary password is often the one who has just been locked out.

The maintainer answered on 2026-12-10, both times with the recommended option:

- **D231**, "Should a temporary password stop working when its issuer could no longer issue it, as an unused reset link does?": "Check it again at sign-in, like a reset link" (research: DECISIONS R53 (D231)). The chosen option stores who issued the password and, at sign-in, asks the rule again with both accounts' current rights, and refuses a failed check like a wrong password.
- **D232**, "Should issuing a temporary password also end the lock that failed sign-ins put on the account's e-mail address?": "Yes, end the lock when issuing" (research: DECISIONS R53 (D232)).

## Decision

### 1. The account stores who issued its temporary password

- **The column.** `users.temp_password_issued_by` (`bigint NULL`, a foreign key to `users.id` with `ON DELETE RESTRICT`, and an index, [ADR 0009](0009-clean-domain-schema-with-preserved-integer-ids.md)) is the account that issued the pending temporary password. It is NULL for one that the system issued, such as the account-creation task of parity AUTH-09 will, and while the account has none. NULL means nothing else: the foreign key keeps the issuer's row, as it keeps the issuer of a reset link. Accounts are anonymised, never deleted (ADR 0011 §6), so the reference always holds.
- **Set and replaced by the issue.** The issue stores it in the `UPDATE` that stores the hash, the expiry and the next `token_version`. A later issue replaces it with its own issuer, or with NULL for the system's.
- **Cleared when the temporary password ends.** Every write that ends the temporary password clears its expiry and its issuer together: the own password change, the forced one included, and the use of a reset link. The CHECK `users_temp_password_issuer_pending` (`temp_password_issued_by IS NULL OR temp_password_expires_at IS NOT NULL`) keeps an issuer only beside a temporary password's expiry, so no write can leave one behind.
- **What ends no temporary password.** Its expiry (ADR 0006 §5) is a rule of the sign-in ([ADR 0061](0061-a-different-password-in-a-forced-password-change.md) §2), and nothing writes at that instant: an expired temporary password opens nothing, so nothing reads its issuer, and its columns stay, as its hash does, until the next password replaces them. Ending sessions (ADR 0006 §2) ends no temporary password either: an account that is signed out, deactivated or moved to the trash keeps it with its issuer, and every later sign-in with it asks the rule of section 2.
- **An account event.** The column is no content: no revision holds it, and writing it leaves `updated_at` and `updated_by` alone ([ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4). The legacy import writes NULL ([data-migration.md](../data-migration.md) §6.12).

### 2. A sign-in with a temporary password asks the issue's rule again

- **When.** At every password sign-in, the browser's (`/auth/login`) and a script's (`/auth/token`), whose password is right and is the account's pending temporary password: `temp_password_expires_at` is set and later than the sign-in's instant, so the password step decides the forced change for that reason (ADR 0006 §4). An expired one is refused before, like a wrong password: its expiry (ADR 0006 §5) is a rule of the sign-in (ADR 0061 §2).
- **What.** The rule of the reset link's use, the same function: the issuer must be live and active, hold `edit users`, and pass the issue's guards of ADR 0062 for the account with the roles and extra grants that both accounts hold now (not the issuer's own account, the guard of the `admin` role, then every effective permission). A temporary password that the system issued has no issuer account and stands. The account's own state is what every sign-in asks: live, active, and at the `token_version` that the sign-in checked (ADR 0006 §1, §2).
- **Where.** In the password step's existing database step that records the outcome ([ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) §1): no new step and no further place of the sign-ins. The check runs on the account's row, which the step's `UPDATE` has locked, before the step commits. An edit of the account's roles and extra grants takes the same lock, so a role or a grant given at the same moment is either seen by the check or comes after the sign-in, as at the issue and at a link's use. The issuer's row is not locked, as at a link's use: two people who issued temporary passwords for each other could deadlock.
- **A refusal is a wrong password.** The step rolls back what it wrote and counts the attempt as a failed sign-in in the same step: on the counter of the e-mail address and on the client address, with `login_failed`, and `account_locked` when it locks the address, the system as their actor ([ADR 0050](0050-account-locked-entries-for-known-accounts-only.md)). The answer is the one `401 invalid_credentials` of every credential failure, for the browser and for a script alike, which never gets `403 password_change_required` then. The sign-in has already paid what every failure costs (ADR 0006 §4, "Same answer for every failure"), so neither the answer nor its time tells that the password was right.
- **Two-factor sign-in.** The check belongs to the password step. An account with two-factor sign-in on whose check fails gets the `401` there and no `__Host-admin_mfa` cookie. The code step that follows a passed check asks the rule no more, as it judges the temporary password's expiry at the password step's instant too: the expiry is a rule of the sign-in's password, so whoever typed it in time may finish (ADR 0061 §2; research: DECISIONS R48 (D207)).
- **What the sign-in opened.** The `password_change` session of a passed check may finish the change, as it may after the expiry (ADR 0061 §2): the forced change asks the rule no more. The sign-in is the use of the temporary password, as the redemption is a link's; what it opens ends within five minutes (the code step) or one session lifetime (the change), and the change ends the temporary password.

### 3. Issuing a temporary password ends the lock on the account's e-mail address

- **What.** The transaction that stores the temporary password also removes the throttle counter of the account's e-mail address, as the account stores it then, exactly as the use of a reset link does (ADR 0066 §3): a running lock ends, the failures before it are forgotten, and every spelling of the address that finds the account shares that counter.
- **Only with the issue.** A refused issue, a busy server and an issue that fails and rolls back end nothing.
- **Client addresses.** The failures counted per client address, for IPv6 per /64 network (ADR 0050 §3), stay: a client whose window is full still waits.
- **Never a wait.** The counter is removed only when no other transaction holds its row at that moment, and the issue never waits for it, for the reason that ADR 0066 §3 gives: the issue holds the account's row by then, and a sign-in that records its outcome locks the counter first.
- **Entries.** `temporary_password_issued` records the issue. No `account_unlocked` entry is written: that action stays the unlock from the account's page („Zárolás feloldása”, ADR 0006 §5).

### 4. What this amends

| Amended text | Change |
|---|---|
| ADR 0062 §2, "When it is checked": "When a reset link is used, the same rule is asked again, with the grants of both accounts at that time" | Also when a temporary password signs in, at the password step, with the grants and the states of both accounts at that time (section 2). |
| ADR 0006 §5, the "Temporary password" row of the credentials | backend3 also stores who issued it (section 1), and every sign-in with it first asks the rule of ADR 0062 again; a refusal is a wrong password (section 2). Issuing it ends the sign-in lock of the account's e-mail address (section 3). |
| ADR 0006 §7, the columns of `users` | One more: `temp_password_issued_by` (`bigint NULL`, a foreign key to `users.id`, `ON DELETE RESTRICT`), the issuer of the pending temporary password, with the CHECK `users_temp_password_issuer_pending` (section 1). |
| ADR 0066 §3, "A used link ends the lock on its account's e-mail address" | So does the issue of a temporary password, with the same rules for client addresses, waits and entries (section 3). |
| ADR 0023 §3, Per account, as ADR 0066 §5 gives it: "So does the use of a reset link for the account that has the address" | So does the issue of a temporary password for that account (section 3). |

Everything else in ADR 0006, ADR 0023, ADR 0062 and ADR 0066 holds: the issue's own guards and their order, the forced change, the expiry and ADR 0061's reading of it.

## Consequences

- Positive: both credentials follow one rule, at the issue and at the use, as the answer to D216 asked, with the check in one function. A temporary password never reaches further at its use than its issuer could give then.
- Positive: the person whom an admin helps with a temporary password signs in at once, also after failed attempts locked the address.
- Negative: a person whose temporary password is refused this way sees only the answer to a wrong password, and needs a new credential from somebody who may issue it, as with a refused reset link.
- Negative: whoever issues a temporary password ends the lock on the account's address. That is an `edit users` holder who passed the rule of ADR 0062 and knows the new password, and who may clear the lock from the account's page anyway.
- Neutral: the record step of a sign-in with a temporary password also reads the issuer and the grants of both accounts, on the step that already writes; other sign-ins read nothing more.
- Follow-up work: the account-creation task (parity AUTH-09) issues as the system, with no issuer.
- What must be true in code and tests:
  - an issue stores its issuer, the system's none, and the next issue replaces it; the own password change, the forced one included, and the use of a reset link clear it; the CHECK refuses an issuer without an expiry;
  - a sign-in with the temporary password, by the browser and by a script, is refused like a wrong password, counted with its entries, when the issuer lost `edit users`, was deactivated or was moved to the trash, or when the account got the `admin` role or a permission that the issuer lacks; the same answer, byte for byte, as a wrong password's;
  - such a refusal counts towards the lock like a wrong password, and the attempt that reaches the limit locks the address;
  - a temporary password that the system issued stands whatever the account holds;
  - an account with two-factor sign-in on is refused at the password step, with no `mfa` cookie, and goes on to the code step and the forced change when the check passes;
  - a role given to the account while the sign-in waits for its row is seen by the check;
  - the issue ends the lock of the account's address, in any spelling, while the window of a client address stays; a refused issue ends nothing.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| End a pending temporary password when something changes: a role or a permission of the account, or the issuer's state or `edit users` | research: DECISIONS R53 (D231) | Not chosen: "Check it again at sign-in, like a reset link". It needs the issuer too, and a clear in every place that changes a role, a grant or an account's state, while the check at the use sits in one place. |
| Ask the rule only at the issue, recorded in an ADR | research: DECISIONS R53 (D231) | Not chosen. A temporary password works for up to three days, and the two credentials would follow different rules. |
| Keep the lock, cleared separately when needed | research: DECISIONS R53 (D232) | Not chosen: "Yes, end the lock when issuing". The person helped this way is often the one who is locked out, and the same admin could clear the lock anyway. |
| Ask the rule again at the code step and at the forced change | not offered; considered while writing this ADR | The sign-in is the use, and the code step already judges the expiry at the password step's instant (ADR 0061 §2; research: DECISIONS R48 (D207)). What a passed check opens ends within minutes or one session, and a second check would be a second rule for the same credential. |
| Keep the issuer in a side table | not offered; considered while writing this ADR | A temporary password is a set of the account's own columns; one column beside them, with a foreign key and a CHECK, keeps it in the same `UPDATE` as the hash. |

## References

- research: DECISIONS R48 (D207), R49 (D216), R50 (D221), R53 (D231, D232)
- Amends: [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) §2; [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5, §7; [ADR 0066](0066-reset-link-steps-that-outlive-a-disconnect-and-end-the-addre.md) §3; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3, as ADR 0066 gives it
- Related: [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6; [ADR 0009](0009-clean-domain-schema-with-preserved-integer-ids.md); [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4, §5, §6; [ADR 0050](0050-account-locked-entries-for-known-accounts-only.md); [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md); [ADR 0061](0061-a-different-password-in-a-forced-password-change.md) §2; [ADR 0067](0067-two-factor-sign-in-code-steps-that-outlive-a-disconnect.md); [parity.md](../parity.md) AUTH-05, AUTH-09
