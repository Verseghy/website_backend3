/** The checks before an image of a body is sent, and its size (editor.md §5.4). */
import { describe, expect, it, vi } from "vitest"

import { keyMessage } from "@/api/error-envelope"
import type { UploadImage } from "@/rich-text/extensions/pending-images"

import {
  BODY_IMAGE_ACCEPT,
  bodyImageProblem,
  checkedUpload,
  type MeasureImage,
} from "./body-image"

const PNG_START = Uint8Array.from([
  0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13,
])
const NOT_ALLOWED = keyMessage("errors.image_not_allowed")

const png = (name = "udvar.png") =>
  new File([PNG_START], name, { type: "image/png" })

it("offers the extensions of the image rule, without .jfif", () => {
  expect(BODY_IMAGE_ACCEPT).toBe(".jpg,.jpeg,.png,.gif,.webp")
})

describe("bodyImageProblem", () => {
  it("finds none with an image", async () => {
    await expect(bodyImageProblem(png())).resolves.toBeUndefined()
  })

  it.each([
    // The browser takes the type from the name (P8 is the server's check).
    ["an SVG", '<svg xmlns="http://www.w3.org/2000/svg"/>'],
    ["an HTML page", "<!doctype html><script>alert(1)</script>"],
    ["an empty file", ""],
  ])("refuses %s that is named .png", async (_name, content) => {
    const file = new File([content], "kep.png", { type: "image/png" })
    await expect(bodyImageProblem(file)).resolves.toEqual(NOT_ALLOWED)
  })

  it("refuses an image under a name that no body can show", async () => {
    await expect(bodyImageProblem(png("udvar.jfif"))).resolves.toEqual(
      NOT_ALLOWED
    )
  })

  it("refuses an image that is larger than a request may be", async () => {
    const large = png()
    Object.defineProperty(large, "size", { value: 128 * 1024 * 1024 })
    await expect(bodyImageProblem(large)).resolves.toMatchObject({
      key: "media.upload.too_large",
    })
  })
})

describe("checkedUpload", () => {
  const SRC = "/storage/uploads/posts/7/udvar.png"
  const { signal } = new AbortController()
  const send = () =>
    vi.fn<UploadImage>(() =>
      Promise.resolve({ src: SRC, width: 4032, height: 3024 })
    )

  it("gives the size at which the browser shows the image", async () => {
    // A phone's portrait photo: stored lying, and turned by its orientation.
    const uploadImage = send()
    const measure = vi.fn<MeasureImage>(() =>
      Promise.resolve({ width: 3024, height: 4032 })
    )
    const file = png()
    await expect(
      checkedUpload(uploadImage, measure)(file, signal)
    ).resolves.toEqual({ src: SRC, width: 3024, height: 4032 })
    expect(uploadImage).toHaveBeenCalledExactlyOnceWith(file, signal)
    expect(measure).toHaveBeenCalledExactlyOnceWith(SRC, document)
  })

  it("gives the server's size when the browser cannot load the image", async () => {
    const measure = () => Promise.reject(new Error("invented"))
    await expect(
      checkedUpload(send(), measure)(png(), signal)
    ).resolves.toEqual({ src: SRC, width: 4032, height: 3024 })
  })

  it("sends nothing that the check refuses", async () => {
    const uploadImage = send()
    const file = new File(["<svg/>"], "rajz.png", { type: "image/png" })
    await expect(
      checkedUpload(uploadImage, vi.fn())(file, signal)
    ).rejects.toMatchObject({ name: "ImageUploadError", reason: NOT_ALLOWED })
    expect(uploadImage).not.toHaveBeenCalled()
  })

  it("rejects with the reason of the request", async () => {
    const refusal = new Error("invented")
    await expect(
      checkedUpload(() => Promise.reject(refusal), vi.fn())(png(), signal)
    ).rejects.toBe(refusal)
  })
})
