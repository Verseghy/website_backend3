// @vitest-environment node
import { describe, expect, it } from "vitest"

import { folderSearch, formatSize } from "./media-format"

describe("formatSize", () => {
  it.each([
    [0, "0 B"],
    [1023, "1023 B"],
    [1024, "1 kB"],
    [1536, "1,5 kB"],
    [1024 ** 2 - 1, "1 MB"],
    [12.4 * 1024 ** 2, "12,4 MB"],
    [3 * 1024 ** 3, "3 GB"],
    [5000 * 1024 ** 4, "5000 TB"],
  ])("writes %d bytes as %s", (bytes, text) => {
    expect(formatSize(bytes)).toBe(text)
  })
})

describe("folderSearch", () => {
  it("keeps the slashes and encodes everything else", () => {
    expect(folderSearch("uploads/posts")).toBe("?path=uploads/posts")
    const path = "uploads/Képek & 100%+/a#b"
    expect(folderSearch(path)).not.toMatch(/[ #+]|&/)
    expect(new URLSearchParams(folderSearch(path)).get("path")).toBe(path)
  })
})
