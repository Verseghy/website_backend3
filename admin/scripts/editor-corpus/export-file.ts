/**
 * Reads the file that `backend3-cli task export_rich_text_bodies` writes
 * (`src/domain/rich_text_export.rs` at the repository root defines its form):
 * one line of JSON for each row of `posts` and `pages`, then a last line that
 * counts them.
 *
 * - **The lines are split at the byte 0x0A**, not with Node.js's `readline`,
 *   which also ends a line at U+2028 and U+2029: JSON leaves those two as they
 *   are, and a body may hold them.
 * - **A file that is not whole is refused**: one without its last line, one
 *   whose last line counts other rows than it holds, or one with something
 *   after it.
 * - **No error quotes the file.** `JSON.parse` puts a part of its input into
 *   its message, so a refusal names the number of the line and a fixed reason
 *   only.
 */
import { createReadStream } from "node:fs"

/** The name of the export's file in its directory (`BODIES_FILE` there). */
export const BODIES_FILE = "bodies.jsonl"

/** The tables with a body, which are also the names of the resources. */
export const RESOURCES = ["posts", "pages"] as const

/** One of {@link RESOURCES}. */
export type Resource = (typeof RESOURCES)[number]

/** One row of the export. */
export interface ExportedRow {
  /** The row's table. */
  readonly resource: Resource
  /** The row's id. */
  readonly id: number
  /** The policy version that its body was stored under, if any. */
  readonly policy: string | null
  /** The stored body; `null` for a row without one. */
  readonly body: string | null
}

/**
 * The longest line that is read, in bytes. The server stores bodies of at most
 * 8 MiB (editor.md §7.2, `max_output_bytes`), and JSON makes six bytes of a
 * control character at worst.
 */
export const MAX_LINE_BYTES = 64 * 1024 * 1024

/** An export that cannot be read. Its message holds nothing of the file. */
export class ExportError extends Error {}

/** The byte that ends a line. */
const LINE_FEED = 0x0a

/**
 * The lines of a file, without their line feeds.
 *
 * @param path - the file.
 * @throws {ExportError} for a file that cannot be read, a line over
 *   {@link MAX_LINE_BYTES}, and a file that does not end with a line feed.
 */
async function* lines(path: string): AsyncGenerator<Buffer> {
  let parts: Buffer[] = []
  let length = 0
  const stream: AsyncIterable<Buffer> = createReadStream(path)
  try {
    for await (const chunk of stream) {
      let start = 0
      for (
        let end = chunk.indexOf(LINE_FEED);
        end !== -1;
        end = chunk.indexOf(LINE_FEED, start)
      ) {
        parts.push(chunk.subarray(start, end))
        yield Buffer.concat(parts)
        parts = []
        length = 0
        start = end + 1
      }
      if (start < chunk.length) {
        parts.push(chunk.subarray(start))
        length += chunk.length - start
        if (length > MAX_LINE_BYTES) {
          throw new ExportError(
            "a line is longer than any that the task writes"
          )
        }
      }
    }
  } catch (error) {
    if (error instanceof ExportError) {
      throw error
    }
    // `ENOENT`, `EACCES`, ...: the system's fixed name of the failure.
    const code = (error as NodeJS.ErrnoException | null)?.code
    throw new ExportError(
      `the file ${BODIES_FILE} cannot be read (${code ?? "unknown error"})`
    )
  }
  if (length > 0) {
    throw new ExportError("the file breaks off in the middle of a line")
  }
}

/**
 * Whether a value is an object with exactly these members.
 *
 * @param value - a parsed JSON value.
 * @param keys - the names of the members, in the order of the file.
 */
function hasMembers(
  value: unknown,
  keys: readonly string[]
): value is Record<string, unknown> {
  return (
    typeof value === "object" &&
    value !== null &&
    Object.keys(value).join() === keys.join()
  )
}

/**
 * Whether a value is a count or an id that JavaScript holds exactly.
 *
 * @param value - a parsed JSON value.
 */
function isWhole(value: unknown): value is number {
  return Number.isSafeInteger(value)
}

/**
 * Reads one line.
 *
 * @param line - its bytes.
 * @returns the row, or the counts of the last line.
 * @throws {ExportError} with the reason alone; the caller adds the number.
 */
function readLine(line: Buffer): ExportedRow | Record<Resource, number> {
  let value: unknown
  try {
    // `fatal`: a byte that is no UTF-8 must not become U+FFFD, which would
    // then fail as if the editor had changed the body.
    const text = new TextDecoder("utf-8", {
      fatal: true,
      ignoreBOM: true,
    }).decode(line)
    value = JSON.parse(text)
  } catch {
    // The error's message quotes the line, so it goes no further.
    throw new ExportError("is not JSON in UTF-8")
  }
  if (hasMembers(value, ["end"])) {
    const { end } = value
    if (hasMembers(end, RESOURCES) && RESOURCES.every((r) => isWhole(end[r]))) {
      return end as Record<Resource, number>
    }
  }
  if (hasMembers(value, ["resource", "id", "policy", "body"])) {
    const { resource, id, policy, body } = value
    if (
      RESOURCES.some((name) => name === resource) &&
      isWhole(id) &&
      (policy === null || typeof policy === "string") &&
      (body === null || typeof body === "string")
    ) {
      if (body !== null && !body.isWellFormed()) {
        throw new ExportError(
          "holds an unpaired surrogate, which no text of the database has"
        )
      }
      return { resource: resource as Resource, id, policy, body }
    }
  }
  throw new ExportError("is neither a row nor the last line of an export")
}

/**
 * The rows of an export, in the order of the file, one at a time.
 *
 * @param path - the export's file.
 * @throws {ExportError} for a file that cannot be read, a line that is no
 *   row, and a file that is not whole, after the rows before it.
 */
export async function* readExport(path: string): AsyncGenerator<ExportedRow> {
  const read: Record<Resource, number> = { posts: 0, pages: 0 }
  let end: Record<Resource, number> | null = null
  let number = 0
  for await (const line of lines(path)) {
    number += 1
    if (end !== null) {
      throw new ExportError(`line ${number} stands after the last line`)
    }
    let value: ReturnType<typeof readLine>
    try {
      value = readLine(line)
    } catch (error) {
      const reason = error instanceof ExportError ? error.message : "is unread"
      throw new ExportError(`line ${number} ${reason}`)
    }
    if ("resource" in value) {
      read[value.resource] += 1
      yield value
    } else {
      end = value
    }
  }
  if (end === null) {
    throw new ExportError(
      `the file has no last line that counts its rows, so it was cut off (${number} lines read)`
    )
  }
  for (const resource of RESOURCES) {
    if (read[resource] !== end[resource]) {
      throw new ExportError(
        `the file holds ${read[resource]} rows of ${resource}, but its last line counts ${end[resource]}`
      )
    }
  }
}
