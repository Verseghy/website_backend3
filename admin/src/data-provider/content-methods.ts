/**
 * The data provider's method for a record's rich-text body as the editor
 * loads it (editor.md §8.2, ADR 0108): its name and types. ra-core has no
 * method for it, so it is backend3's own; it is apart from its handlers
 * (`./content-handlers.ts`, which the posts and the pages register) because
 * `./data-provider.ts`, which a handler's module needs, lists it.
 *
 * The record's own answer carries no body, so the list and the record keep
 * one shape; the body editor reads it from `GET /<resource>/{id}/content`.
 */
import type { Identifier } from "ra-core"

import type { ContentResponse } from "@/bindings/ContentResponse"

/** The names of the methods. */
export const CONTENT_METHODS = ["getContent"] as const

/** What {@link ContentMethods.getContent} takes. */
export interface ContentParams {
  /** The record. */
  readonly id: Identifier
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** The methods; they reject as every call of the provider does. */
export interface ContentMethods {
  /**
   * The record's body as the editor loads it: the stored bytes when the
   * server wrote them under the current policy, its sanitiser's copy
   * otherwise, `""` with the refusal's reason when the sanitiser refused
   * the stored body, and `null` for a record that never had one. Writes
   * nothing; a `503 server_busy` when the sanitiser had no place in time.
   */
  getContent: (
    resource: string,
    params: ContentParams
  ) => Promise<{ data: ContentResponse }>
}
