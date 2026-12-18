# 0071. Sign-in locks cleared only for others with no more rights

- Status: Accepted (2026-12-10)
- Decision questions: none: records the maintainer's answers of 2026-12-10 to items D234 and D235 of the third decision register (research: DECISIONS R53 (D234, D235)), on clearing one's own sign-in lock and on clearing the lock of an account with more rights than the account manager. It amends [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6 and [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5.

## Context

[ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5 lets an `edit users` holder clear an account's sign-in lock from the user's page („Zárolás feloldása”, parity AUTH-03). The lock is the one that consecutive failed sign-ins put on the account's e-mail address ([ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3). The unlock forgets the failures of that address and writes an `account_unlocked` entry ([ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5); the lock of a client address or of its IPv6 /64 network stays ([ADR 0050](0050-account-locked-entries-for-known-accounts-only.md) §3). [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6 adds one guard on it: only a holder of the `admin` role clears the lock of an account that holds that role.

Two cases were not named:

- **One's own lock.** ADR 0007 §6's "No self-changes" row names one's own roles and extra grants, and deactivating and deleting one's own account; [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) §1 added credentials for one's own account. The unlock was built to refuse one's own lock with `403 user.own_unlock`, because the checks of the current password on one's own account page (the own password change, the own e-mail address change and turning two-factor sign-in off, ADR 0006 §6, §7, [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md)) count on the same lock as the sign-in (ADR 0023 §3).
- **An account with more rights.** ADR 0062 §2 lets an account issue a credential only for an account none of whose effective permissions it lacks, because a credential reaches past the account's password. The sign-in lock is part of what protects that password, and the unlock was built with the guard of the `admin` role alone, so the two rules asked different things of the same account manager.

The maintainer answered on 2026-12-10, both times with the recommended option:

- **D234**, "May an account manager clear their own sign-in lock?" (as built: no): "Yes, keep it as built" (research: DECISIONS R53 (D234)).
- **D235**, "Should clearing a sign-in lock follow the reset links' rule: not for an account with permissions the person clearing it lacks?": "Yes, the same rule as for reset links" (research: DECISIONS R53 (D235)). The chosen option gives the refusal a message of its own.

## Decision

### 1. Nobody clears their own sign-in lock

Nobody clears the sign-in lock of their own account, a holder of the `admin` role included: `403 user.own_unlock`, and nothing is written. One's own lock ends by itself (ADR 0023 §3), or another account manager clears it. The account's own page shows the lock and its end without „Zárolás feloldása”.

As with credentials (ADR 0062 §1), a session must not get around the checks of the current password: those on one's own account page count on the same lock as the sign-in, so they stay bound by it only while the session itself cannot end it.

### 2. No unlock for an account with more rights

An account clears the sign-in lock of another account only when its own effective permissions include every effective permission of that account. Otherwise backend3 answers `403 user.more_rights_unlock`, writes nothing, and the lock runs on.

- **What counts.** The rule of ADR 0062 §2: the effective permissions of ADR 0007 §3, those of the roles and of the extra grants together. Where a permission comes from does not matter: an account manager who holds the four permissions of the `writer` role as extra grants clears a writer's lock, and one who lacks `view logs` clears none for an account with that extra grant. `edit users` counts like every other permission.
- **One comparison.** The server compares the two accounts with the function that the credentials' rule uses (`AccountGrants::holds_every_permission_of` in `src/domain/authz.rs`, which `check_credential_issue` asks), never with a copy of it, so the two rules cannot drift apart.
- **The `admin` role stays a guard of its own.** ADR 0007 §6's rule holds as it was and is asked before the permissions: an account with all sixteen permissions as extra grants still gets `403 user.admin_unlock` for an admin's lock. A holder of the role clears every other account's lock.
- **The order.** After the `404 not_found` of an id that names no live account: one's own lock (section 1), then the `admin` role, then the permissions. Only the first refusal answers. These are the guards of a credential's issue in the same order (ADR 0062 §2), each with a code of its own that names the unlock (ADR 0007 §6: "Each guard has its own error message"). `user.more_rights` speaks of issuing a credential (a reset link or a temporary password), so the unlock does not reuse it.
- **When it is checked.** In the unlock's transaction, the one that forgets the failures and writes the entry, before it touches the counter, against the account's roles and extra grants as that transaction reads them; the account manager's are those that the request's session check read. Unlike a credential's issue (ADR 0062 §2), the unlock reads the account's row without locking it. It writes nothing of the account and leaves nothing behind that outlives its transaction, so an edit of the account's roles or extra grants that commits at the same moment comes before it or after it, and the guards have judged the account as it was then. A row lock taken first would also reverse the lock order of the sign-in throttle, under which a sign-in holds the address's counter and then writes the account's row.
- **The admin UI** offers „Zárolás feloldása” only where the server would accept it: `authProvider.canAccess` answers from the same rule, mirrored in TypeScript, with its cases in `tests/fixtures/authz_cases.json` ([ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §7). It asks with the account as the page read it, so an account that got a role or a permission in the meantime is refused at the unlock. After `403 user.more_rights_unlock`, `403 user.admin_unlock` or `404 not_found`, the page reads the account again, and the button follows the account as it is now. The lock itself stays on the page.

This is the bound that ADR 0062 §2 sets on credentials, applied to the unlock: an account manager clears the lock of exactly the accounts for which they may issue a credential.

### 3. What this amends

| Text | Change |
|---|---|
| ADR 0006 §5, "Clear sign-in lock": "An `edit users` holder can clear an account's sign-in lock ... from the user's page." | For another account only (section 1), and only for one with no more rights than the account manager (section 2). |
| ADR 0006 §5, "Extra guard": clearing the sign-in lock of an account that holds the `admin` role requires the `admin` role | Unchanged; it is asked before the rule of section 2. |
| ADR 0007 §6, "No self-changes" | Nobody clears their own sign-in lock either, as ADR 0062 §1 added for credentials. |
| ADR 0007 §6, "Grant only what you hold" | Clearing a sign-in lock, too, reaches only an account whose every effective permission the account manager holds, as a credential does since ADR 0062 §2. |

Everything else in ADR 0006, ADR 0007 and ADR 0062 holds.

## Consequences

- Positive: the same accounts may issue a credential for an account and clear its lock, so neither reaches an account with more rights than the account manager could give. The checks of the current password on one's own account page stay bound by the lock.
- Negative: an account manager cannot clear the lock of an account with more rights than their own; that lock ends by itself, or an admin clears it, or, for an account without the `admin` role, a manager who holds all of its permissions. One's own lock ends by itself or another account manager clears it.
- Follow-up work: none.
- What must be true in code and tests:
  - one rule, `check_unlock` in `src/domain/authz.rs`, decides every unlock, with unit tests and property tests: the refusals in their order, an answer equal to `check_credential_issue`'s guard for guard, a role or a grant more for the account manager never refusing and one more for the account never allowing; the comparison of rights is `AccountGrants::holds_every_permission_of`, which `check_credential_issue` uses too;
  - the admin's mirror in `admin/src/auth/access.ts` answers every case of `tests/fixtures/authz_cases.json` as the server does, refuses an account whose roles or extra permissions it cannot read unless the account manager holds the `admin` role, and answers an unlock exactly as it answers a credential;
  - the request tests refuse the lock of an account with a role or an extra grant that gives a permission the account manager lacks with `403 user.more_rights_unlock`, with no counter forgotten and no entry written, and the lock still shown and still refusing the account's sign-in; and they clear the lock of an account with as many permissions, from a role where the manager has grants, or fewer;
  - one's own lock is refused with `403 user.own_unlock`, for an account manager and for an admin, and is still shown and still runs.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Allow clearing one's own lock | research: DECISIONS R53 (D234) | Not chosen: "Yes, keep it as built". The checks of the current password on one's own account page would no longer be bound by the lock. |
| Keep only the guard of the `admin` role | research: DECISIONS R53 (D235) | Not chosen: "Yes, the same rule as for reset links". An account manager could lift the lock of an account for which they may issue no credential. |
| Answer the more-rights refusal with `user.more_rights` | not offered; considered while writing this ADR | Its message tells the account manager that they may not issue a credential (a reset link or a temporary password). The unlock's guards each have a code that names the unlock, as `user.own_unlock` and `user.admin_unlock` do. |
| Lock the account's row before the guards, as a credential's issue does | not offered; considered while writing this ADR | The unlock leaves nothing that a later grant could make reach further, and a row lock taken before the counter would reverse the sign-in throttle's lock order. |

## References

- research: DECISIONS R53 (D234, D235)
- Amends: [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6; [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5
- Related: [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) §1, §2 (the same rule for credentials); [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3 and [ADR 0050](0050-account-locked-entries-for-known-accounts-only.md) §3, §4 (the lock, the client windows and the audit row); [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) (the own account page's checks of the current password); [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5 (the `account_unlocked` entry, which a refusal does not write); [ADR 0021](0021-hungarian-only-admin-ui.md) §4; [parity.md](../parity.md) AUTH-03, RBAC-02
