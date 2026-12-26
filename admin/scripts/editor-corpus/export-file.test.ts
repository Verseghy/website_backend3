// @vitest-environment node
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

import { afterAll, beforeAll, describe, expect, it } from "vitest"

import type { ExportedRow } from "./export-file"
import {
  BODIES_FILE,
  ExportError,
  MAX_LINE_BYTES,
  readExport,
} from "./export-file"

/** Text that stands for a piece of a body: no error may hold it. */
const MARKER = "Titkos-Piszkozat-7f3a"

/** A row as the task writes it. */
const ROW = `{"resource":"posts","id":1,"policy":"content-v3","body":"<p>${MARKER}</p>"}`

/** The last line for that row alone. */
const END = '{"end":{"posts":1,"pages":0}}'

let directory: string

beforeAll(() => {
  directory = mkdtempSync(join(tmpdir(), "editor-corpus-export-"))
})

afterAll(() => rmSync(directory, { recursive: true }))

/** The rows of a file with this content. */
async function rowsOf(content: string | Buffer): Promise<ExportedRow[]> {
  const file = join(directory, BODIES_FILE)
  writeFileSync(file, content)
  const rows: ExportedRow[] = []
  for await (const row of readExport(file)) {
    rows.push(row)
  }
  return rows
}

/** The message with which a file is refused. */
async function refusal(content: string | Buffer): Promise<string> {
  const error: unknown = await rowsOf(content).then(
    () => null,
    (thrown: unknown) => thrown
  )
  expect(error).toBeInstanceOf(ExportError)
  return (error as ExportError).message
}

describe("readExport", () => {
  it("reads every row as it was written", async () => {
    const rows: ExportedRow[] = [
      {
        resource: "posts",
        id: 3,
        policy: "content-v3",
        // Not a line end in this file: U+2028, U+2029, U+0085 and a CR. An
        // escape as text stays text, and a pair of surrogates one character.
        body: '<p>a\u{2028}b\u{2029}c\u{85}d\r\n"\\u0000 \\ud800" 😀\u{1}</p>',
      },
      { resource: "posts", id: 4, policy: null, body: null },
      { resource: "pages", id: 1, policy: "content-v2", body: "" },
    ]
    const lines = rows.map((row) => JSON.stringify(row))
    expect(
      await rowsOf([...lines, '{"end":{"posts":2,"pages":1}}', ""].join("\n"))
    ).toEqual(rows)
  })

  it("reads a body of several hundred kilobytes", async () => {
    // Longer than one chunk of the file, with a character across its edge.
    const body = `<p>${"árvíztűrő ".repeat(60_000)}</p>`
    const row = { resource: "posts", id: 1, policy: "content-v3", body }
    const [read] = await rowsOf(`${JSON.stringify(row)}\n${END}\n`)
    expect(read?.body === body).toBe(true)
  })

  it("reads an export of an empty database", async () => {
    expect(await rowsOf('{"end":{"posts":0,"pages":0}}\n')).toEqual([])
  })

  it.each([
    ["an empty file", "", "no last line"],
    ["no last line", `${ROW}\n`, "no last line that counts its rows"],
    ["a line cut off", `${ROW}\n${ROW.slice(0, 60)}`, "middle of a line"],
    ["a last line without its end", `${ROW}\n${END}`, "middle of a line"],
    [
      "rows missing",
      `${ROW}\n{"end":{"posts":2,"pages":0}}\n`,
      "holds 1 rows of posts, but its last line counts 2",
    ],
    [
      "rows of the other table",
      `${ROW}\n{"end":{"posts":0,"pages":1}}\n`,
      "holds 1 rows of posts, but its last line counts 0",
    ],
    [
      "a row after the end",
      `${ROW}\n${END}\n${ROW}\n`,
      "line 3 stands after the last line",
    ],
    ["no JSON", `<p>${MARKER}</p>\n${END}\n`, "line 1 is not JSON in UTF-8"],
    ["an empty line", `${ROW}\n\n${END}\n`, "line 2 is not JSON in UTF-8"],
    [
      "another table",
      `${ROW.replace("posts", MARKER)}\n${END}\n`,
      "line 1 is neither a row",
    ],
    [
      "an id that JavaScript does not hold",
      `${ROW.replace(":1,", ":9007199254740993,")}\n${END}\n`,
      "line 1 is neither a row",
    ],
    [
      "a member too many",
      `${ROW.replace("{", `{"title":"${MARKER}",`)}\n${END}\n`,
      "line 1 is neither a row",
    ],
    [
      "a body that is no text",
      `${ROW.replace(/"<p>.*"/, `["${MARKER}"]`)}\n${END}\n`,
      "line 1 is neither a row",
    ],
    [
      "counts that are none",
      `${ROW}\n{"end":{"posts":"1","pages":0}}\n`,
      "line 2 is neither a row",
    ],
    [
      "an unpaired surrogate",
      `${ROW.replace("<p>", "<p>\\ud800")}\n${END}\n`,
      "line 1 holds an unpaired surrogate",
    ],
  ])("refuses a file with %s and quotes nothing", async (_, content, words) => {
    const message = await refusal(content)
    expect(message).toContain(words)
    expect(message).not.toContain(MARKER)
  })

  it("refuses bytes that are no UTF-8", async () => {
    const line = Buffer.from(`${ROW}\n${END}\n`)
    line[line.indexOf(MARKER)] = 0xff
    expect(await refusal(line)).toBe("line 1 is not JSON in UTF-8")
  })

  it("names a file that is not there by the system's code", async () => {
    const reading = readExport(join(directory, "none", BODIES_FILE)).next()
    await expect(reading).rejects.toThrow(
      "the file bodies.jsonl cannot be read (ENOENT)"
    )
  })

  it("reads no line without end into memory", async () => {
    const message = await refusal(Buffer.alloc(MAX_LINE_BYTES + 1, "a"))
    expect(message).toBe("a line is longer than any that the task writes")
  })
})
