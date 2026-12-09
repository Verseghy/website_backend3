// @vitest-environment node
import { describe, expect, it } from "vitest"

import {
  parsePost,
  parsePostDefaults,
  postEditRequest,
  postRequest,
} from "./post-handlers"

/** An invented post with every field. */
const POST = {
  id: 7,
  title: "Őszi próbahír",
  description: "Rövid leírás",
  color: "#1E88E5",
  index_image: "/storage/posts_images/index/0f1e.png",
  images: ["/storage/posts_images/b.JPG", "/storage/posts_images/a.pdf"],
  label_ids: [2, 5],
  author_id: 3,
  author_name: "Próba szakkör",
  featured: true,
  date: "2026-10-24",
  published: true,
}

/** An invented draft with nothing that a draft may lack. */
const DRAFT = {
  ...POST,
  description: null,
  index_image: null,
  images: [],
  label_ids: [],
  author_id: null,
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
    ["no description member", { ...POST, description: undefined }],
    ["a description that is not text", { ...POST, description: 5 }],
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
    ["no gallery member", { ...POST, images: undefined }],
    ["an image of the gallery that is no text", { ...POST, images: [null] }],
    [
      "an image of the gallery of another folder",
      { ...POST, images: [...POST.images, "/storage/uploads/a.png"] },
    ],
    ["no labels member", { ...POST, label_ids: undefined }],
    ["a label's id as text", { ...POST, label_ids: [2, "5"] }],
    ["no author id member", { ...POST, author_id: undefined }],
    ["an author id as text", { ...POST, author_id: "3" }],
    ["an author that is not text", { ...POST, author_name: 1 }],
    ["a featured that is no boolean", { ...POST, featured: 1 }],
    ["a date that is not text", { ...POST, date: 20261024 }],
    ["no state", { ...POST, published: undefined }],
  ])("refuses %s", (_what, value) => {
    expect(parsePost(value)).toBeUndefined()
  })
})

describe("parsePostDefaults", () => {
  it("reads the day", () => {
    expect(parsePostDefaults({ date: "2026-07-15", more: 1 })).toEqual({
      date: "2026-07-15",
    })
  })

  it.each([
    null,
    "2026-07-15",
    {},
    { date: null },
    { date: 20260715 },
    { date: "2026. 07. 15." },
    { date: "2026-02-30" },
    { date: "2026-07-14T22:30:00Z" },
  ])("refuses %j", (value) => {
    expect(parsePostDefaults(value)).toBeUndefined()
  })
})

describe("postEditRequest", () => {
  it.each([
    [POST.index_image, POST.index_image],
    // The server refuses the save at the field (POS-H13).
    [null, null],
    [undefined, null],
    [new File(["x"], "kep.png"), null],
  ])("sends the properties, and the image %s as %s", (index_image, sent) => {
    expect(postEditRequest({ ...POST, index_image })).toEqual({
      ...postRequest(POST),
      index_image: sent,
      images: POST.images,
    })
  })

  it("sends no gallery for a form without one: the server refuses that, and keeps it", () => {
    const request = postEditRequest({ ...POST, images: undefined })
    expect(JSON.parse(JSON.stringify(request))).not.toHaveProperty("images")
  })
})

describe("postRequest", () => {
  it("sends the eight properties as typed, and nothing else of the record", () => {
    expect(postRequest({ ...POST, title: " Hír " })).toEqual({
      title: " Hír ",
      description: "Rövid leírás",
      date: "2026-10-24",
      label_ids: [2, 5],
      author_id: 3,
      color: "#1E88E5",
      featured: true,
      published: true,
    })
  })

  it.each([{}, { title: null, description: null, date: null, color: null }])(
    "sends emptied inputs so that the server refuses them at their fields: %j",
    (data) => {
      const links = { label_ids: [], author_id: null }
      const flags = { featured: false, published: false }
      expect(postRequest({ ...data, ...links, ...flags })).toEqual({
        title: "",
        description: null,
        date: null,
        color: "",
        ...links,
        ...flags,
      })
    }
  )

  it.each([
    [undefined, undefined],
    [[2, "5"], "3"],
  ])(
    "leaves labels %j and an author %j to the server instead of taking them off",
    (label_ids, author_id) => {
      expect(postRequest({ ...POST, label_ids, author_id })).toMatchObject({
        label_ids,
        author_id,
      })
    }
  )

  it("leaves a missing flag to the server instead of unpublishing the post", () => {
    const { featured, published } = postRequest({
      ...POST,
      featured: undefined,
      published: undefined,
    })
    expect([featured, published]).toEqual([undefined, undefined])
  })

  it("sends an emptied date input as no date", () => {
    expect(postRequest({ ...POST, date: "" }).date).toBeNull()
  })
})
