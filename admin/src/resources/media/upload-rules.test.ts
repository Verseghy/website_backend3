// @vitest-environment node
import { describe, expect, it } from "vitest"

import {
  IMAGE_ACCEPT,
  UPLOAD_ACCEPT,
  imageProblem,
  uploadProblem,
} from "./upload-rules"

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

describe("imageProblem", () => {
  it("takes the library's images and none of its documents", () => {
    expect(imageProblem({ name: "Kép 1.JPG", size: 0 })).toBeUndefined()
    for (const name of ["a.pdf", "a.svg", "kep"]) {
      expect(imageProblem({ name, size: 1 })).toEqual({
        kind: "key",
        key: "errors.image_not_allowed",
        values: {},
      })
    }
  })

  it("has the library's size limit", () => {
    expect(imageProblem({ name: "a.png", size: LIMIT - 4095 })).toEqual({
      kind: "key",
      key: "media.upload.too_large",
      values: { max: "128 MB" },
    })
  })
})

it("the file dialogs offer the same lists", () => {
  expect(IMAGE_ACCEPT).toBe(".jpg,.jpeg,.jfif,.png,.gif,.webp")
  expect(UPLOAD_ACCEPT).toBe(
    ".jpg,.jpeg,.jfif,.png,.gif,.webp,.pdf,.doc,.docx,.xls,.xlsx,.ppt,.pptx"
  )
})
