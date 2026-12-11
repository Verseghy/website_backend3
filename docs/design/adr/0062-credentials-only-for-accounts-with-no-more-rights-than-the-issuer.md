# 0062. Credentials only for accounts with no more rights than the issuer

- Status: Amended by [0070](0070-temporary-passwords-checked-at-sign-in-and-ending-the-lock.md) (2026-12-10)
- Decision questions: none: records the maintainer's answers of 2026-12-09 to items D215 and D216 of the third decision register (research: DECISIONS R49 (D215, D216)), on a credential for one's own account and for an account with more rights than the issuer. It amends [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5 and [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6.

## Context

[ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5 lets an `edit users` holder issue a credential for an account: a one-time reset link or a temporary password, which the issuer sees once and hands over. [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6 adds one guard on it: only a holder of the `admin` role issues one for an account that holds that role.

Two cases were not named:

- **One's own account.** Neither ADR names it. The reset links (parity AUTH-05) were built to refuse it with `403 user.own_credential`, because a change of one's own password takes the current one (ADR 0006 §6), and a credential of one's own would get around that check.
- **An account with more permissions than the issuer.** Whoever issues a credential sees it and could sign in with it. ADR 0007 §6 lets an account give a role or an extra grant only when it holds every permission that the role or grant confers. A credential for an account with more permissions would reach further than that: an account manager without `publish posts` could act as an account that has it.

The maintainer answered on 2026-12-09, both times with the recommended option:

- **D215**, "May somebody who manages user accounts issue a password reset link for their own account?": "No, as built" (research: DECISIONS R49 (D215)).
- **D216**, "May somebody who manages user accounts issue a reset link for an account that has permissions they do not have themselves?": "No, only for accounts with no more rights than their own" (research: DECISIONS R49 (D216)). The chosen option applies the same rule to temporary passwords.

## Decision

### 1. No credential for one's own account

Nobody issues a credential for their own account, a holder of the `admin` role included: `403 user.own_credential`. One's own password changes on „Jelszó módosítása”, with the current one (ADR 0006 §6). Whoever has forgotten their own password asks another person who manages accounts.

### 2. No credential for an account with more rights

An account issues a credential for another account only when its own effective permissions include every effective permission of that account. Otherwise backend3 answers `403 user.more_rights` and writes nothing.

- **What counts.** The effective permissions of ADR 0007 §3, those of the roles and of the extra grants together. Where a permission comes from does not matter: an account manager who holds the four permissions of the `writer` role as extra grants issues a credential for a writer, and one who lacks `view logs` issues none for a writer with that extra grant. `edit users` counts like every other permission.
- **The `admin` role stays a guard of its own.** ADR 0007 §6's rule holds as it was and is asked first: the role unlocks things that are not permissions (ADR 0007 §2), so an account with all sixteen permissions as extra grants still gets `403 user.admin_account` for an account with the role. A holder of the role holds every permission, so it issues a credential for every other account.
- **The order.** One's own account (section 1), then the `admin` role, then the permissions. Only the first refusal answers.
- **When it is checked.** At the issue, after backend3 has locked the target account's row, against the account's roles and extra grants as stored then. An edit of an account's roles and extra grants takes the same lock, so the check sees the grants that the credential meets; the issuer's grants are those that the request's session check read. When a reset link is used, the same rule is asked again, with the grants of both accounts at that time (research: DECISIONS R49 (D216)).
- **The admin UI** offers „Jelszó-visszaállító link” only where the server would issue it: `authProvider.canAccess` answers from the same rule, mirrored in TypeScript, with its cases in `tests/fixtures/authz_cases.json` (ADR 0007 §7). It asks with the account as the page read it, so an account that got a role or a grant in the meantime is refused at the issue. After `403 user.more_rights`, `403 user.admin_account` or `404 not_found`, the page reads the account again, and the button follows the account as it is now.

This is the bound that ADR 0007 §6 sets on giving roles and grants, applied to credentials: an account issues a credential exactly for the accounts whose roles and extra grants it could have given to an account that had none.

### 3. What this amends

| Text | Change |
|---|---|
| ADR 0006 §5: "An `edit users` holder can issue one of two credentials from a user's page." | For another account only (section 1), and only for one with no more rights than the issuer (section 2). |
| ADR 0006 §5, "Extra guard": a credential for an account that holds the `admin` role requires the `admin` role | Unchanged; it is asked before the rule of section 2. |
| ADR 0007 §6, "No self-changes" | Nobody issues a credential for their own account either. |
| ADR 0007 §6, "Grant only what you hold" | A credential, too, reaches only an account whose every effective permission the issuer holds. |

Everything else in ADR 0006 and ADR 0007 holds.

## Consequences

- Positive: a credential never lets anybody act with more rights than they could give, so the rule of ADR 0007 §6 cannot be got around with a reset link. The current-password check of one's own password change cannot be skipped either.
- Negative: an account with more rights than every other account manager who is not an admin needs an admin, or a manager with the same rights, for a reset link. Whoever forgets their own password needs another account manager.
- Follow-up work: the temporary passwords of ADR 0006 §5 take the same rule and the same error codes. The Hungarian messages of `user.own_credential` and `user.more_rights` speak of a link and get a wording that covers both credentials then.
- What must be true in code and tests:
  - one rule, `check_credential_issue` in `src/domain/authz.rs`, decides every issue, with unit tests and property tests: the refusals in their order, an issuer with as much as the account or more always allowed, a role or a grant more for the issuer never refusing and one more for the account never allowing, and an issue allowed exactly when the issuer could have given the account's roles and extra grants;
  - the admin's mirror in `admin/src/auth/access.ts` answers every case of `tests/fixtures/authz_cases.json` as the server does, and refuses an account whose roles or extra permissions it cannot read unless the issuer holds the `admin` role;
  - the request tests refuse a link for an account with a role or an extra grant that gives a permission the issuer lacks, with `403 user.more_rights`, no link, no entry and the account's sessions kept, and issue one when the issuer holds every permission, from roles or extra grants;
  - a grant given to the account while an issue waits for its row is seen by the check;
  - one's own account is refused with `403 user.own_credential`, also for an admin.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| A credential for one's own account | research: DECISIONS R49 (D215) | Not chosen: "No, as built". Anybody who reached an open session could set a new password without knowing the old one. |
| A credential for every account but an admin's, as built before | research: DECISIONS R49 (D216) | Not chosen: "No, only for accounts with no more rights than their own". A credential would get around the rule that people can only give what they hold. |
| Compare roles instead of effective permissions | not offered; considered while writing this ADR | Extra grants give the same permissions as roles, and ADR 0007 §6 compares permissions when a role or a grant is given. Comparing roles would refuse an issuer who holds a role's permissions as extra grants, and allow one for an account whose extra grants reach further. |

## References

- research: DECISIONS R49 (D215, D216)
- Amends: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §5; [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6
- Related: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5 (the `reset_link_issued` entry, which a refusal does not write); [ADR 0021](0021-hungarian-only-admin-ui.md) §4; [parity.md](../parity.md) AUTH-05, RBAC-02
