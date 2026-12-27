/**
 * The data provider's methods for the rename and the move of a file or a
 * folder of the media library, and for the records that name one (ADR 0015
 * §5, "Rename, move" and "References"; parity FILE-01): their names and
 * types. ra-core has no method for either: a rename changes the record's id,
 * which is its path, and the references are no resource of their own. They
 * are apart from their handlers (`src/resources/media/media-handlers.ts`)
 * because `./data-provider.ts`, which a handler's module needs, lists them.
 *
 * The dialogs of „Átnevezés”, „Áthelyezés” and „Törlés” read the references
 * when they open, so that they warn with the places of the moment, „Ez a
 * fájl N helyen szerepel.”, or say that a record keeps the file. The delete
 * of several entries reads theirs in one request, `getManyMediaReferences`,
 * for which the server reads its records once. Release 1 rewrites no link.
 *
 * The delete of entries is here too (ADR 0111, ADR 0110): ra-core's
 * `delete` and `deleteMany` take a record's id and answer the record, while
 * a deleted entry gets a trash id of its own, and a refused one leaves the
 * others' delete as it is. The media trash, „Lomtár”, is the `media` list
 * with the `trash` filter, and the steps of a trashed item are the generic
 * trash methods of the `media` resource (`restore`, `purge`, `restoreMany`;
 * `./trash-methods.ts`), which take that trash id.
 */
import type { ReceivedErrorEnvelope } from "@/api/error-envelope"
import type { MediaDeleteResult } from "@/bindings/MediaDeleteResult"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaMoveRequest } from "@/bindings/MediaMoveRequest"
import type { MediaReferenceResponse } from "@/bindings/MediaReferenceResponse"
import type { MediaReferencesResult } from "@/bindings/MediaReferencesResult"
import type { MediaRenameRequest } from "@/bindings/MediaRenameRequest"

/** The names of the methods. */
export const MEDIA_METHODS = [
  "getMediaReferences",
  "getManyMediaReferences",
  "renameMedia",
  "moveMedia",
  "deleteMedia",
] as const

/** What {@link MediaMethods.deleteMedia} takes. */
export interface DeleteMediaParams {
  /** The entries' paths, 1 to 100, deleted in this order. */
  readonly paths: readonly string[]
}

/**
 * What a delete did with one path: the `MediaDeleteResult` binding, whose
 * refusal may have a code that this build does not know.
 */
export interface MediaDeleteOutcome extends Omit<MediaDeleteResult, "refusal"> {
  /** Why the entry was left where it was, or `null` when it was deleted. */
  readonly refusal: ReceivedErrorEnvelope | null
}

/** What {@link MediaMethods.getMediaReferences} takes. */
export interface MediaReferencesParams {
  /** The path of the file or folder, such as `uploads/posts/a.jpg`. */
  readonly path: string
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link MediaMethods.getManyMediaReferences} takes. */
export interface ManyMediaReferencesParams {
  /** The paths of the files and folders, 1 to 100. */
  readonly paths: readonly string[]
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/**
 * The records that name one path of several, or why it has no list: the
 * `MediaReferencesResult` binding, whose refusal may have a code that this
 * build does not know.
 */
export interface MediaReferencesOutcome extends Omit<
  MediaReferencesResult,
  "refusal"
> {
  /** Why the path has no list, or `null` when it has one. */
  readonly refusal: ReceivedErrorEnvelope | null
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
   * The records, live and in the trash, that name the file, or for a folder
   * a file in it: the Diáktoll issues and partner banners that keep it where
   * it is (`blocks`), and what only links to it, by its address raw or
   * percent-encoded: posts, pages, menu items, notices, partner banners by
   * the link behind them, and events. A banner may be both, and comes twice
   * then. Writes nothing. The server answers
   * `404 not_found` for an entry that is not there and asks for
   * `manage media`.
   */
  getMediaReferences: (
    resource: string,
    params: MediaReferencesParams
  ) => Promise<{ data: MediaReferenceResponse[] }>
  /**
   * The same for each of several files and folders, in one request, one
   * outcome per path, in their order: its records, or its refusal, such as
   * `not_found` for an entry that somebody else has deleted, which leaves
   * the others their records. Writes nothing.
   */
  getManyMediaReferences: (
    resource: string,
    params: ManyMediaReferencesParams
  ) => Promise<{ data: MediaReferencesOutcome[] }>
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
  /**
   * Moves the files and folders into the media trash, a folder whole, each
   * on its own, and answers what became of each, in their order: its trash
   * id, or the refusal that left it where it was, such as a Diáktoll issue
   * that names the file. Nothing rewrites the records that link to an
   * entry; the dialog warns of them first.
   */
  deleteMedia: (
    resource: string,
    params: DeleteMediaParams
  ) => Promise<{ data: MediaDeleteOutcome[] }>
}
