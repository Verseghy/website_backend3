import { describe, expect, it } from "vitest"

import { folderQuery } from "./folder-query"
import { MEDIA_RESOURCE } from "./media-handlers"
import {
  extensionOf,
  isWithin,
  listedFolder,
  listsGoneFolder,
  parentFolder,
} from "./relocate-paths"

describe("parentFolder", () => {
  it("is the path without its last segment", () => {
    expect(parentFolder("uploads/docs/terv.pdf")).toBe("uploads/docs")
    expect(parentFolder("uploads/docs")).toBe("uploads")
    expect(parentFolder("uploads/a b/kép (1).jpg")).toBe("uploads/a b")
  })

  it("is the path itself without a slash", () => {
    expect(parentFolder("uploads")).toBe("uploads")
  })
})

describe("isWithin", () => {
  it("holds for the folder and the paths below it", () => {
    expect(isWithin("uploads/docs", "uploads/docs")).toBe(true)
    expect(isWithin("uploads/docs/a.pdf", "uploads/docs")).toBe(true)
    expect(isWithin("uploads/docs/belső/b.pdf", "uploads/docs")).toBe(true)
  })

  it("compares whole segments", () => {
    expect(isWithin("uploads/docs2", "uploads/docs")).toBe(false)
    expect(isWithin("uploads/docs.pdf", "uploads/docs")).toBe(false)
    expect(isWithin("uploads", "uploads/docs")).toBe(false)
  })
})

describe("extensionOf", () => {
  it("is what follows the last dot, with the dot", () => {
    expect(extensionOf("terv.pdf")).toBe(".pdf")
    expect(extensionOf("Meghívó (új).PDF")).toBe(".PDF")
    expect(extensionOf("a.tar.gz")).toBe(".gz")
    // As the server reads it: an empty extension is still one.
    expect(extensionOf("a.")).toBe(".")
  })

  it("is undefined without a dot", () => {
    expect(extensionOf("README")).toBeUndefined()
  })
})

describe("listedFolder", () => {
  it("reads the folder of ra-core's list read", () => {
    const key = [MEDIA_RESOURCE, "getList", folderQuery("uploads/docs")]
    expect(listedFolder(key)).toBe("uploads/docs")
  })

  it("is undefined for a key of another form", () => {
    expect(listedFolder([MEDIA_RESOURCE])).toBeUndefined()
    expect(listedFolder([MEDIA_RESOURCE, "getList", null])).toBeUndefined()
    expect(listedFolder([MEDIA_RESOURCE, "getList", {}])).toBeUndefined()
    expect(
      listedFolder([MEDIA_RESOURCE, "getList", { filter: { path: 1 } }])
    ).toBeUndefined()
  })
})

describe("listsGoneFolder", () => {
  const key = (path: string) => [MEDIA_RESOURCE, "getList", folderQuery(path)]

  it("holds for the moved folder and the folders below it", () => {
    expect(listsGoneFolder(key("uploads/docs"), "uploads/docs")).toBe(true)
    expect(listsGoneFolder(key("uploads/docs/belső"), "uploads/docs")).toBe(
      true
    )
  })

  it("leaves the other folders, the moved one's parent included", () => {
    expect(listsGoneFolder(key("uploads"), "uploads/docs")).toBe(false)
    expect(listsGoneFolder(key("uploads/docs2"), "uploads/docs")).toBe(false)
    expect(listsGoneFolder([MEDIA_RESOURCE], "uploads/docs")).toBe(false)
  })
})
