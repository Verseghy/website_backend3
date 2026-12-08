/** Step 11 of the paste filter (editor.md §5.2, §5.3). */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { padletRules } from "../padlet-input"
import { CONTENT_V1_POLICY } from "../policy"
import { youtubeRules } from "../youtube-input"
import type { PasteContext } from "./paste-context"
import { emptyReportDraft } from "./paste-context"
import type { PasteSource } from "./paste-source"
import { removedWithContent } from "./paste-structure"
import { removePictures } from "./pictures"
import { clipboardHtml } from "@/test/paste-arbitrary"

const policy = CONTENT_V1_POLICY
const parser = new DOMParser()

/** Runs the step alone on `html`. */
function run(html: string, source: PasteSource = "generic") {
  const { body } = parser.parseFromString(html, "text/html")
  const context: PasteContext = {
    policy,
    source,
    youtube: youtubeRules(policy),
    padlet: padletRules(policy),
    report: emptyReportDraft(),
  }
  removePictures(body, context)
  const { picturesRemoved: removed, picturesKept: kept } = context.report
  return { html: body.innerHTML, removed, kept }
}

const STORED = '<img src="/storage/uploads/a.jpg" alt="kép">'

describe("removePictures on an outside source (editor.md §5.3)", () => {
  it.each([
    ["a file: image", '<img src="file:///invented/clip_image001.png">'],
    ["a blob: image", '<img src="blob:https://example.org/0f0e">'],
    ["a data: image", '<img src="data:image/png;base64,AAAA">'],
    ["a cid: image", '<img src="cid:image001.png@invented">'],
    ["a remote image", '<img src="https://example.org/a.jpg" alt="x">'],
    ["a relative image", '<img src="a.jpg">'],
    ["an image of the site itself", STORED],
    ["an image without an address", "<img>"],
    ["a picture", `<picture><source srcset="a.webp">${STORED}</picture>`],
    ["an inline svg", '<svg><image href="a.png"/><text>x</text></svg>'],
    ["an object", '<object data="a.png">helyette <img src="b.png"></object>'],
    ["an embed", '<embed src="a.svg">'],
    ["live VML", '<v:shape><v:imagedata src="file:///a.png"/></v:shape>'],
    [
      "Word's VML comment with its fallback",
      '<!--[if gte vml 1]><v:shape><v:imagedata src="file:///a.png"/></v:shape><![endif]--><![if !vml]><img src="file:///a.png" v:shapes="x"><![endif]>',
    ],
  ])("removes %s and counts it once", (_name, picture) => {
    for (const source of ["generic", "word", "excel"] as const) {
      const { html, removed, kept } = run(`<p>a ${picture} b</p>`, source)
      const markup = html.replace(/<!--.*?-->/g, "")
      expect(markup).not.toMatch(
        /<(?:img|picture|svg|object|embed|v:imagedata)/
      )
      expect(markup.replace(/<[^>]*>/g, "")).toBe("a  b")
      expect([removed, kept]).toEqual([1, 0])
    }
  })

  it.each([
    ["a paragraph", `<p>${STORED}</p><p>b</p>`, "<p>b</p>"],
    [
      "a paragraph with U+00A0 and a line break beside the picture",
      `<p>${STORED}&nbsp;<br></p><p>b</p>`,
      "<p>b</p>",
    ],
    [
      "a link in a paragraph, with Word's empty o:p",
      `<p class="MsoNormal"><a href="/x"><span>${STORED}</span></a><o:p></o:p></p><p>b</p>`,
      "<p>b</p>",
    ],
    ["two pictures' paragraph", `<p>${STORED} ${STORED}</p>b`, "b"],
    ["a heading", `<h2>${STORED}</h2><h2>b</h2>`, "<h2>b</h2>"],
    ["a quote", `<blockquote><p>${STORED}</p></blockquote>b`, "b"],
    [
      "nested containers",
      `<div><figure>${STORED}<figcaption></figcaption></figure></div>b`,
      "b",
    ],
    [
      "an item of a bulleted list",
      `<ul><li>a</li><li><p>${STORED}&nbsp;</p></li></ul>`,
      "<ul><li>a</li></ul>",
    ],
    [
      "an item of a menu, and one outside every list",
      `<menu><li>a</li><li>${STORED}</li></menu><li>${STORED}</li>`,
      "<menu><li>a</li></menu>",
    ],
    [
      "a bulleted list in a container",
      `<div><ul><li><a href="/x">${STORED}</a></li><li>${STORED}</li></ul></div>b`,
      "b",
    ],
    [
      "a numbered list, with an item that was empty already",
      `<ol><li>${STORED}</li><li></li></ol>b`,
      "b",
    ],
    [
      "an item of a menu in an item of a numbered list",
      `<ol><li>a<menu><li>${STORED}</li><li>b</li></menu></li></ol>`,
      "<ol><li>a<menu><li>b</li></menu></li></ol>",
    ],
    [
      "a numbered list in an item of a bulleted one",
      `<ul><li><ol><li>${STORED}</li></ol></li><li>b</li></ul>`,
      "<ul><li>b</li></ul>",
    ],
    [
      "a paragraph that also holds a script",
      `<p>${STORED}<script>x()</script></p>b`,
      "b",
    ],
  ])("takes %s that held only pictures along", (_name, html, expected) => {
    expect(run(html).html).toBe(expected)
  })

  it.each([
    ["text", `<p>${STORED}felirat</p>`, "<p>felirat</p>"],
    [
      "an embed",
      `<p>${STORED}<iframe src="x"></iframe></p>`,
      '<p><iframe src="x"></iframe></p>',
    ],
    [
      "a cell",
      `<table><tbody><tr><td><p>${STORED}</p></td><td>b</td></tr></tbody></table>`,
      "<table><tbody><tr><td></td><td>b</td></tr></tbody></table>",
    ],
    [
      "an item of a numbered list that also has text",
      `<ol><li>a</li><li><a href="/x">${STORED}</a></li><li>b</li></ol>`,
      "<ol><li>a</li><li></li><li>b</li></ol>",
    ],
    [
      "an item of a numbered list, in a container inside the list",
      `<ol><div><li>${STORED}</li><li>b</li></div></ol>`,
      "<ol><div><li></li><li>b</li></div></ol>",
    ],
    [
      "a list item with a list of its own",
      `<ul><li>${STORED}<ol><li>a</li></ol></li></ul>`,
      "<ul><li><ol><li>a</li></ol></li></ul>",
    ],
    [
      "a list item that the source left empty",
      `<ul><li></li><li>${STORED}</li><li>b</li></ul>`,
      "<ul><li></li><li>b</li></ul>",
    ],
    ["an empty paragraph of the source", `<p></p>${STORED}`, "<p></p>"],
  ])("keeps %s in place", (_name, html, expected) => {
    expect(run(html).html).toBe(expected)
  })

  it("unwraps an emptied inline element, so its space still parts the words", () => {
    expect(run(`<p>a<a href="/x">${STORED} </a>b</p>`).html).toBe("<p>a b</p>")
  })

  it.each([
    ["p", "<p>", "</p>"],
    ["div", "<div>", "</div>"],
    ["figure", "<figure><div>", "</div></figure>"],
    ["ul", "<ul><li>", "</li></ul>"],
    ["ol", "<ol><li>", "</li></ol>"],
    ["menu", "<menu><li>", "</li></menu>"],
    ["dir", "<dir><li>", "</li></dir>"],
  ])(
    "keeps the text before and after an emptied %s apart",
    (_name, open, close) => {
      const text = `Egy.${open}${STORED}${close}Kettő.`
      const parted = "<p>Egy.</p>Kettő."
      for (const [before, after] of [
        ["", ""],
        ["<div>", "</div>"],
        ["<ul><li>", "</li></ul>"],
        ["<table><tbody><tr><td>", "</td></tr></tbody></table>"],
      ]) {
        expect(run(before + text + after).html).toBe(before + parted + after)
      }
      expect(run(`<h2>${text}</h2>`).html).toBe("<h2>Egy.<br>Kettő.</h2>")
    }
  )

  it("finds a picture in a form with a control named like a DOM property", () => {
    expect(
      run(
        `<form><select name="children"><option>0</option></select><p>x${STORED}</p></form>`
      )
    ).toMatchObject({ html: expect.stringContaining("<p>x</p>"), removed: 1 })
  })

  it("does not count what the source page did not show", () => {
    expect(
      run(
        '<p>a</p><noscript><img src="a.jpg"></noscript><video><img src="a.jpg"></video>'
      ).removed
    ).toBe(0)
  })
})

describe("removePictures on the editor's own clipboard (15f)", () => {
  it("keeps the images the server keeps, as written, and removes the others", () => {
    const own = `<p data-pm-slice="0 0 []">${STORED}</p>`
    expect(
      run(
        `${own}<p><img src="https://evil.example/a.jpg"></p><p>b<svg></svg></p>`,
        "internal"
      )
    ).toEqual({ html: `${own}<p>b</p>`, removed: 2, kept: 1 })
  })
})

it("leaves no picture that was shown, whatever the HTML, and changes no text", () => {
  const isRemoved = removedWithContent(policy)
  /**
   * The text that step 10 leaves: an emptied paragraph takes its `script`
   * along, which step 10 would remove anyway. Pictures may hold text too.
   */
  const text = (body: Element) => {
    for (const element of [...body.querySelectorAll("*")]) {
      if (
        isRemoved(element.localName) ||
        ["picture", "svg", "object", "embed"].includes(element.localName)
      ) {
        element.remove()
      }
    }
    return (body.textContent ?? "").replace(/[\s\u00a0]+/g, "")
  }
  fc.assert(
    fc.property(clipboardHtml, (html) => {
      const { body } = parser.parseFromString(html, "text/html")
      const context: PasteContext = {
        policy,
        source: "generic",
        youtube: youtubeRules(policy),
        padlet: padletRules(policy),
        report: emptyReportDraft(),
      }
      removePictures(body, context)
      expect(
        [...body.querySelectorAll("img, picture, svg")].filter(
          (picture) => picture.closest("noscript") === null
        )
      ).toEqual([])
      expect(text(body)).toBe(
        text(parser.parseFromString(html, "text/html").body)
      )
    }),
    {
      examples: [
        [
          '<p data-pm-slice="0 0 []">a</p><p><script>a</script><em><em><svg></svg></em></em></p>',
        ],
      ],
    }
  )
})
