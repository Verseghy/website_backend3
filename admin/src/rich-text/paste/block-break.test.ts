/** The break a removed block leaves (editor.md §5.2 step 10, §5.3). */
import { describe, expect, it } from "vitest"

import { isBlankText, isBlock, keepBlockBreak } from "./block-break"

/** Removes the element with the id `x` after keeping its break. */
function remove(html: string, isSkipped?: (tag: string) => boolean): string {
  const { body } = new DOMParser().parseFromString(html, "text/html")
  const block = body.querySelector("#x")!
  keepBlockBreak(block, isSkipped)
  block.remove()
  return body.innerHTML
}

const X = '<div id="x"></div>'

describe("keepBlockBreak", () => {
  it.each<[string, string, string]>([
    ["the body", `a${X}b`, "<p>a</p>b"],
    ["a container", `<div>a${X}b</div>`, "<div><p>a</p>b</div>"],
    ["a list item", `<ul><li>a${X}b</li></ul>`, "<ul><li><p>a</p>b</li></ul>"],
    [
      "a cell",
      `<table><tbody><tr><td>a${X}b</td></tr></tbody></table>`,
      "<table><tbody><tr><td><p>a</p>b</td></tr></tbody></table>",
    ],
    [
      "a quote, back to the block before",
      `<blockquote><p>1</p><b>a</b> c ${X} b</blockquote>`,
      "<blockquote><p>1</p><p><b>a</b> c </p> b</blockquote>",
    ],
  ])("wraps the text before the block in %s", (_name, html, expected) => {
    expect(remove(html)).toBe(expected)
  })

  it.each<[string, string, string]>([
    ["a heading", `<h2>a${X}b</h2>`, "<h2>a<br>b</h2>"],
    [
      "an inline element, whose line starts before it",
      `<div>1 <b>a${X}</b> b</div>`,
      "<div>1 <b>a<br></b> b</div>",
    ],
    [
      "a container, after an inline element that holds a block",
      `<div><b><p>1</p>a</b>${X}b</div>`,
      "<div><b><p>1</p>a</b><br>b</div>",
    ],
  ])("puts a line break into %s", (_name, html, expected) => {
    expect(remove(html)).toBe(expected)
  })

  it.each<[string, string]>([
    ["no text before", `<div> &nbsp;${X}b</div>`],
    ["no text after", `<div>a${X}<b> </b><!--b--></div>`],
    ["a block before", `<div><p>a</p>${X}b</div>`],
    [
      "a block at the near end of an inline element",
      `<div>a${X}<b><p>b</p></b></div>`,
    ],
    ["a line break already", `<div>a<br>${X}b</div>`],
    ["text outside the block's own block only", `a<div>${X}</div>b`],
  ])("adds nothing with %s", (_name, html) => {
    const { body } = new DOMParser().parseFromString(html, "text/html")
    expect(remove(html)).toBe(body.innerHTML.replace(X, ""))
  })

  it("does not count the text of an element that a later step removes", () => {
    const html = `<div>a${X}<script>b</script></div>`
    expect(remove(html, (tag) => tag === "script")).toBe(html.replace(X, ""))
    expect(remove(html)).toContain("<p>a</p>")
  })
})

it("isBlankText ignores ASCII whitespace and U+00A0 only", () => {
  expect(isBlankText("")).toBe(true)
  expect(isBlankText(" \t\n\f\r\u00a0")).toBe(true)
  expect(isBlankText("\u200b")).toBe(false)
  expect(isBlankText(" a ")).toBe(false)
})

it("isBlock tells blocks from inline elements and text", () => {
  for (const tag of ["div", "p", "h6", "td", "li", "hr", "figure"]) {
    expect(isBlock(document.createElement(tag)), tag).toBe(true)
  }
  for (const tag of ["span", "a", "br", "img", "o:p"]) {
    expect(isBlock(document.createElement(tag)), tag).toBe(false)
  }
  expect(isBlock(document.createTextNode("a"))).toBe(false)
})
