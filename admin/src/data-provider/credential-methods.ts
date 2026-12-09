/**
 * The data provider's method for the credentials that are issued for another
 * account (ADR 0006 §5): its name and type. ra-core has no method for it, so it
 * is backend3's own; it is apart from its handler
 * (`src/resources/users/user-handlers.ts`) because `./data-provider.ts`, which
 * a handler's module needs, lists it.
 */
import type { Identifier } from "ra-core"

import type { ResetLinkResponse } from "@/bindings/ResetLinkResponse"

/** The names of the methods. */
export const CREDENTIAL_METHODS = ["issueResetLink"] as const

/** What {@link CredentialMethods.issueResetLink} takes. */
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
}
