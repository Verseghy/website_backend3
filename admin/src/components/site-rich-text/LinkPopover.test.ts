/**
 * Which link the link form changes and where it writes a new one
 * (`LinkPopover.tsx`, editor.md §5.4), on a real editor with the site schema.
 * `SiteToolbar.test.tsx` works the form itself. The media library's „Beszúrás
 * hivatkozásként” follows the same rules (`insertFileLink`), and shows no
 * form that would tell an editor beforehand which link is about to change, so
 * both are held to them here.
 */
import { Editor } from "@tiptap/core"
import fc from "fast-check"
import { afterAll, describe, expect, it } from "vitest"

import { loadDocument } from "@/rich-text/load-document"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"
import { siteExtensions } from "@/rich-text/site-extensions"

import { applyLink, currentLink } from "./LinkPopover"
import { insertFileLink } from "./MediaButtons"
import { storedHtmlOf } from "./use-site-editor"

const editor = new Editor({
  element: document.createElement("div"),
  extensions: siteExtensions({ policy: CONTENT_V1_POLICY }),
})

afterAll(() => editor.destroy())

/** A link as the editor stores it. */
const linked = (href: string, text: string) =>
  `<a href="${href}" target="_blank" rel="noopener noreferrer">${text}</a>`

/** The link that is there before, and the one that is written. */
const OLD = linked("/hirek", "meghívó")
const HREF = "/storage/uploads/regi.jfif"
const NEW = linked(HREF, "regi.jfif")

/** The two ways to write a link to a file. */
const WAYS = [
  ["the link form", applyLink],
  ["„Beszúrás hivatkozásként”", insertFileLink],
] as const

/**
 * Loads a body and puts the cursor into it.
 *
 * @param stored - the body.
 * @param cursor - the cursor's position; the text of the first paragraph
 *   starts at 1.
 */
function load(stored: string, cursor: number): void {
  loadDocument(editor, stored)
  editor.commands.setTextSelection(cursor)
}

describe.each(WAYS)("%s", (_name, write) => {
  it.each([
    ["before a link", `Lásd ${OLD} vége`, 6, `Lásd ${NEW}${OLD} vége`],
    ["after a link", `Lásd ${OLD} vége`, 13, `Lásd ${OLD}${NEW} vége`],
    ["at the end of the text, after a link", OLD, 8, `${OLD}${NEW}`],
    ["at the start of the text, before a link", OLD, 1, `${NEW}${OLD}`],
    [
      "between two links",
      `${OLD}${linked("/galeria", "képek")}`,
      8,
      `${OLD}${NEW}${linked("/galeria", "képek")}`,
    ],
  ])("writes a new link %s, which stays", (_where, before, cursor, after) => {
    load(`<p>${before}</p>`, cursor)
    expect(currentLink(editor)).toEqual({ active: false, href: "" })
    expect(write(editor, HREF, "regi.jfif")).toBe(true)
    expect(storedHtmlOf(editor)).toBe(`<p>${after}</p>`)
  })

  it.each([
    ["in the text of a link", `Lásd ${OLD}`, 9],
    [
      "where a mark ends inside a link",
      `Lásd ${linked("/hirek", "meg<strong>hívó</strong>")}`,
      9,
    ],
  ])("gives a link the new address %s", (_where, before, cursor) => {
    load(`<p>${before}</p>`, cursor)
    expect(currentLink(editor)).toEqual({ active: true, href: "/hirek" })
    expect(write(editor, HREF, "regi.jfif")).toBe(true)
    expect(storedHtmlOf(editor)).toBe(
      `<p>${before.replace("/hirek", HREF)}</p>`
    )
  })

  it("writes one link after another, with the text typed between them", () => {
    load("<p></p>", 1)
    write(editor, "/storage/uploads/Program.docx", "Program.docx")
    expect(currentLink(editor).active).toBe(false)
    const program = linked("/storage/uploads/Program.docx", "Program.docx")
    // As a key press writes it, with the marks of the cursor.
    editor.view.dispatch(editor.state.tr.insertText(", "))
    write(editor, HREF, "regi.jfif")
    write(editor, "/hirek", "meghívó")
    expect(storedHtmlOf(editor)).toBe(`<p>${program}, ${NEW}${OLD}</p>`)
  })

  it("costs no text and no other link, wherever the cursor stands", () => {
    const run = fc.record({
      text: fc.stringMatching(/^[a-ző]{1,4}$/),
      href: fc.constantFrom(null, "/hirek", "/galeria"),
    })
    fc.assert(
      fc.property(
        fc.array(run, { minLength: 1, maxLength: 5 }),
        fc.nat(),
        (runs, at) => {
          const text = runs.map((part) => part.text).join("")
          const offset = at % (text.length + 1)
          load(
            `<p>${runs.map((part) => (part.href === null ? part.text : linked(part.href, part.text))).join("")}</p>`,
            offset + 1
          )
          const addresses = () => {
            const found: (string | null)[] = []
            editor.state.doc.descendants((node) => {
              const mark = node.marks.find(({ type }) => type.name === "link")
              found.push(
                ...Array.from(node.text ?? "", () =>
                  mark === undefined ? null : (mark.attrs.href as string)
                )
              )
            })
            return found
          }
          const before = addresses()
          const { active, href } = currentLink(editor)
          write(editor, HREF, "X")
          if (active) {
            // The one link that the cursor stands in, as long as it goes on.
            expect(editor.state.doc.textContent).toBe(text)
            const from = before.findLastIndex(
              (old, index) => index < offset && old !== href
            )
            const to = before.findIndex(
              (old, index) => index > offset && old !== href
            )
            expect(addresses()).toEqual(
              before.map((old, index) =>
                index > from && (to === -1 || index < to) ? HREF : old
              )
            )
          } else {
            expect(editor.state.doc.textContent).toBe(
              `${text.slice(0, offset)}X${text.slice(offset)}`
            )
            expect(addresses()).toEqual(before.toSpliced(offset, 0, HREF))
          }
        }
      )
    )
  })
})

describe("applyLink", () => {
  it("writes the address where the form gave no text", () => {
    load("<p></p>", 1)
    applyLink(editor, "/hirek", "")
    expect(storedHtmlOf(editor)).toBe(`<p>${linked("/hirek", "/hirek")}</p>`)
  })

  it("removes the whole link that the cursor stands in, and keeps its text", () => {
    load(`<p>Lásd ${OLD}${linked("/galeria", "képek")}</p>`, 9)
    expect(applyLink(editor, null, "")).toBe(true)
    expect(storedHtmlOf(editor)).toBe(
      `<p>Lásd meghívó${linked("/galeria", "képek")}</p>`
    )
  })

  it("removes no link that the cursor only touches", () => {
    for (const cursor of [6, 13]) {
      load(`<p>Lásd ${OLD} vége</p>`, cursor)
      expect(applyLink(editor, null, "")).toBe(false)
      expect(storedHtmlOf(editor)).toBe(`<p>Lásd ${OLD} vége</p>`)
    }
  })
})

describe("currentLink", () => {
  it.each([
    ["a selected link", 6, 13, { active: true, href: "/hirek" }],
    ["a part of a link", 7, 9, { active: true, href: "/hirek" }],
    // The form shows the address, and has nothing to remove.
    ["a link and other text", 2, 9, { active: false, href: "/hirek" }],
    ["text beside a link", 2, 5, { active: false, href: "" }],
  ])("reads %s", (_what, from, to, expected) => {
    loadDocument(editor, `<p>Lásd ${OLD} vége</p>`)
    editor.commands.setTextSelection({ from, to })
    expect(currentLink(editor)).toEqual(expected)
  })

  it("reads a link without an address as an empty one", () => {
    load('<p><a target="_blank" rel="noopener noreferrer">név</a></p>', 2)
    expect(currentLink(editor)).toEqual({ active: true, href: "" })
  })
})
