/**
 * The address that the media library gives a file, against the two rules that
 * a body's addresses pass (editor.md §3.6): the server's own cases, and every
 * name that the library takes (`src/domain/media_paths.rs`).
 */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { isAllowedHref } from "@/rich-text/link-href"
import { imageSrc } from "@/rich-text/media-src"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"

import { libraryAddress } from "./library-address"

const URLS = CONTENT_V1_POLICY.urls

/**
 * A name of the library without its extension: no separator and no control
 * character, also not percent-encoded, and no leading dot.
 */
const NAME = fc
  .string({ unit: "grapheme", minLength: 1, maxLength: 20 })
  .filter(
    (name) =>
      // eslint-disable-next-line no-control-regex -- the rule names them.
      !/[/\\\u0000-\u001f\u007f-\u009f]|^\.|%2f|%5c|%00|^%2e/i.test(name)
  )

describe("libraryAddress", () => {
  // The cases of `storage_rules.rs`.
  it.each([
    ["uploads/Órarend (1).pdf", "/storage/uploads/%C3%93rarend%20%281%29.pdf"],
    ["uploads/a/ke\u0301p.jpg", "/storage/uploads/a/ke%CC%81p.jpg"],
  ])("spells %s as the server does", (path, address) => {
    expect(libraryAddress(path)).toBe(address)
  })

  it("gives every file an address that a body keeps as it is and that opens the file", () => {
    fc.assert(
      fc.property(NAME, NAME, (folder, name) => {
        const image = `uploads/${folder}/${name}.jpg`
        expect(imageSrc(libraryAddress(image), URLS)).toBe(
          libraryAddress(image)
        )
        const document = `uploads/${folder}/${name}.pdf`
        const address = libraryAddress(document)
        expect(isAllowedHref(address, URLS)).toBe(true)
        // Encoded once: a browser asks for this path, the server decodes it.
        const { pathname, search, hash } = new URL(
          address,
          "https://example.org"
        )
        expect(decodeURIComponent(pathname)).toBe(`/storage/${document}`)
        expect(search + hash).toBe("")
      })
    )
  })
})
