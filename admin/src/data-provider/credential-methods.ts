/**
 * The data provider's methods for the credentials that are issued for another
 * account (ADR 0006 §5), the one-time reset link and the temporary password:
 * their names and types. ra-core has no method for them, so they are
 * backend3's own; they are apart from their handlers
 * (`src/resources/users/user-handlers.ts`) because `./data-provider.ts`, which
 * a handler's module needs, lists them.
 */
import type { Identifier } from "ra-core"

import type { ResetLinkResponse } from "@/bindings/ResetLinkResponse"
import type { TemporaryPasswordResponse } from "@/bindings/TemporaryPasswordResponse"

/** The names of the methods. */
export const CREDENTIAL_METHODS = [
  "issueResetLink",
  "issueTemporaryPassword",
] as const

/** What each method of {@link CredentialMethods} takes. */
export interface IssueCredentialParams {
  /** The account that gets the credential. */
  readonly id: Identifier
}

/** The methods; they reject as every call of the provider does. */
export interface CredentialMethods {
  /**
   * Issues a one-time reset link for an account. It voids the account's
   * earlier unused link and ends its sessions. The answer is the only one
   * that ever holds the link, so it is never cached.
   */
  issueResetLink: (
    resource: string,
    params: IssueCredentialParams
  ) => Promise<{ data: ResetLinkResponse }>
  /**
   * Issues a temporary password for an account. It replaces the account's
   * password, voids its unused reset links and ends its sessions; the
   * password opens only the forced password change. The answer is the only
   * one that ever holds the password, so it is never cached.
   */
  issueTemporaryPassword: (
    resource: string,
    params: IssueCredentialParams
  ) => Promise<{ data: TemporaryPasswordResponse }>
}
