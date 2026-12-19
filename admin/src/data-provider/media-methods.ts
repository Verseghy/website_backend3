/**
 * The data provider's methods for the rename and the move of a file or a
 * folder of the media library, and for the posts and pages that name one
 * (ADR 0015 §5, "Rename, move" and "References"; parity FILE-01): their
 * names and types. ra-core has no method for either: a rename changes the
 * record's id, which is its path, and the references are no resource of
 * their own. They are apart from their handlers
 * (`src/resources/media/media-handlers.ts`) because `./data-provider.ts`,
 * which a handler's module needs, lists them.
 *
 * The dialogs of „Átnevezés” and „Áthelyezés” read the references when they
 * open, so that they warn with the places of the moment: „Ez a fájl N helyen
 * szerepel.” Release 1 rewrites no link.
 */
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaMoveRequest } from "@/bindings/MediaMoveRequest"
import type { MediaReferenceResponse } from "@/bindings/MediaReferenceResponse"
import type { MediaRenameRequest } from "@/bindings/MediaRenameRequest"

/** The names of the methods. */
export const MEDIA_METHODS = [
  "getMediaReferences",
  "renameMedia",
  "moveMedia",
] as const

/** What {@link MediaMethods.getMediaReferences} takes. */
export interface MediaReferencesParams {
  /** The path of the file or folder, such as `uploads/posts/a.jpg`. */
  readonly path: string
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link MediaMethods.renameMedia} takes. */
export interface RenameMediaParams {
  /** The entry and its new name. */
  readonly data: MediaRenameRequest
}

/** What {@link MediaMethods.moveMedia} takes. */
export interface MoveMediaParams {
  /** The entry and the folder it goes into. */
  readonly data: MediaMoveRequest
}

/** The methods; they reject as every call of the provider does. */
export interface MediaMethods {
  /**
   * The posts and pages, live and in the trash, whose body names the file,
   * or for a folder a file in it, by its address raw or percent-encoded.
   * Writes nothing. The server answers `404 not_found` for an entry that is
   * not there and asks for `manage media`.
   */
  getMediaReferences: (
    resource: string,
    params: MediaReferencesParams
  ) => Promise<{ data: MediaReferenceResponse[] }>
  /**
   * Renames the file or folder in its folder and answers it under its new
   * path. A file keeps its extension; no link to it is rewritten.
   */
  renameMedia: (
    resource: string,
    params: RenameMediaParams
  ) => Promise<{ data: MediaEntryResponse }>
  /**
   * Moves the file or folder into another folder under its own name and
   * answers it under its new path; no link to it is rewritten.
   */
  moveMedia: (
    resource: string,
    params: MoveMediaParams
  ) => Promise<{ data: MediaEntryResponse }>
}
