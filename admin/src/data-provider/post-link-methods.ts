/**
 * The data provider's methods for a post's address outside the admin (parity
 * POS-H06, POS-H07; ADR 0018 §1.5): its names and types. ra-core has no method
 * for them, so they are backend3's own; they are apart from their handlers
 * (`src/resources/posts/post-handlers.ts`) because `./data-provider.ts`, which
 * a handler's module needs, lists them.
 *
 * A draft's address is its preview link, with which anybody reads the draft
 * without signing in, so the answers are kept only while the form that shows
 * them is open.
 */
import type { Identifier } from "ra-core"

import type { PostLinkResponse } from "@/bindings/PostLinkResponse"

/** The names of the methods. */
export const POST_LINK_METHODS = [
  "getPostLink",
  "regeneratePreviewToken",
] as const

/** What {@link PostLinkMethods.getPostLink} takes. */
export interface PostLinkParams {
  /** The post. */
  readonly id: Identifier
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link PostLinkMethods.regeneratePreviewToken} takes. */
export interface RegeneratePreviewTokenParams {
  /** The draft. */
  readonly id: Identifier
}

/** The methods; they reject as every call of the provider does. */
export interface PostLinkMethods {
  /**
   * The address at which the stored post can be seen on the public website:
   * a draft's preview link, `null` for a draft without an author, or a
   * published post's address. Writes nothing.
   */
  getPostLink: (
    resource: string,
    params: PostLinkParams
  ) => Promise<{ data: PostLinkResponse }>
  /**
   * Gives a draft a new preview token, which ends its old link, and answers
   * the new link. The server refuses a published post (`409 post.not_draft`).
   */
  regeneratePreviewToken: (
    resource: string,
    params: RegeneratePreviewTokenParams
  ) => Promise<{ data: PostLinkResponse }>
}
