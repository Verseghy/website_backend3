import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { bodySource, bodyText, isBlankBody, MAX_ELEMENTS } from "./body-lines"

/** The bodies of `tests/fixtures/e1/`: content-v1 as the server stores it. */
const goldenBodies = Object.entries(
  import.meta.glob<string>("../../../../tests/fixtures/e1/*.html", {
    query: "?raw",
    import: "default",
    eager: true,
  })
)

/** The text of a body, without its white space. */
const letters = (text: string) => text.replace(/\s+/g, "")

describe("a body as lines", () => {
  it.each([
    [
      "a line for each paragraph, heading and list item",
      "<h2>Cím</h2><p>Egy <strong>félkövér</strong> szó.</p><ul><li><p>Első</p></li><li><p>Második</p></li></ul>",
      ["Cím", "Egy félkövér szó.", "Első", "Második"],
    ],
    [
      "a line for each list item without a paragraph",
      "<ul><li>Első</li><li>Második</li></ul>",
      ["Első", "Második"],
    ],
    [
      "a line for each cell",
      '<table><tbody><tr><th>Nap</th><td><p>Hétfő</p><p>Kedd</p></td></tr></tbody></table><p style="text-align: center">Vége</p>',
      ["Nap", "Hétfő", "Kedd", "Vége"],
    ],
    [
      "one more line after a line break, but none after the last one",
      "<p>Egy<br>kettő<br></p><p>három</p>",
      ["Egy", "kettő", "három"],
    ],
    [
      "an empty line for an empty paragraph",
      "<p>Egy</p><p></p><p><br></p><p>kettő</p>",
      ["Egy", "", "", "kettő"],
    ],
    [
      "white space as it is shown",
      "<p> Egy\n  <em> kettő</em>  \u00a0 három </p>\n\n<p>négy</p>",
      ["Egy kettő \u00a0 három", "négy"],
    ],
    [
      "no text for an image, a rule and an embed",
      '<p>Kép: <img src="/storage/a.png" alt="Kapu"></p><hr><iframe src="https://padlet.com/embed/proba">x</iframe>',
      ["Kép:"],
    ],
    [
      "text beside a block, and a block inside a link",
      '<blockquote>Előtte<p>benne</p>utána</blockquote><a href="/a"><p>egy</p><p>kettő</p></a>',
      ["Előtte", "benne", "utána", "egy", "kettő"],
    ],
    [
      "the signs of HTML as text",
      "<p>1 &lt; 2 &amp; &lt;b&gt;</p>",
      ["1 < 2 & <b>"],
    ],
    ["nothing for nothing", "", []],
  ])("writes %s", (_name, html, lines) => {
    expect(bodyText(html, document)).toBe(
      lines.map((line) => `${line}\n`).join("")
    )
  })

  it("writes the source with a line for each block, further in with each one around it", () => {
    const html =
      '<h2 style="text-align: center">Cím</h2>\n<p>Egy <strong>szó</strong><br>és &amp; <em>még<br>egy</em></p>' +
      '<ul><li><p>Első</p></li></ul><table style="width: 200px"><tbody><tr><td>1</td></tr></tbody></table>szöveg <u>magában</u><hr>'
    expect(bodySource(html, document)).toBe(
      [
        '<h2 style="text-align: center">Cím</h2>',
        "<p>Egy <strong>szó</strong><br>",
        "  és &amp; <em>még<br>",
        "  egy</em></p>",
        "<ul>",
        "  <li>",
        "    <p>Első</p>",
        "  </li>",
        "</ul>",
        '<table style="width: 200px">',
        "  <tbody>",
        "    <tr>",
        "      <td>1</td>",
        "    </tr>",
        "  </tbody>",
        "</table>",
        "szöveg <u>magában</u>",
        "<hr>",
        "",
      ].join("\n")
    )
  })

  it.each([
    ["", true],
    [" \n", true],
    ["<p></p>", true],
    ["<p><br></p><p>\u00a0</p>", true],
    ["<p>a</p>", false],
    ['<p><img src="/storage/a.png" alt=""></p>', false],
    ['<iframe src="https://padlet.com/embed/proba"></iframe>', false],
    ["<hr>", false],
    ["<table><tbody><tr><td></td></tr></tbody></table>", false],
  ])("knows whether %j shows something", (html, isBlank) => {
    expect(isBlankBody(html, document)).toBe(isBlank)
  })

  it("keeps every letter and every tag of the bodies that the server stores", () => {
    expect(goldenBodies.length).toBeGreaterThan(150)
    for (const [name, html] of goldenBodies) {
      const text = bodyText(html, document) ?? ""
      const source = bodySource(html, document) ?? ""
      const { body } = new DOMParser().parseFromString(html, "text/html")
      expect(letters(source), name).toBe(letters(body.innerHTML))
      for (const embed of body.querySelectorAll("iframe")) {
        embed.remove()
      }
      expect(letters(text), name).toBe(letters(body.textContent))
    }
  })

  it("runs nothing and asks for nothing, whatever the body is", () => {
    const html =
      '<p onclick="reached()">a<img src="x" onerror="document.title=1"><script>document.title="elért"</script></p>'
    const title = document.title
    const elements = document.querySelectorAll("*").length
    expect(bodyText(html, document)).toContain("a")
    expect(bodySource(html, document)).toContain("<script>")
    expect(isBlankBody(html, document)).toBe(false)
    expect(document.title).toBe(title)
    expect(document.querySelectorAll("*")).toHaveLength(elements)
  })

  it("ends every line, and has a line's end nowhere else", () => {
    fc.assert(
      fc.property(
        fc
          .array(
            fc.constantFrom(
              "<p>",
              "</p>",
              "<br>",
              "<ul><li>",
              "</li></ul>",
              "<strong>",
              "</strong>",
              "a",
              " ",
              "\n",
              "&lt;"
            ),
            { maxLength: 20 }
          )
          .map((pieces) => pieces.join("")),
        (html) => {
          for (const write of [bodyText, bodySource]) {
            const lines = write(html, document) ?? "too many"
            expect(lines === "" || lines.endsWith("\n")).toBe(true)
            // No line has space at its end, in the source nor in the text.
            expect(lines).not.toMatch(/[ \t]\n/)
          }
        }
      )
    )
  })

  it("are not written of a body with too many elements", () => {
    const body = "<hr>".repeat(MAX_ELEMENTS)
    expect(bodySource(body, document)).toBe("<hr>\n".repeat(MAX_ELEMENTS))
    expect(bodyText(body, document)).toBe("")
    expect(bodySource(`${body}<hr>`, document)).toBeUndefined()
    expect(bodyText(`${body}<hr>`, document)).toBeUndefined()
  })

  it("needs the document of an open window", () => {
    const closed = document.implementation.createHTMLDocument("")
    for (const read of [bodyText, bodySource, isBlankBody]) {
      expect(() => read("<p>a</p>", closed)).toThrow(/open window/)
    }
  })
})
