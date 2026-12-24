import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import { afterAll, describe, expect, it } from "vitest"

import { normalizeTable } from "@/rich-text/paste/paste-structure"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"
import { storedHtmlHarness } from "@/test/stored-html"

/**
 * The structure case table, `tests/fixtures/structure_cases.json`, against
 * the editor's own code.
 *
 * The import gives a legacy body the tables, blocks, marks and white space
 * that the editor stores (N5b (3) and (4) of data-migration.md §7.1;
 * `src/domain/normalise/tables.rs` and `structure.rs`), with a copy in Rust
 * of what the editor does. The table holds a legacy body and its stored
 * form: this test makes the stored form with the editor (step 10 of its
 * paste filter for each table, then a load and a save), and
 * `tests/domain/structure_cases.rs` makes it with the normaliser. A rule
 * that changes on one side only fails one of the two.
 *
 * In a few cases the import stores on purpose another form than the editor
 * (data-migration.md §7.4, the readings). Such a case also holds what the
 * editor makes of the same body, `editor`, so that the difference is stated
 * and cannot grow. What the import stores the editor always keeps byte for
 * byte, which is the third check of N9.
 */
const harness = storedHtmlHarness()
afterAll(() => harness.destroy())

/** One case of the shared table, as the file holds it. */
interface StructureCase {
  readonly name: string
  readonly legacy: string
  readonly stored: string
  readonly editor: string | null
}

/** The members every case has, and no other. */
const CASE_MEMBERS = ["editor", "legacy", "name", "stored"]

/**
 * Reads one case of the file, failing the test with the case's position
 * when it is not what `tests/domain/structure_cases.rs` describes.
 *
 * @param value - the parsed case.
 * @param index - its position in the file, for the message.
 * @returns the case.
 */
function readCase(value: unknown, index: number): StructureCase {
  const where = `case ${index} of tests/fixtures/structure_cases.json`
  expect(typeof value === "object" && value !== null, where).toBe(true)
  const member = value as Record<string, unknown>
  expect(Object.keys(member).sort(), where).toEqual(CASE_MEMBERS)
  const { name, legacy, stored, editor } = member
  expect(typeof name === "string" && name.trim() !== "", where).toBe(true)
  expect(typeof legacy, where).toBe("string")
  expect(typeof stored, where).toBe("string")
  expect(editor === null || typeof editor === "string", where).toBe(true)
  return {
    name: name as string,
    legacy: legacy as string,
    stored: stored as string,
    editor: editor as string | null,
  }
}

/**
 * Reads the case table when the test runs. A static import of the file would
 * pass here and break the image build: its admin stage type-checks a copy of
 * `admin/` alone (`Containerfile`), where nothing outside `admin/` exists.
 *
 * @returns every case of the file, checked.
 */
function readCases(): StructureCase[] {
  const text = readFileSync(
    resolve(
      import.meta.dirname,
      "../../../tests/fixtures/structure_cases.json"
    ),
    "utf8"
  )
  const file = JSON.parse(text) as Record<string, unknown>
  expect(Object.keys(file).sort()).toEqual(["cases", "description"])
  expect(Array.isArray(file.cases)).toBe(true)
  return (file.cases as unknown[]).map(readCase)
}

/**
 * What the editor stores for a legacy body: its tables through the paste
 * filter's table step, because a load alone drops what only that step reads
 * (a caption, the width of a column, the height of a row), then a load and a
 * save.
 *
 * @param legacy - the legacy body.
 * @returns the stored HTML.
 */
function edited(legacy: string): string {
  const parsed = new DOMParser().parseFromString(legacy, "text/html")
  for (const table of parsed.querySelectorAll("table")) {
    normalizeTable(table, CONTENT_V1_POLICY)
  }
  return harness.J(parsed.body.innerHTML)
}

const CASES = readCases().map((entry) => [entry.name, entry] as const)

describe("the structure case table", () => {
  it("names each case once and holds cases of both kinds", () => {
    expect(new Set(CASES.map(([name]) => name)).size).toBe(CASES.length)
    const kept = CASES.filter(([, { editor }]) => editor !== null)
    expect(kept.length).toBeGreaterThan(0)
    expect(kept.length).toBeLessThan(CASES.length / 2)
  })

  it.each(CASES)("stores %s as the import does", (_name, entry) => {
    expect(edited(entry.legacy)).toBe(entry.editor ?? entry.stored)
    expect(entry.editor).not.toBe(entry.stored)
  })

  it.each(CASES)("keeps the stored form of %s", (_name, { stored }) => {
    expect(harness.J(stored)).toBe(stored)
  })
})
