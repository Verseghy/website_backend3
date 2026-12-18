/**
 * Which file of the media library a Diáktoll issue can take as its PDF
 * (`diaktoll-pdf.ts`): a PDF's name under `uploads/diaktoll`, refused in the
 * order and with the codes of the server's check
 * (`domain::library_refs::library_pdf`, `tests/requests/admin_diaktoll_issues_write.rs`).
 */
import { describe, expect, it } from "vitest"

import { hu } from "@/i18n/hu"

import { DIAKTOLL_FOLDER, diaktollPdfRefusal } from "./diaktoll-pdf"

describe("diaktollPdfRefusal", () => {
  it("names the folder of the server's check", () => {
    expect(DIAKTOLL_FOLDER).toBe("uploads/diaktoll")
  })

  it.each([
    "uploads/diaktoll/2021osz.pdf",
    "uploads/diaktoll/2021 ősz.pdf",
    "uploads/diaktoll/Szám.PDF",
    "uploads/diaktoll/regi/2020tavasz.pdf",
  ])("takes %s", (path) => {
    expect(diaktollPdfRefusal(path)).toBeUndefined()
  })

  it.each([
    "uploads/2021osz.pdf",
    "uploads/diaktoll2/2021osz.pdf",
    "uploads/Diaktoll/2021osz.pdf",
    "uploads/kepek/diaktoll/2021osz.pdf",
  ])("refuses %s, a PDF outside the folder, and names the folder", (path) => {
    expect(diaktollPdfRefusal(path)).toEqual({
      key: "errors.field_outside_library_folder",
      values: { folder: "uploads/diaktoll" },
    })
  })

  it.each([
    "uploads/diaktoll/2021osz.docx",
    "uploads/diaktoll/borito.jpg",
    "uploads/diaktoll/.pdf",
    "uploads/diaktoll/../2021osz.pdf",
    // A name before the folder: the name is judged first, as on the server.
    "uploads/kepek/borito.jpg",
    "",
  ])("refuses %j, which is no PDF of the library", (path) => {
    expect(diaktollPdfRefusal(path)).toEqual({
      key: "errors.field_invalid_library_pdf",
    })
  })

  it("refuses with messages that hu.ts has", () => {
    expect(hu.errors.field_invalid_library_pdf).toEqual(expect.any(String))
    expect(hu.errors.field_outside_library_folder).toContain("%{folder}")
  })
})
