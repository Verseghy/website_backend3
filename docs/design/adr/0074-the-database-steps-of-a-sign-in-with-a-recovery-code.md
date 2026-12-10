# 0074. The database steps of a sign-in with a recovery code

- Status: Accepted (2026-12-10)
- Decision questions: none: records the maintainer's answer of 2026-12-10 to item D242 of the third decision register (research: DECISIONS R54 (D242)), on where the rules of the sign-in with a recovery code are recorded, and the answer of the same day to item D243 (research: DECISIONS R54 (D243)) as far as it concerns the sign-in: how a typed code is read, and wrong and malformed recovery codes. It amends the "How" and "Both bodies of the route" bullets of [ADR 0067](0067-two-factor-sign-in-code-steps-that-outlive-a-disconnect.md) §1 and, for a recovery code, its positive consequence.

## Context

| Fact | Source |
|---|---|
| At the sign-in's code step, `POST /api/admin/auth/totp`, one of the account's recovery codes may stand in for the code of the authenticator app: the body `{"recovery_code": ...}` in place of `{"code": ...}`. A set has 10 single-use codes of 10 characters, stored only as Argon2id hashes; each use is marked and logged. | [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §4, §6, "Recovery codes" |
| The code step, recovery codes included, goes through the sign-in throttle on the counter of the account's e-mail address and on the client address, and a locked address is refused before any hash is verified. | [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3 |
| The code step has three database steps: the lookup of the account that the `__Host-admin_mfa` cookie names, the throttle check, and the check of the code with its record. Each runs under one of the sign-ins' places through `SignInConnections::step`, a started one runs to its end after a disconnect, and one without a place in time answers `503 server_busy`. These are the route's steps whichever body it holds. | [ADR 0067](0067-two-factor-sign-in-code-steps-that-outlive-a-disconnect.md) §1, §2, as it amends [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md) |
| Hashing runs on a blocking thread under one of a few permits, with no database connection or transaction held across it, and a request that gets no permit in time is answered `503 server_busy`. | `models::password_hashing`; research: DECISIONS R41 (D183) |
| The single-use recovery codes were built and merged with the rules of section 1. | Verseghy/website_backend3#448 |

A recovery code differs from the app's code in two ways that ADR 0067 does not settle. The hashes are salted, so a typed code cannot be looked up: it has to be verified against the hash of every unused code. That is Argon2id work, and no hashing runs inside a database step (recipe 10 of the project skill). And a code that matched has to be spent once, on the account's locked row, like the step of an app code. As built, the code and its tests decide both; ADR 0067 §1 has one bullet that names the second body of the route.

The maintainer answered on 2026-12-10, each time with the recommended option:

- **D242**, "Should the sign-in with a recovery code get a short ADR of its own?": "Yes, a short ADR of its own" (research: DECISIONS R54 (D242)). The option said that a follow-up writes ADR 0074 with these rules and that no code changes.
- **D243**, "The recovery codes were built with four readings. May they stay as built?": "Keep all four as built" (research: DECISIONS R54 (D243)). The fourth reading is the sign-in's: a recovery code that matches none of the unused ones counts as a failed sign-in, like a wrong app code, and a malformed one is refused before anything is counted, like a malformed app code. The first, the codes' format, also decides how section 1, item 2 reads a typed code. The other two (turning two-factor sign-in off deletes the codes, and what a new set needs) are about the own account page, not these steps.

## Decision

### 1. The steps of a recovery code

For a body with `recovery_code`, the code step runs in this order. The three database steps are ADR 0067's; the comparison runs between the second and the third, and holds no database connection.

1. **The account's lookup** for the `mfa` cookie, as for an app code: `401 unauthorized` without a usable cookie, `503 server_busy` without a place or a connection in time (ADR 0067 §2).
2. **The form of the code.** Once the body is read, the typed code is read as the recovery codes are written: white space and hyphens are dropped, case does not count, and `o`, `i` and `l` are read as the digits they resemble. One that is empty then is `422 field_required`, and one that is not 10 characters of the codes' alphabet, Crockford's base32, is `422 totp.recovery_code_malformed`, both on the field `recovery_code`; a body with both `code` and `recovery_code` is `422 invalid_body`. Nothing further is read, and nothing is hashed, counted or written for these refusals; the `mfa` cookie stays (D243).
3. **The throttle check reads the open codes too.** The second database step is the throttle check of ADR 0023 §3. When neither the e-mail address nor the client address is locked, the same step reads the account's unused recovery codes, their row ids and hashes, in the order they were stored. A locked address answers `429 too_many_attempts` and reads no code. The read locks nothing: only the code's step decides whether a code that matched may be used.
4. **The comparison.** As for an app code, a sign-in whose absolute session limit, counted from the password step, has passed is refused first, with `401 unauthorized` and nothing counted ([ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §1). Then the typed code, in its canonical form, is compared with the hashes that the throttle check's step read, in one hashing permit:
   - **The same cost every time.** The comparison verifies every open code's hash and does not stop at a match, and it verifies the dummy hash once for each of the set's 10 codes that is no longer open. So it always costs 10 Argon2id verifications, and its time tells neither which code matched nor how many are left. Its result is the row of the code that matched, or none.
   - **No permit in time** answers `503 server_busy` with `Retry-After`, as for a password that could not be hashed in time (research: DECISIONS R41 (D183)), the same for a right code and a wrong one. Nothing is counted, spent or written, and the `mfa` cookie stays, so the code can be sent again.
5. **The code's step**, the third database step:
   - It begins the transaction that removes the e-mail address's counter, as for an app code; only a code that signs in, to the full session or to a due forced password change, commits the removal. When other attempts locked the e-mail or the client address meanwhile, it answers `429 too_many_attempts`, and nothing is counted or spent.
   - It locks the account's row and checks it as for an app code (ADR 0067 §1, "Every check stays"): the account is still in the state that the `mfa` cookie was checked against (the same `token_version`, live and active), two-factor sign-in is still on, and no temporary password had expired at the password step. A sign-in that cannot complete answers `401 unauthorized` and rolls the transaction back: no recovery code is spent and none is counted, whether it matched or not.
   - A code that matched none, and one that matched but is no longer unused when the step marks it (another request used it, or a new set replaced it meanwhile), roll the transaction back, so the counter stays, and count as a failed sign-in on a transaction of its own, in the same step: `login_failed`, and `account_locked` when it locks the address (ADR 0023 §3). The answer is `401 invalid_credentials` on `recovery_code`, the same for both (D243). When other attempts locked an address meanwhile, the answer is `429 too_many_attempts`, and nothing is counted. A set deleted meanwhile never gets here: turning two-factor sign-in off, the only step that deletes one, also ends the sessions, so the previous bullet refuses that sign-in.
   - A code that matched and is still unused is marked used on the step's transaction, by an `UPDATE` that matches only an unused code of the account, so of two requests with one code only one signs in. The same transaction writes `recovery_code_used`, whose actor is the account, and then the sign-in that the password rules decide: the full session sets `last_login_at` and writes `login`; a forced password change that is due writes neither, and the code is spent all the same. `totp_last_step` stays as it is: no step of the app was used. The session cookie is built before the commit, and one commit records the removed counter, the used code, the entries and the sign-in.

### 2. Which steps outlive a disconnect

ADR 0057 §1, as ADR 0067 §1 gives it for this route, holds for the three database steps: one that has started runs to its end after the client has disconnected, its commit included. Once the code's step has started, its outcome (section 1, item 5) is recorded whatever happens to the client: a code that matched is spent and signs in, and one that matched none is counted.

- **Waiting for a place.** A request dropped while it waits for the place of any of the three steps runs nothing (ADR 0067 §1, "Before the start").
- **The comparison** is no database step. A request dropped while it waits for a permit leaves the permits' queue. One dropped while the comparison runs does not stop it, because the permit belongs to the work, not to the request, but its result goes nowhere: the code's step does not start, nothing is counted or spent, and the client gets no answer, so it learns nothing about its code.
- **Not covered.** A recovery code that turns two-factor sign-in off is checked on the own account page, which [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md) decides.

### 3. What this amends

| Amended text of ADR 0067 | Change |
|---|---|
| §1, "How": "The last of the three steps records either outcome, so that one answer's record never waits for a second place: a wrong code is counted in the step that checked it." | For a recovery code, the check is the comparison, which runs before the last step and outside every database step (section 1, item 4). A recovery code that matched none, or that is no longer unused when the last step marks it, is counted in the last step, once the locked row shows that the sign-in can still complete, so its record still waits for no second place. |
| §1, "Both bodies of the route": "The steps that "What" names are the route's whichever body it holds." | They are, and for a recovery code ADR 0074 gives what each of them does, and the comparison that runs between the throttle check and the code's step, with its own `503 server_busy` (sections 1 and 2). |
| Consequences, "Positive": "a request dropped before that step has had no code checked, so disconnecting at the right moment does not make guessing codes cheaper." | For a recovery code, a request dropped before the code's step may have had its code compared (section 1, item 4), but the result goes nowhere: the client gets no answer, and nothing is counted or spent (section 2). So disconnecting still does not make guessing codes cheaper. |

Everything else in ADR 0067 holds, and so do ADR 0057 (as ADR 0060, ADR 0065, ADR 0066 and ADR 0067 give it), ADR 0006 and ADR 0023.

## Consequences

- Positive: the rules of the code step's database steps are in ADRs for both of its bodies. A recovery code is treated like the app's code: throttled before any hash, counted when wrong, spent once on the locked row, and recorded whatever happens to the client once its step has started.
- Negative: every recovery code typed at the sign-in, a right one too, costs 10 Argon2id verifications and holds a hashing permit that a password check could use meanwhile; the throttle bounds how often one e-mail address or one client address can do so (ADR 0023 §3). Two requests with the same right code, from two browser tabs for example, sign in once, and the other one is counted as a failed sign-in.
- Neutral: a busy server gives a recovery code the same `503 server_busy` as a password that could not be hashed in time. An app code needs no hashing permit, so busy hashing never refuses it; it gets `503 server_busy` only when the sign-ins' places or connections are busy (ADR 0067 §2).
- Follow-up work: none.
- What must be true in code and tests:
  - an empty or malformed recovery code, and a body with both members, are refused with `422` while nothing can be hashed, and nothing is counted, spent or written;
  - a locked address answers `429 too_many_attempts` to a right recovery code and to a right app code, and spends no recovery code;
  - the comparison costs the same when the first code of a full set matches, when none of three open codes matches and when none is open;
  - with no hashing permit in time, a right and a wrong recovery code answer `503 server_busy` with `Retry-After`, and nothing is counted or spent;
  - a sign-in that can no longer complete (its sessions ended, two-factor sign-in turned off, a temporary password that had expired at the password step) spends and counts no recovery code, whether it matched or not;
  - a right recovery code signs in once: it is marked used, `recovery_code_used` comes before `login`, the e-mail address's counter is removed and `totp_last_step` stays; the same code again is counted as a failed sign-in, `401 invalid_credentials` on `recovery_code`;
  - a recovery code that opens a due forced password change is spent and writes `recovery_code_used`, without `login` or `last_login_at`;
  - five wrong recovery codes lock the address, with `login_failed` and `account_locked`;
  - ADR 0067's tests hold for a recovery code too: a right one whose request is dropped while its step waits for the account's row still signs in, and is refused afterwards; a wrong one whose request is dropped while it is being counted is still counted, and can lock the address; a request dropped while it waits for the throttle check's place runs nothing; without a place in time for the throttle check or for the code's step, a right and a wrong recovery code answer `503 server_busy`, nothing is counted or spent, and the same cookie and code sign in once the place is free again.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No ADR of its own: the bullet in ADR 0067 §1 is enough | research: DECISIONS R54 (D242) | Not chosen: "Yes, a short ADR of its own". The rules of the code step's database steps for a recovery code would be in the code and its tests only. |
| Change some of the four readings of D243, the sign-in's wrong and malformed codes among them | research: DECISIONS R54 (D243) | Not chosen: "Keep all four as built". At the sign-in, a wrong and a malformed recovery code are treated like a wrong and a malformed app code. |

## References

- research: DECISIONS R41 (D183), R51 (D229), R54 (D242, D243)
- Amends: [ADR 0067](0067-two-factor-sign-in-code-steps-that-outlive-a-disconnect.md) §1 and its positive consequence
- Related: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §1, §4, §6; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [ADR 0057](0057-sign-in-database-steps-that-outlive-a-disconnect.md); [ADR 0065](0065-own-account-password-check-steps-that-outlive-a-disconnect.md); Verseghy/website_backend3#448; [parity.md](../parity.md) AUTH-01, AUTH-03, NEW-09
