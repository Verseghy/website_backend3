/**
 * The version that a save of an existing record is based on, and the saves of
 * this page that moved a record on (ADR 0064; research: DECISIONS R49 (D211)).
 *
 * Why it exists: two people may have one record open, and the second save
 * would silently replace the first. So every answer of a record carries its
 * `version` (the record's `updated_at`, an opaque text compared only for
 * equality), and every update, image upload and state step sends back the
 * version that the editor's values are based on. The server refuses a save
 * over a version that changed meanwhile (`409 record_changed`, nothing
 * written), unless the save says `overwrite: true`: the editor saw the notice
 * and chose „Mentés így is”.
 *
 * What the form's values are based on is decided by the form
 * (`src/resources/stale-save/StaleSaveScope.tsx`), which hands it to the write
 * handlers in the `data` of ra-core's save ({@link withSaveBasis}).
 *
 * Why the page notes its own saves: one save of a form may be several
 * requests, an image upload or a gallery's files first and then the texts,
 * and each moves the record's version on. The next request of the same save,
 * and the next save of a form whose texts were refused after its upload, are
 * still based on the version that the form read; they must not be refused
 * for what this page did itself. So each request that the server stored is
 * noted here, from the version it was based on to the version it answered
 * ({@link noteOwnSave}), and the next request is based on the end of that
 * chain ({@link ownVersion}). A save of another tab or another person is
 * never noted, so it is never taken for one of this page's own. The notes are
 * the page's, in memory: each tab has its own, as it should, and a sign-in on
 * the sign-in page forgets them ({@link forgetOwnSaves}).
 */
import { HttpError } from "ra-core"

import type { VersionRequest } from "@/bindings/VersionRequest"

/** The error code of a save over a version that changed meanwhile. */
export const RECORD_CHANGED = "record_changed"

/** The key of {@link SaveBasis} in the `data` of ra-core's save. */
export const SAVE_BASIS = "@basedOn"

/** What a save of an existing record is based on. */
export interface SaveBasis {
  /** The version of the record that the form's values are based on. */
  readonly version: string
  /**
   * `true` when the editor chose to save over a newer version on purpose
   * („Mentés így is”).
   */
  readonly overwrite: boolean
}

/**
 * The `data` of an ra-core save, with the {@link SaveBasis} that its values
 * are based on under {@link SAVE_BASIS}.
 *
 * Why in the data and not in the save's `meta`: ra-core 5.15.6 keys the
 * cached record that a stored update replaces by the update's `meta`, so a
 * save with a `meta` of its own would leave the edit page's record, its
 * title and its version, as they were before the save. The data is what
 * ra-core hands to the data provider and nowhere else (the cache takes the
 * server's answer, the mode being `pessimistic`). No field has the key, a
 * field's name being `snake_case`, so no `toRequest` sends it, as with the
 * loaded revision (`./loaded-revision.ts`).
 *
 * @param data - the form's values.
 * @param basis - see {@link SaveBasis}.
 * @returns a copy of `data` with the basis.
 */
export function withSaveBasis(
  data: Readonly<Record<string, unknown>>,
  basis: SaveBasis
): Record<string, unknown> {
  return { ...data, [SAVE_BASIS]: basis }
}

/**
 * Reads the {@link SaveBasis} of an update's data.
 *
 * @param data - the `data` of ra-core's `update` params, of any shape.
 * @returns the basis, or `undefined` when `data` has none that can be read.
 */
export function readSaveBasis(data: unknown): SaveBasis | undefined {
  if (typeof data !== "object" || data === null) {
    return undefined
  }
  const basis: unknown = (data as Record<string, unknown>)[SAVE_BASIS]
  if (typeof basis !== "object" || basis === null) {
    return undefined
  }
  const { version, overwrite } = basis as Record<string, unknown>
  return isVersion(version) && typeof overwrite === "boolean"
    ? { version, overwrite }
    : undefined
}

/**
 * Whether a value can be a record's version: a text that is not empty. The
 * admin never reads anything else into it.
 *
 * @param value - any value, such as a member of a JSON answer.
 * @returns `true` for a version.
 */
export function isVersion(value: unknown): value is string {
  return typeof value === "string" && value !== ""
}

/**
 * Whether a rejection is the server's refusal of a save over a version that
 * changed meanwhile.
 *
 * @param error - the rejection of a save, of any kind.
 * @returns `true` for an `HttpError` of status `409` whose envelope has the
 *   code `record_changed`.
 */
export function isRecordChanged(error: unknown): boolean {
  return (
    error instanceof HttpError &&
    error.status === 409 &&
    typeof error.body === "object" &&
    error.body !== null &&
    (error.body as Record<string, unknown>).error === RECORD_CHANGED
  )
}

/**
 * The saves of this page that the server stored: per record, the version each
 * one was based on and the version it answered.
 */
const ownSaves = new Map<string, Map<string, string>>()

/**
 * The key of a record in {@link ownSaves}.
 *
 * @param path - the resource's path below the API's base, `/posts` for
 *   example.
 * @param id - the record's id.
 * @returns the key.
 */
function recordKey(path: string, id: number): string {
  return `${path}/${String(id)}`
}

/**
 * Notes that a request of this page, based on version `from`, was stored and
 * answered version `to`.
 *
 * @param path - the resource's path below the API's base, `/posts` for
 *   example.
 * @param id - the record's id.
 * @param from - the version that the request sent.
 * @param to - the version of the answer.
 * @throws {TypeError} when `path` does not start with `/`, `id` is no
 *   positive whole number, or either version is no text: such a note could
 *   never match a save.
 */
export function noteOwnSave(
  path: string,
  id: number,
  from: string,
  to: string
): void {
  if (!path.startsWith("/")) {
    throw new TypeError(
      `noteOwnSave expects the resource's path below the API's base, starting with "/"; got ${JSON.stringify(path)}.`
    )
  }
  if (!Number.isSafeInteger(id) || id < 1) {
    throw new TypeError(
      `noteOwnSave expects the record's id as a positive whole number; got ${String(id)}.`
    )
  }
  if (!isVersion(from) || !isVersion(to)) {
    throw new TypeError(
      `noteOwnSave expects two versions as non-empty texts; got ${JSON.stringify(from)} and ${JSON.stringify(to)}.`
    )
  }
  if (from === to) {
    return
  }
  const key = recordKey(path, id)
  const moves = ownSaves.get(key) ?? new Map<string, string>()
  moves.set(from, to)
  ownSaves.set(key, moves)
}

/**
 * The version that a request of this page sends when its form's values are
 * based on `version`: the end of the chain of this page's own saves of the
 * record that starts there, or `version` itself when none does.
 *
 * @param path - the resource's path below the API's base.
 * @param id - the record's id.
 * @param version - the version that the form's values are based on.
 * @returns the version to send.
 */
export function ownVersion(path: string, id: number, version: string): string {
  const moves = ownSaves.get(recordKey(path, id))
  let current = version
  // Each version is passed once: a chain that came back to one would be
  // followed for ever. It cannot, since every save answers a new instant,
  // but a wrong answer must not hang the page.
  const seen = new Set([current])
  for (;;) {
    const next = moves?.get(current)
    if (next === undefined || seen.has(next)) {
      return current
    }
    seen.add(next)
    current = next
  }
}

/**
 * Forgets every note of {@link noteOwnSave}: for a sign-in on the sign-in
 * page, which starts afresh (`admin/CLAUDE.md`, "One sign-out").
 */
export function forgetOwnSaves(): void {
  ownSaves.clear()
}

/**
 * The requests of one save of an existing record, in their order: each is
 * based on what the one before it stored.
 *
 * The first request that the server stores carries `overwrite` when the
 * editor chose it; the ones after it are based on this save's own answers,
 * so a save that comes in between is a new conflict, which the editor has
 * not seen, and is refused.
 */
export class SaveSteps {
  /** The resource's path below the API's base. */
  readonly #path: string
  /** The record's id. */
  readonly #id: number
  /** What the form's values are based on. */
  readonly #version: string
  /** Whether the next request still overwrites on purpose. */
  #overwrite: boolean

  /**
   * @param path - the resource's path below the API's base, `/posts` for
   *   example.
   * @param id - the record's id.
   * @param basis - what the form's values are based on.
   */
  constructor(path: string, id: number, basis: SaveBasis) {
    this.#path = path
    this.#id = id
    this.#version = basis.version
    this.#overwrite = basis.overwrite
  }

  /**
   * What the next request sends: as an update's members, or as an upload's
   * `fields` part.
   *
   * @returns the version, and `overwrite: true` while it applies.
   */
  next(): VersionRequest {
    const version = ownVersion(this.#path, this.#id, this.#version)
    return this.#overwrite ? { version, overwrite: true } : { version }
  }

  /**
   * Notes that the server stored a request that sent `sent`.
   *
   * @param sent - what the request sent, from {@link next}.
   * @param answered - the version of the record that the server answered.
   */
  stored(sent: VersionRequest, answered: string): void {
    noteOwnSave(this.#path, this.#id, sent.version, answered)
    this.#overwrite = false
  }
}
