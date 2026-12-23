/**
 * The data provider's methods for a record's rich-text body as the editor
 * loads it (editor.md §8.2, ADR 0108) and for the images that it uploads into
 * the body (§10.1, ADR 0015 §5): their names and types. ra-core has no method
 * for either, so they are backend3's own; they are apart from their handlers
 * (`./content-handlers.ts`, which the posts and the pages register) because
 * `./data-provider.ts`, which a handler's module needs, lists them.
 *
 * The record's own answer carries no body, so the list and the record keep
 * one shape; the body editor reads it from `GET /<resource>/{id}/content`.
 * An uploaded image changes no record: it is a file of the media library in
 * the record's folder until a save stores a body that names it.
 */
import type { Identifier } from "ra-core"

import type { ContentResponse } from "@/bindings/ContentResponse"
import type { EditorImageResponse } from "@/bindings/EditorImageResponse"

/** The names of the methods. */
export const CONTENT_METHODS = ["getContent", "uploadEditorImage"] as const

/** What {@link ContentMethods.getContent} takes. */
export interface ContentParams {
  /** The record. */
  readonly id: Identifier
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link ContentMethods.uploadEditorImage} takes. */
export interface EditorImageParams {
  /** The record whose body gets the image. */
  readonly id: Identifier
  /** The image, sent under its own name. */
  readonly file: File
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
  /**
   * Stores an image in the folder of a live record,
   * `uploads/<resource>/<id>/`, optimised, under its own name or a numbered
   * one when that is taken, and answers the address for the body and the
   * size of the stored pixels. Asks for `manage media` beside the permission
   * to change the record.
   */
  uploadEditorImage: (
    resource: string,
    params: EditorImageParams
  ) => Promise<{ data: EditorImageResponse }>
}
