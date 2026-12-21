/**
 * What this page's own saves stored as a record's rich-text body, a post's
 * or a page's, which the record's form shows after the save instead of
 * reading the body again (editor.md §4.5, "As built"; §7.7).
 *
 * Why it exists: the form reads the stored body through `serve_content`
 * (`GET /<resource>/{id}/content`) for each version of the record that it
 * shows, because a save of another tab or another person may have changed
 * it. A save of the page itself moves the version on too, but it already
 * knows the body that it stored, byte for byte:
 *
 * - **A save that sent a body** stored it as the sanitiser wrote it: the sent
 *   body itself, unless the answer carries the drift canary, `normalized`,
 *   whose `content` is the body as stored (ADR 0013 §5). A read of the saved
 *   version would serve those same bytes, because the save tagged them under
 *   the current policy (editor.md §8.2).
 * - **A save that sent no body** left the stored one byte for byte
 *   (`PostEditRequest`, `PageEditRequest`), and the server stored it only
 *   because no other save came in after the version that the form's values
 *   are based on (ADR 0064): the body is the one that the form read for that
 *   version.
 * - **A save over a newer version on purpose** („Mentés így is”) that sent
 *   no body kept the body of the other save, which the form has not read:
 *   that body is read.
 *
 * A read after the first two would answer what the page already holds, keep
 * the editor read only while it runs, and still be under way when the editor
 * moves on: it could even find the record gone. So the update handler of a
 * resource with a body notes what the stored save left ({@link noteSavedBody},
 * `./content-handlers.ts`), and the body read of the form takes the note of
 * the version that it is about to read ({@link knownBody},
 * `src/resources/RecordBody.tsx`). The handler notes before ra-core hears of
 * the save, so the note is there when the form first shows the saved
 * version.
 *
 * The saved version is read after all whenever the form does not know its
 * body: after the third kind of save, after a canary whose `content` cannot
 * be read (the server changed the body, but the page does not know how),
 * and after a save that sent no body while the body of its basis was not
 * read (its read still under way, or failed).
 *
 * A note serves only a form that has shown a body, as the form that made the
 * save has ({@link knownBody} takes none without it). A form that opens,
 * also on a record that this page saved before, reads the body, as the edit
 * page always does when it opens: what `serve_content` answers may have
 * changed since, for example to a refusal under a newer policy (editor.md
 * §8.2).
 *
 * So only the page's last save is noted, under its resource and its id: a
 * post and a page may have the same id. The form takes the note as soon as
 * it shows the save's version, before its next save can start, and one edit
 * page shows one record. The page holds at most one stored body this way.
 * The note is the page's, in memory, as the notes of its own saves are
 * (`./stale-save.ts`): each tab has its own, and a sign-in on the sign-in
 * page forgets it ({@link forgetSavedBodies}).
 */
import type { ContentResponse } from "@/bindings/ContentResponse"
import { isVersion } from "@/data-provider/stale-save"

/** What a stored save left as its record's body. */
export type SavedBody =
  | {
      /** The save sent a body, or the server says what it stored. */
      readonly kind: "written"
      /** The body as stored: as sent, or the canary's `content`. */
      readonly content: string
    }
  | {
      /** The save sent no body and overwrote no other save. */
      readonly kind: "kept"
      /**
       * The version that the form's values were based on: the body is the
       * one that the form read for it.
       */
      readonly basis: string
    }

/** What {@link savedBodyOf} takes: what one stored update sent and got. */
export interface StoredUpdate {
  /** The body that the update sent, `undefined` when it sent none. */
  readonly sent: string | undefined
  /**
   * The `content` of the answer's drift canary: `undefined` when the answer
   * carries none, as it does when the server stored the sent body as it
   * was, and `null` for a canary whose `content` could not be read.
   */
  readonly normalized: string | null | undefined
  /** The version that the form's values were based on. */
  readonly basis: string
  /**
   * Whether the update saved over a newer version on purpose („Mentés így
   * is”, ADR 0064).
   */
  readonly overwrite: boolean
}

/**
 * What a stored update left as its record's body (the module documentation
 * says why each is so).
 *
 * @param update - see {@link StoredUpdate}.
 * @returns `written` with the stored body for an update that sent one, or
 *   whose answer names the stored body; `kept` with the basis for one that
 *   sent none and overwrote nothing; `undefined` for one that sent none over
 *   another save, whose body the page has not read, and for one whose
 *   canary could not be read: the server changed the body, but the page
 *   does not know how.
 */
export function savedBodyOf(update: StoredUpdate): SavedBody | undefined {
  const { sent, normalized, basis, overwrite } = update
  if (normalized === null) {
    return undefined
  }
  // The canary names the body as stored, whatever was sent.
  const content = normalized ?? sent
  if (content !== undefined) {
    return { kind: "written", content }
  }
  return overwrite ? undefined : { kind: "kept", basis }
}

/** The body that the form read or took for one version of its record. */
export interface ReadBody {
  /** The version of the record that the body is of. */
  readonly version: string
  /** The answer of the body's read, or the body that a save stored. */
  readonly body: ContentResponse
}

/**
 * The body of a record's version that the form knows without a read.
 *
 * @param saved - the note of the save that stored the version, if any
 *   ({@link savedBodyAt}).
 * @param read - the body that the form read or took last, with its version;
 *   `undefined` for a form that has shown no body yet. Such a form has made
 *   no save that a note could come from: it is opening, or its first read
 *   is under way or failed, and it reads the body (the module documentation
 *   says why).
 * @returns `undefined` for a form that has shown no body, which reads it; a
 *   `written` body without a refusal (the server stored it, so it did not
 *   refuse it); the last body for a `kept` one when it is of the save's
 *   basis; and `undefined` otherwise, for which the body is read.
 */
export function knownBody(
  saved: SavedBody | undefined,
  read: ReadBody | undefined
): ContentResponse | undefined {
  if (saved === undefined || read === undefined) {
    return undefined
  }
  if (saved.kind === "written") {
    return { content: saved.content }
  }
  return read.version === saved.basis ? read.body : undefined
}

/**
 * The page's last stored save of a record with a body: its resource, the
 * record, the version that the save answered, and its note.
 */
let last:
  | {
      readonly resource: string
      readonly id: number
      readonly version: string
      readonly body: SavedBody
    }
  | undefined

/**
 * Checks the resource, the record's id and the version of a note.
 *
 * @param caller - the function's name, for the message.
 * @param resource - the ra-core resource name, such as `posts`.
 * @param id - the record's id.
 * @param version - the record's version.
 * @throws {TypeError} when `resource` is empty, `id` is no positive whole
 *   number or `version` no version (`isVersion`): such a note could never
 *   match a read.
 */
function checkKey(
  caller: string,
  resource: string,
  id: number,
  version: string
): void {
  if (resource === "") {
    throw new TypeError(
      `${caller} expects the record's resource name, such as "posts"; got an empty text.`
    )
  }
  if (!Number.isSafeInteger(id) || id < 1) {
    throw new TypeError(
      `${caller} expects the record's id as a positive whole number; got ${String(id)}.`
    )
  }
  if (!isVersion(version)) {
    throw new TypeError(
      `${caller} expects the record's version as a non-empty text; got ${JSON.stringify(version)}.`
    )
  }
}

/**
 * Notes what the page's last stored save of a record left as its body, in
 * place of the note of its save before, whichever record that was.
 *
 * @param resource - the ra-core resource name of the record, such as
 *   `posts` or `pages`.
 * @param id - the record's id.
 * @param version - the version that the save answered.
 * @param body - the note, from {@link savedBodyOf}; `undefined` for a body
 *   that the page does not know, which leaves no note at all: the page's
 *   last save is then one whose version is read.
 * @throws {TypeError} when `resource`, `id` or `version` cannot name a
 *   record's version.
 */
export function noteSavedBody(
  resource: string,
  id: number,
  version: string,
  body: SavedBody | undefined
): void {
  checkKey("noteSavedBody", resource, id, version)
  last = body === undefined ? undefined : { resource, id, version, body }
}

/**
 * The note of the save that stored one version of a record.
 *
 * @param resource - the ra-core resource name of the record.
 * @param id - the record's id.
 * @param version - the version that the form is about to read the body for.
 * @returns the note, or `undefined` when the page's last save did not
 *   answer that version of that record, or left no note.
 * @throws {TypeError} when `resource`, `id` or `version` cannot name a
 *   record's version.
 */
export function savedBodyAt(
  resource: string,
  id: number,
  version: string
): SavedBody | undefined {
  checkKey("savedBodyAt", resource, id, version)
  return last?.resource === resource &&
    last.id === id &&
    last.version === version
    ? last.body
    : undefined
}

/**
 * Forgets the note of {@link noteSavedBody}: for a sign-in on the sign-in
 * page, which starts afresh (`admin/CLAUDE.md`, "One sign-out").
 */
export function forgetSavedBodies(): void {
  last = undefined
}
