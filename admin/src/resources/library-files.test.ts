/**
 * The paths of the media library's files (`library-files.ts`): the address
 * that the admin loads a file from, a PDF's name and the folder check, which
 * mirror the server's (`domain::library_refs`, `domain::storage_rules`).
 */
import { describe, expect, it } from "vitest"

import { hasPdfName, isInLibraryFolder, libraryFileSrc } from "./library-files"

describe("libraryFileSrc", () => {
  it.each([
    ["uploads/diaktoll/2021osz.pdf", "/storage/uploads/diaktoll/2021osz.pdf"],
    // Each segment percent-encoded, as the server sends `pdf_src`.
    [
      "uploads/diaktoll/2021 ősz.pdf",
      "/storage/uploads/diaktoll/2021%20%C5%91sz.pdf",
    ],
    [
      "uploads/Képek/borító.jpg",
      "/storage/uploads/K%C3%A9pek/bor%C3%ADt%C3%B3.jpg",
    ],
    ["uploads/a#b?.png", "/storage/uploads/a%23b%3F.png"],
    // A per cent sign is a character of the name, not an escape.
    ["uploads/100%.png", "/storage/uploads/100%25.png"],
    [
      "uploads/partnerek/régi logó.png",
      "/storage/uploads/partnerek/r%C3%A9gi%20log%C3%B3.png",
    ],
  ])("gives %s the address %s", (path, src) => {
    expect(libraryFileSrc(path)).toBe(src)
  })

  it.each([
    "",
    "uploads",
    "uploads/",
    "/uploads/a.pdf",
    "uploads//a.pdf",
    "uploads/.rejtett/a.pdf",
    "uploads/.rejtett.png",
    "uploads/a/",
    "uploads/../titok.pdf",
    "authors_images/a.jpg",
    "https://example.test/a.pdf",
    "/storage/uploads/a.pdf",
  ])("gives %j no address", (path) => {
    expect(libraryFileSrc(path)).toBeUndefined()
  })
})

describe("hasPdfName", () => {
  it.each([
    "uploads/a.pdf",
    "uploads/diaktoll/2021osz.PDF",
    "uploads/diaktoll/regi/Szám 3.Pdf",
    "uploads/diaktoll/a.b.pdf",
  ])("takes %s", (path) => {
    expect(hasPdfName(path)).toBe(true)
  })

  it.each([
    "uploads/diaktoll/2021osz.docx",
    "uploads/diaktoll/pdf",
    "uploads/diaktoll/2021osz.pdf.jpg",
    // A name that is only the extension starts with a dot.
    "uploads/diaktoll/.pdf",
    "uploads",
    "diaktoll/a.pdf",
  ])("refuses %j", (path) => {
    expect(hasPdfName(path)).toBe(false)
  })
})

describe("isInLibraryFolder", () => {
  it.each([
    ["uploads/diaktoll/a.pdf", "uploads/diaktoll"],
    ["uploads/diaktoll/regi/a.pdf", "uploads/diaktoll"],
    ["uploads/a.pdf", "uploads"],
  ])("finds %s in %s", (path, folder) => {
    expect(isInLibraryFolder(path, folder)).toBe(true)
  })

  it.each([
    // The folder itself is no file in it.
    ["uploads/diaktoll", "uploads/diaktoll"],
    ["uploads/diaktoll2/a.pdf", "uploads/diaktoll"],
    ["uploads/Diaktoll/a.pdf", "uploads/diaktoll"],
    ["uploads/docs/diaktoll/a.pdf", "uploads/diaktoll"],
    ["uploads/a.pdf", "uploads/diaktoll"],
    ["uploads/diaktoll/../a.pdf", "uploads/diaktoll"],
  ])("does not find %s in %s", (path, folder) => {
    expect(isInLibraryFolder(path, folder)).toBe(false)
  })
})
