/** What a file from the disk must be to be sent as an image (editor.md §5.4). */
import { describe, expect, it } from "vitest"

import { isImageFile, SIGNATURE_BYTES, startsAsImage } from "./image-file"
import { CONTENT_V1_POLICY } from "./policy"

const bytes = (text: string) =>
  Uint8Array.from(text, (char) => char.charCodeAt(0))

describe("isImageFile", () => {
  it.each([
    ["Kép az udvarról.JPG", "image/jpeg"],
    ["a.jpeg", "image/jpeg"],
    ["a.png", "image/png"],
    ["a.gif", "image/gif"],
    [" a.webp ", "image/webp"],
  ])("takes %s of the type %s", (name, type) => {
    expect(isImageFile({ name, type }, CONTENT_V1_POLICY)).toBe(true)
  })

  it.each([
    ["rajz.svg", "image/svg+xml"],
    ["rajz.svg", "image/png"],
    ["Meghívó.pdf", "application/pdf"],
    ["oldal.html", "text/html"],
    // The policy's image rule has no such extension.
    ["régi.jfif", "image/jpeg"],
    ["kép", "image/png"],
    ["kép.png", ""],
    ["fotó.heic", "image/heic"],
  ])("refuses %s of the type %s", (name, type) => {
    expect(isImageFile({ name, type }, CONTENT_V1_POLICY)).toBe(false)
  })
})

describe("startsAsImage", () => {
  it.each([
    ["JPEG", "\xff\xd8\xff\xe0\0\x10JFIF\0\x01"],
    ["PNG", "\x89PNG\r\n\x1a\n\0\0\0\r"],
    ["GIF87a", "GIF87a\x01\0\x01\0\0\0"],
    ["GIF89a", "GIF89a\x01\0\x01\0\0\0"],
    ["WebP", "RIFF\x24\0\0\0WEBP"],
  ])("knows the start of a %s file", (_name, start) => {
    expect(startsAsImage(bytes(start))).toBe(true)
    // Every byte of the signature counts, also when the file ends in it.
    expect(startsAsImage(bytes(start).slice(0, 2))).toBe(false)
    expect(startsAsImage(bytes(` ${start}`))).toBe(false)
  })

  it.each([
    ["an SVG", '<svg xmlns="http://www.w3.org/2000/svg">'],
    ["an HTML page", "<!doctype html>"],
    ["a PDF", "%PDF-1.7\n%\xe2\xe3"],
    ["another RIFF file", "RIFF\x24\0\0\0WAVE"],
    ["an empty file", ""],
  ])("knows that %s is none", (_name, start) => {
    expect(startsAsImage(bytes(start).slice(0, SIGNATURE_BYTES))).toBe(false)
  })
})
