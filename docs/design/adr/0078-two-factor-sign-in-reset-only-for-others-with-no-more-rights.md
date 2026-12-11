# 0078. Two-factor sign-in reset only for others with no more rights

- Status: Accepted (2026-12-11)
- Decision questions: none: records the maintainer's answers of 2026-12-11 to items D246 to D250 of the third decision register (research: DECISIONS R55 (D246, D247, D248, D249, D250)), on whose two-factor sign-in an account manager may reset: an account with more rights, one's own, an account whose set-up was never finished and a deactivated account, and on who sees whether an account has it on. It amends the "Lost device and lost codes" row of [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6 and [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6.

## Context

| Fact | Source |
|---|---|
| "Lost device and lost codes: an `edit users` holder resets two-factor for the user (this clears the secret and the codes). The user can enrol again." Turning it off on one's own account page takes the password and a current code or a recovery code. | [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6 |
| Resetting the two-factor sign-in of an account that holds the `admin` role requires the `admin` role. | ADR 0006 §5, "Extra guard"; [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6 |
| A reset ends every session of the account. | ADR 0006 §2 |
| Two-factor sign-in turns on only once the person confirms one valid code; until then the new secret is stored but takes part in no sign-in. | ADR 0006 §6, "Enrolment"; [ADR 0069](0069-the-current-password-to-turn-two-factor-sign-in-on.md) |
| A credential is issued, and a sign-in lock cleared, never for one's own account and only for an account none of whose effective permissions the account manager lacks, compared with `AccountGrants::holds_every_permission_of`. | [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) §1, §2; [ADR 0071](0071-sign-in-locks-cleared-only-for-others-with-no-more-rights.md) §1, §2 |
| The reset was built and merged as `POST /api/admin/users/{id}/totp-reset`, with „Kétlépcsős azonosítás alaphelyzetbe állítása” on the account's page and `totp_enabled` in the account list and record. | Verseghy/website_backend3#463 |

A reset shows the account manager no password and no code, but it removes the account's second factor, so that afterwards its password alone signs in, a guessed or stolen one included. That helps a password guess at least as much as clearing a sign-in lock, which the maintainer put under the credentials' rule (research: DECISIONS R53 (D235)). No ADR named the cases that the reset meets beside the `admin` role: one's own account, an account with more rights, what the user pages show of two-factor sign-in, a set-up that was never finished, and a deactivated account. The reset was built with a reading for each.

The maintainer answered on 2026-12-11, each time with the recommended option, "Keep it as built":

- **D246**, "Should resetting another account's two-factor sign-in need the same rights rule as a reset link: the user admin must hold every permission that the account has?" (research: DECISIONS R55 (D246)).
- **D247**, "May a user admin reset their own two-factor sign-in from the user page?" (as built: no; research: DECISIONS R55 (D247)).
- **D248**, "May everyone who can see the user list and user pages also see whether each account has two-factor sign-in on?" (research: DECISIONS R55 (D248)).
- **D249**, "Should a reset also clear a two-factor set-up that the person started but never confirmed with a code?" (as built: no; research: DECISIONS R55 (D249)).
- **D250**, "May a user admin reset the two-factor sign-in of a deactivated account?" (research: DECISIONS R55 (D250)).

## Decision

### 1. Who may reset it

An account with `edit users` resets the two-factor sign-in of another live account, under three guards, asked in this order:

1. **Not one's own** (D247). Nobody resets their own two-factor sign-in, a holder of the `admin` role included: `403 user.own_totp_reset`. One's own is turned off on „Fiókom”, with the current password and a current code or a recovery code (ADR 0006 §6, [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md)); a reset from the user page would skip both, so a session left open could switch off its own second factor. This is the reason for which nobody issues a credential for their own account (ADR 0062 §1) or clears their own lock (ADR 0071 §1).
2. **An admin's only with the `admin` role**, as ADR 0007 §6 has it: `403 user.admin_account`. Every permission as an extra grant is still not the role (ADR 0007 §2).
3. **No more rights** (D246). Only for an account none of whose effective permissions, from its roles and its extra grants, the account manager lacks: `403 user.more_rights`. The comparison is the one of ADR 0062 §2, `AccountGrants::holds_every_permission_of` in `src/domain/authz.rs`, which `check_credential_issue` and `check_unlock` use too, never a copy of it.

- **The answers.** After `404 not_found` for an id that names no live account (none, one in the trash or an anonymised one), the three guards, then `409 totp.not_enabled` for an account whose two-factor sign-in is off (section 3). Only the first refusal answers, and a refusal writes nothing. The reset shares the codes of a credential's issue: the Hungarian message of `user.more_rights` names the reset of two-factor sign-in beside the reset link and the temporary password, that of `user.admin_account` names no action, and `user.own_totp_reset` says where one's own is turned off.
- **When it is checked.** In the reset's transaction, after the account's row is locked, against the account's roles and extra grants as stored then. An edit of the account's roles and extra grants takes the same lock, so the guards judge the grants that the reset meets, as at a credential's issue (ADR 0062 §2); the account manager's are those that the request's session check read. A reset leaves nothing that could be used later, so nothing is asked again afterwards, unlike a credential ([ADR 0070](0070-temporary-passwords-checked-at-sign-in-and-ending-the-lock.md) §2).
- **The rule** is `check_two_factor_reset` in `src/domain/authz.rs`. The admin's mirror, `mayResetTwoFactor` in `admin/src/auth/access.ts`, answers `authProvider.canAccess` with the same guards, and the cases of `tests/fixtures/authz_cases.json` hold the two together (ADR 0007 §7). The account's page offers the reset only where the server would accept it, asked with the account as the page read it. After `403 user.more_rights`, `403 user.admin_account`, `404 not_found` or `409 totp.not_enabled`, the page reads the account again, so the field and the button follow the account as it is now.

What a reset does stays as ADR 0006 §2 and §6 give it: on the locked row it clears the encrypted secret, `totp_enabled_at`, `totp_last_step` and every recovery code without decrypting the secret, ends every session of the account, an open code step of a sign-in included, and writes a `totp_reset` entry whose actor is the account manager, all on one transaction. The password, the roles, whether the account is active, its revisions and `updated_at` stay: it is an account event ([ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4), and the request states no version ([ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md)).

### 2. Who sees whether it is on

The account list and the account's record (`UserResponse`) carry `totp_enabled`, `true` while two-factor sign-in is on (D248). Whoever may read the users resource sees it: today the holders of `edit users`, the admins among them (ADR 0007 §4). It is the only member about two-factor sign-in: no answer of the users list or record carries the secret, its last used step, the instant it was turned on or a recovery code; only the person's own account page, „Fiókom”, shows a new secret or a new set of recovery codes, each once and to that person alone (ADR 0006 §6). The account's page in „Felhasználók” shows `totp_enabled` as on or off and offers the reset only while it is on.

### 3. A set-up that was never finished counts as off

Two-factor sign-in is on exactly when a code has confirmed its set-up (`totp_enabled_at` is set). An account whose person started a set-up and never confirmed it has a stored secret, but counts as off (D249): `totp_enabled` is `false`, and a reset is refused with `409 totp.not_enabled`, which leaves the unfinished secret as it is. It takes part in no sign-in, and the person's next set-up replaces it. The same answer comes when another tab reset the account, or its person turned two-factor off, meanwhile.

### 4. A deactivated account can be reset

The two-factor sign-in of a deactivated account can be reset like any other (D250). The reset does not activate the account, which stays deactivated until someone activates it (ADR 0006 §7), so an account manager can prepare an account, for example for a person with a new phone, before it is activated again. An account in the trash answers `404 not_found`, as every action on a trashed account does.

### 5. What this amends

| Text | Change |
|---|---|
| ADR 0006 §6, "Lost device and lost codes": "an `edit users` holder resets two-factor for the user (this clears the secret and the codes). The user can enrol again" | For another account only, and only for one with no more rights than the account manager (section 1); only while two-factor sign-in is on, a set-up that no code has confirmed counting as off (section 3); a deactivated account too, which stays deactivated (section 4). |
| ADR 0006 §5 and ADR 0007 §6: resetting the two-factor sign-in of an account that holds the `admin` role requires the `admin` role | Unchanged; it is asked after one's own account and before the permissions (section 1). |
| ADR 0007 §6, "No self-changes" | Nobody resets their own two-factor sign-in either, as ADR 0062 §1 and ADR 0071 §1 added for credentials and the unlock. |
| ADR 0007 §6, "Grant only what you hold" | A reset of two-factor sign-in, too, reaches only an account whose every effective permission the account manager holds, as a credential since ADR 0062 §2 and the unlock since ADR 0071 §2. |

Everything else in ADR 0006, ADR 0007, ADR 0062 and ADR 0071 holds.

## Consequences

- Positive: the same accounts may issue a credential for an account, clear its lock and reset its second factor, so none of the three reaches an account with more rights than the account manager could give. A session cannot switch off its own second factor without the password and a code. Account managers see which accounts use two-factor sign-in, and are offered the reset only where there is one to reset.
- Negative: an account with more rights than every account manager who is not an admin needs an admin, or a manager with the same rights, for a reset. An account manager who lost both the device and the recovery codes needs another account manager. Every reader of the users learns, for each account, whether it has two-factor sign-in on: a yes or no that says nothing that would help anyone sign in.
- Follow-up work: none.
- What must be true in code and tests:
  - one rule, `check_two_factor_reset` in `src/domain/authz.rs`, decides every reset, with unit tests and property tests: the refusals in their order, one's own refused whatever either account holds, an answer that refuses exactly where `check_credential_issue` does and for the same reason but for the code of one's own account, a reset allowed exactly when the actor could have given the account's roles and extra grants, and a role or a grant more for the actor never refusing and one more for the account never allowing;
  - the admin's mirror answers every case of `tests/fixtures/authz_cases.json` as the server does;
  - the request tests answer each refusal with its code and write nothing: one's own account, for an account manager and for an admin; an admin's account without the role; an account with a role or an extra grant that gives a permission the manager lacks; an account that became an admin or got such a permission while the reset waited for its row; an account in the trash; an account whose two-factor sign-in is off, and one whose set-up was never confirmed, whose secret stays;
  - a reset clears the secret, the step and the codes, ends the account's sessions, writes `totp_reset` with the manager as its actor on the same transaction as the change, keeps the password, the roles, the active flag, the revisions and `updated_at`, and leaves a deactivated account deactivated; the person signs in with the password alone afterwards and can turn two-factor sign-in on again;
  - the list and the record carry `totp_enabled`, `true` only while two-factor sign-in is on, and nothing else of it.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Any user admin may reset a non-admin account, whatever rights it has | research: DECISIONS R55 (D246) | Not chosen: "Keep it as built". A reset makes the password alone enough to sign in, so the rule of D235 applies for the same reason. |
| Allow the reset of one's own two-factor sign-in | research: DECISIONS R55 (D247) | Not chosen: "Keep it as built". A stolen admin session could switch off its own second factor without the password or a code. |
| Hide `totp_enabled`, and always offer the reset | research: DECISIONS R55 (D248) | Not chosen: "Keep it as built". Account managers need the yes or no, and it helps nobody sign in. |
| Let the reset also delete the secret of an unfinished set-up | research: DECISIONS R55 (D249) | Not chosen: "Keep it as built". That secret takes part in no sign-in, and the next set-up replaces it. |
| Refuse the reset while the account is deactivated | research: DECISIONS R55 (D250) | Not chosen: "Keep it as built". A deactivated account cannot sign in, so the reset opens nothing until someone activates the account on purpose. |

## References

- research: DECISIONS R53 (D235), R55 (D246, D247, D248, D249, D250)
- Amends: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6; [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §6
- Related: [ADR 0062](0062-credentials-only-for-accounts-with-no-more-rights-than-the-issuer.md) §1, §2 and [ADR 0071](0071-sign-in-locks-cleared-only-for-others-with-no-more-rights.md) §1, §2 (the same rule for credentials and the unlock); [ADR 0070](0070-temporary-passwords-checked-at-sign-in-and-ending-the-lock.md) §2; [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) (the own account page's checks of the current password); [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4, §5 (the `totp_reset` entry, and no revision); [ADR 0021](0021-hungarian-only-admin-ui.md) §4; Verseghy/website_backend3#463; [parity.md](../parity.md) NEW-09, RBAC-02
