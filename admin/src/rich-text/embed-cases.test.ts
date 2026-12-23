import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import { afterAll, describe, expect, it } from "vitest"

import type { PadletEmbedAttributes } from "@/rich-text/extensions/padlet-embed"
import { PADLET_EMBED_NODE } from "@/rich-text/extensions/padlet-embed"
import type { YoutubeEmbedAttributes } from "@/rich-text/extensions/youtube-embed"
import { YOUTUBE_EMBED_NODE } from "@/rich-text/extensions/youtube-embed"
import { PADLET_DEFAULT_TITLE } from "@/rich-text/padlet-input"
import { youtubeTitle } from "@/rich-text/youtube-input"
import { storedHtmlHarness } from "@/test/stored-html"

/**
 * The embed case table, `tests/fixtures/embed_cases.json`, against the
 * editor's own code.
 *
 * The import turns the legacy embeds into the editor's nodes (N1 and N2 of
 * data-migration.md §7.1; `src/domain/normalise/embeds.rs`), with a copy in
 * Rust of what the nodes read and write. Its output must be byte for byte
 * what the editor stores for the same embed, so the table holds both: this
 * test makes every case's `stored` with the editor (its parse rules read the
 * iframe, its insert command puts the embed in, its serialiser saves it),
 * and `tests/domain/embed_cases.rs` makes it with the normaliser. A rule that
 * changes on one side only fails one of the two.
 *
 * The title is the one difference between loading an embed and inserting
 * one: a load keeps the title that a body stores, the insert dialog and the
 * import replace a missing or generic one (editor.md §4.3 row 9, D135). So
 * the case goes through the insert command with the title that the dialog
 * would give it.
 */
const harness = storedHtmlHarness()
afterAll(() => harness.destroy())

/**
 * The embed nodes of a document, in order.
 *
 * @param doc - a loaded document.
 * @returns its YouTube and padlet nodes.
 */
function embeds(doc: ProseMirrorNode): ProseMirrorNode[] {
  const found: ProseMirrorNode[] = []
  doc.descendants((node) => {
    if ([YOUTUBE_EMBED_NODE, PADLET_EMBED_NODE].includes(node.type.name)) {
      found.push(node)
    }
  })
  return found
}

/**
 * What the editor stores for an embed that its user inserts.
 *
 * @param node - the embed, as the editor's parse rules read it.
 * @returns the stored HTML of a body that holds only this embed.
 */
function inserted(node: ProseMirrorNode): string {
  harness.load("")
  if (node.type.name === YOUTUBE_EMBED_NODE) {
    const attributes = node.attrs as YoutubeEmbedAttributes
    harness.editor.commands.insertYoutubeEmbed({
      ...attributes,
      title: youtubeTitle(attributes.title),
    })
  } else {
    const attributes = node.attrs as PadletEmbedAttributes
    harness.editor.commands.insertPadletEmbed({
      ...attributes,
      title: attributes.title?.trim() ? attributes.title : PADLET_DEFAULT_TITLE,
    })
  }
  const [embed] = embeds(harness.editor.state.doc)
  return harness.save(
    harness.editor.schema.topNodeType.createChecked(null, [embed])
  )
}

/** One case of the shared table, as the file holds it. */
interface EmbedCase {
  readonly name: string
  readonly iframe: string
  readonly stored: string | null
}

/** The members every case has, and no other. */
const CASE_MEMBERS = ["iframe", "name", "stored"]

/**
 * Reads one case of the file, failing the test with the case's position
 * when it is not what `tests/domain/embed_cases.rs` describes.
 *
 * @param value - the parsed case.
 * @param index - its position in the file, for the message.
 * @returns the case.
 */
function readCase(value: unknown, index: number): EmbedCase {
  const where = `case ${index} of tests/fixtures/embed_cases.json`
  expect(typeof value === "object" && value !== null, where).toBe(true)
  const member = value as Record<string, unknown>
  expect(Object.keys(member).sort(), where).toEqual(CASE_MEMBERS)
  const { name, iframe, stored } = member
  expect(typeof name === "string" && name.trim() !== "", where).toBe(true)
  expect(typeof iframe, where).toBe("string")
  expect(stored === null || typeof stored === "string", where).toBe(true)
  return {
    name: name as string,
    iframe: iframe as string,
    stored: stored as string | null,
  }
}

/**
 * Reads the case table when the test runs. A static import of the file would
 * pass here and break the image build: its admin stage type-checks a copy of
 * `admin/` alone (`Containerfile`), where nothing outside `admin/` exists.
 *
 * @returns every case of the file, checked.
 */
function readCases(): EmbedCase[] {
  const text = readFileSync(
    resolve(import.meta.dirname, "../../../tests/fixtures/embed_cases.json"),
    "utf8"
  )
  const file = JSON.parse(text) as Record<string, unknown>
  expect(Object.keys(file).sort()).toEqual(["cases", "description"])
  expect(Array.isArray(file.cases)).toBe(true)
  return (file.cases as unknown[]).map(readCase)
}

const CASES = readCases()
const STORED = CASES.flatMap(({ name, iframe, stored }) =>
  stored === null ? [] : [[name, iframe, stored] as const]
)
const REFUSED = CASES.flatMap(({ name, iframe, stored }) =>
  stored === null ? [[name, iframe] as const] : []
)

describe("the embed case table", () => {
  it("names each case once", () => {
    const names = CASES.map(({ name }) => name)
    expect(new Set(names).size).toBe(names.length)
  })

  it("holds stored and refused cases of both providers", () => {
    for (const marker of ["data-youtube-video", "data-padlet-embed"]) {
      expect(STORED.some(([, , stored]) => stored.includes(marker))).toBe(true)
    }
    expect(REFUSED.length).toBeGreaterThan(0)
  })

  it.each(STORED)("inserts %s as the import does", (_name, iframe, stored) => {
    const read = embeds(harness.load(iframe))
    expect(read).toHaveLength(1)
    expect(inserted(read[0])).toBe(stored)
  })

  it.each(STORED)("stores %s unchanged again", (_name, _iframe, stored) => {
    expect(harness.J(stored)).toBe(stored)
  })

  it.each(REFUSED)("embeds nothing for %s", (_name, iframe) => {
    expect(embeds(harness.load(iframe))).toHaveLength(0)
    expect(harness.J(iframe)).not.toContain("iframe")
  })
})
