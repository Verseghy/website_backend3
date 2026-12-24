# 0133. A new second factor key means enrolling again

- Status: Accepted (2026-12-23)
- Decision questions: none: records the maintainer's answer of 2026-12-23 to item D383 of the third decision register (research: DECISIONS R87 (D383)), on what happens to the enrolled second factors when the key that encrypts their secrets is replaced: "Yes, without the task". It amends the "Key rotation" row of [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6.

## Context

| Fact | Source |
|---|---|
| The secret of each person's authenticator app is stored encrypted with one key, `TOTP_ENCRYPTION_KEY` in production. | [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6 |
| "A later rotation runs a re-encrypt task that decrypts every stored secret with the old key and encrypts it with the new key in one transaction; the runbook describes the procedure." | ADR 0006 §6, "Key rotation" |
| That task was never built, and the settings hold one second factor key and no previous one. | `AdminAuthSettings` in `src/settings.rs` |
| A secret that was stored under another key does not decrypt. Whatever needs it then ends as an internal error (`500`) that is logged and writes nothing. It is never answered as a wrong code. | `StoredSecretError` in `src/models/users/two_factor.rs` |
| The recovery codes are stored as Argon2id hashes and need no key. | ADR 0006 §6 |
| The cut-over needs no such task: production's key is new at go-live, and no account enrols before it. | ADR 0006 §6 |

The maintainer answered on 2026-12-23, with the recommended option (research: DECISIONS R87 (D383)). The register's question, the answer, the consequence that it gave for that option, and its reason:

- **D383**, "If the key that protects the second factors ever has to be replaced, is it good enough that everybody enrols again?": "Yes, without the task". Its consequence: "Nothing to build. ADR 0006 gets an amendment, and a comment in website_k8s is corrected." The reason: "The key changes only after a leak. Then the old secrets are no longer safe either, so people would have to enrol again anyway."

## Decision

### 1. No task re-encrypts the secrets

A new key replaces the old one when backend3 restarts with it. There is no task that re-encrypts the stored secrets and no setting for a previous key. From that restart on, every secret stored under the old key is of no use, and everybody who has two-factor sign-in on enrols again.

### 2. What a person sees

- **Nobody is signed out** by the change, as ADR 0006 §6 has it. An account without two-factor sign-in notices nothing.
- **The app's code no longer signs in.** The password is accepted as before. The code step then shows „A bejelentkezés most nem sikerült. Próbáld újra később!” for every code that the app shows, and trying again does not help. It does not count as a failed sign-in.
- **A recovery code still signs in** („Helyreállító kódot használok”). On „Fiókom” the person then turns two-factor sign-in off with the password and another recovery code, and turns it on again, which gives a new key for the app and ten new recovery codes. That takes two unused recovery codes, or one for somebody who is still signed in.
- **Without enough recovery codes**, an account manager resets the account's two-factor sign-in ([ADR 0078](0078-two-factor-sign-in-reset-only-for-others-with-no-more-rights.md)). The person signs in with the password alone and turns it on again.
- **A script** that signs in with the app's code (ADR 0006 §3) gets `500` until its account has enrolled again. It cannot send a recovery code.
- **A set-up that was started and not confirmed** cannot be confirmed any more. The person starts it again.

### 3. What an operator does

1. Tell everybody who has two-factor sign-in on what will happen and what to do (section 2), because the message at the sign-in does not say it. An account's page in „Felhasználók” shows whether it is on.
2. Make sure that somebody with the `admin` role can sign in after the change, with recovery codes at hand or with two-factor sign-in off, because nobody can reset their own (ADR 0078 §1). If nobody can, the `create_account` task makes a new admin (`AGENTS.md`, "The first account").
3. Put the new value in place of the old one in 1Password, refresh the Secret and restart backend3 ([ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §11).
4. Reset the accounts of those who cannot help themselves, each only once it is certain that the person asks for it.
5. Follow the activity log: an account that has enrolled again has a new „Kétlépcsős azonosítás bekapcsolása” entry.

The commands belong in the private operations runbook.

### 4. What this amends

| Amended text | Change |
|---|---|
| ADR 0006 §6, "Key rotation": "A later rotation runs a re-encrypt task that decrypts every stored secret with the old key and encrypts it with the new key in one transaction; the runbook describes the procedure." | No such task: sections 1 to 3. |

The other sentences of that row and everything else in ADR 0006 hold. The content MAC key is another key and keeps its own procedure, with a previous key ([editor.md](../editor.md) §8.3).

## Consequences

- Positive: nothing is built and tested for a change that may never come. The settings hold one second factor key, so an old key is never kept beside a new one.
- Negative:
  - after a new key, no app's code signs in until its account has enrolled again, and everybody with two-factor sign-in on has to act;
  - the sign-in's message says "try again later" and not what to do, so people depend on being told (section 3, step 1);
  - between a reset, or turning it off, and the new enrolment, the password alone signs in;
  - each try with an app's code is a `500` with an error in the log, which counts for the hub's alert on server errors ([ADR 0112](0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §4).
- Follow-up work:
  - in this ADR's PR: the Status line of ADR 0006, both ADR indexes, the overview's ADR paragraph and the comment of `KEY_INFO` in `src/domain/totp_secret.rs`;
  - in website_k8s: the comment that still names the task is corrected.
- What must be true in code and tests: nothing new. The tests already hold that a secret does not decrypt under another key, that a stored secret that cannot be used is an error that writes nothing, and that a reset clears such a secret without reading it (`src/domain/totp_secret.rs`, `tests/models/users_two_factor.rs`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Build the task, with the old and the new key set side by side during a change | third decision register D383 | Not chosen: "Yes, without the task". After a leak the old secrets are no longer safe, so encrypting them again would not spare anybody the new enrolment. |

## References

- research: DECISIONS R87 (D383), the answer of 2026-12-23; research: third decision register D383 (the question, its context and the options)
- Amends: [ADR 0006](0006-admin-authentication-and-account-lifecycle.md) §6
- Related: [ADR 0078](0078-two-factor-sign-in-reset-only-for-others-with-no-more-rights.md) (the reset); [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §11 (where the key's value lives and how a new one reaches backend3); [ADR 0112](0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §4; [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); [parity.md](../parity.md) NEW-09
