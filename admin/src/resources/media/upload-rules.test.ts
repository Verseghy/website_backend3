// @vitest-environment node
import { describe, expect, it } from "vitest"

import { UPLOAD_ACCEPT, uploadProblem } from "./upload-rules"

/** 128 MiB. */
const LIMIT = 134_217_728

describe("uploadProblem", () => {
  it.each(["a.jpg", "Órarend 2026.PDF", "a.b.docx", " kép.webp ", ".pdf"])(
    "leaves %j to the server",
    (name) => {
      expect(uploadProblem({ name, size: 0 })).toBeUndefined()
    }
  )

  it.each(["a.svg", "a.zip", "a.pdf.exe", "a.", "mappa", "pdf", ""])(
    "refuses %j",
    (name) => {
      expect(uploadProblem({ name, size: 1 })).toEqual({
        kind: "key",
        key: "errors.media.type_not_allowed",
        values: {},
      })
    }
  )

  it("refuses a file that does not fit into a request", () => {
    expect(uploadProblem({ name: "a.pdf", size: LIMIT - 4096 })).toBeUndefined()
    expect(uploadProblem({ name: "a.pdf", size: LIMIT - 4095 })).toEqual({
      kind: "key",
      key: "media.upload.too_large",
      values: { max: "128 MB" },
    })
  })
})

it("the file dialog offers the same list", () => {
  expect(UPLOAD_ACCEPT).toBe(
    ".jpg,.jpeg,.jfif,.png,.gif,.webp,.pdf,.doc,.docx,.xls,.xlsx,.ppt,.pptx"
  )
})
