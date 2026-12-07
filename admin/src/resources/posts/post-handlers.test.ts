// @vitest-environment node
import { describe, expect, it } from "vitest"

import { parsePost } from "./post-handlers"

/** An invented post with every field. */
const POST = {
  id: 7,
  title: "Őszi próbahír",
  color: "#1E88E5",
  index_image: "/storage/posts_images/index/0f1e.png",
  author_name: "Próba szakkör",
  featured: true,
  date: "2026-10-24",
  published: true,
}

/** An invented draft with nothing that a draft may lack. */
const DRAFT = {
  ...POST,
  index_image: null,
  author_name: null,
  featured: false,
  date: null,
  published: false,
}

describe("parsePost", () => {
  it("reads a post and a bare draft with exactly the binding's fields", () => {
    expect(parsePost({ ...POST, preview_token: "x" })).toEqual(POST)
    expect(parsePost(DRAFT)).toEqual(DRAFT)
  })

  it.each([
    ["no object", "bejegyzés"],
    ["null", null],
    ["an array", [POST]],
    ["an id as text", { ...POST, id: "7" }],
    ["no title", { ...POST, title: undefined }],
    ["no colour", { ...POST, color: null }],
    ["no image member", { ...POST, index_image: undefined }],
    [
      "an image on another host",
      { ...POST, index_image: "https://media.example/storage/posts_images/a" },
    ],
    [
      "an image of another folder",
      { ...POST, index_image: "/storage/uploads/a.png" },
    ],
    ["an author that is not text", { ...POST, author_name: 1 }],
    ["a featured that is no boolean", { ...POST, featured: 1 }],
    ["a date that is not text", { ...POST, date: 20261024 }],
    ["no state", { ...POST, published: undefined }],
  ])("refuses %s", (_what, value) => {
    expect(parsePost(value)).toBeUndefined()
  })
})
