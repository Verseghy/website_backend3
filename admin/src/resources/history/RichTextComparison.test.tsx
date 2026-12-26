/**
 * Two versions of a body in the history panel (editor.md §12.3): the frame in
 * which nothing is allowed, the comparison as text and as source, and the
 * lines that stand where there is nothing to show. What the frame does in a
 * real browser is tested in `RichTextComparison.browser.test.tsx`, and under
 * the served policy in `e2e/revision-view-engines.spec.ts`.
 */
import { act, screen, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { useState } from "react"
import { describe, expect, it } from "vitest"

import { hu } from "@/i18n/hu"
import { MAX_ELEMENTS } from "@/rich-text/compare/body-lines"
import { LETTERS_AT_ONCE } from "@/rich-text/compare/diff-rows"
import { REVISION_CSP } from "@/rich-text/preview/preview-document"
import { renderHungarian } from "@/test/render"

import {
  RichTextComparison,
  type RichTextComparisonProps,
} from "./RichTextComparison"

const TEXTS = hu.history.body

/** What a test says of a version; its number is given by its side. */
type Version = Partial<RichTextComparisonProps["before"]>

/**
 * The comparison of versions 1 and 2 of a field „Tartalom”.
 *
 * @param before - the older version.
 * @param after - the newer version.
 * @param changed - whether they differ, by default whether their values do.
 */
const comparison = (
  before: Version,
  after: Version,
  changed = before.value !== after.value || before.refusal !== after.refusal
) => (
  <RichTextComparison
    label="Tartalom"
    publicPage="post"
    changed={changed}
    before={{ number: 1, value: null, refusal: undefined, ...before }}
    after={{ number: 2, value: null, refusal: undefined, ...after }}
  />
)

/** The frame of a version; `null` when there is none. */
const frame = (number: number, site: "frontend2" | "angular" = "frontend2") =>
  screen.queryByTitle<HTMLIFrameElement>(
    TEXTS.frame
      .replace("%{field}", "Tartalom")
      .replace("%{number}", String(number))
      .replace("%{site}", hu.editor.preview[site])
  )

/** Every frame of the page. */
const frames = () => [...document.querySelectorAll("iframe")]

/** Shows a view. */
const show = (view: "rendered" | "text" | "source") =>
  userEvent.click(screen.getByRole("button", { name: TEXTS[view] }))

/** The marked parts, as a screen reader hears them. */
const marked = (role: "deletion" | "insertion") =>
  screen.queryAllByRole(role).map((element) =>
    [...element.childNodes]
      .filter(
        (node) =>
          !(node instanceof Element) ||
          node.getAttribute("aria-hidden") !== "true"
      )
      .map((node) => node.textContent)
      .join("")
  )

/** A body that nobody has cleaned, which the server never sends. */
const HOSTILE =
  '<p onclick="x()">Hír <a href="https://example.com/">itt</a></p><script>x()</script><form action="/x"><button>k</button></form>' +
  '<iframe src="https://www.youtube-nocookie.com/embed/x" width="320" height="180"></iframe>'

describe("the versions beside each other", () => {
  it("stand each in a frame in which nothing is allowed", () => {
    renderHungarian(
      comparison({ value: "<p>Régi</p>" }, { value: "<p>Új</p>" })
    )
    expect(frames()).toEqual([frame(1), frame(2)])
    for (const [number, text] of [
      [1, "Régi"],
      [2, "Új"],
    ] as const) {
      // editor.md §12.3: exactly this, an empty list.
      expect(frame(number)!.getAttribute("sandbox")).toBe("")
      expect(frame(number)).not.toHaveAttribute("src")
      expect(frame(number)!.srcdoc).toContain(`<p>${text}</p>`)
      expect(frame(number)!.srcdoc).toContain(`content="${REVISION_CSP}"`)
      // Not one element of the body is in the admin's own page.
      expect(screen.queryByText(text)).toBeNull()
    }
    expect(screen.getByText("Előtte: 1. változat")).toBeVisible()
    expect(screen.getByText("Utána: 2. változat")).toBeVisible()
    expect(screen.getByText(TEXTS.inert)).toBeVisible()
  })

  it.each(["frontend2", "angular"] as const)(
    "have no address in them, and a hostile body stays out of the page (%s)",
    async (site) => {
      renderHungarian(comparison({ value: HOSTILE }, { value: "<p>Új</p>" }))
      await userEvent.click(
        screen.getByRole("button", { name: hu.editor.preview[site] })
      )
      const { body } = new DOMParser().parseFromString(
        frame(1, site)!.srcdoc,
        "text/html"
      )
      expect(body.textContent).toContain("Hír")
      expect(body.querySelector("[href], [src]")).toBeNull()
      // Of another document, which jest-dom's matchers do not take.
      expect(body.querySelector("iframe")?.getAttribute("width")).toBe("320")
      expect(document.querySelector("form, script, a")).toBeNull()
      for (const view of ["text", "source"] as const) {
        await show(view)
        expect(document.querySelector("form, script, a, iframe")).toBeNull()
      }
    }
  )

  it("follow the chosen site and width, which stay with other versions", async () => {
    let pick: (html: string) => void = () => {}
    function Panel() {
      const [html, setHtml] = useState("<p>Új</p>")
      pick = setHtml
      return comparison({ value: "<p>Régi</p>" }, { value: html })
    }
    renderHungarian(<Panel />)
    // The phone at first, as narrow as its place.
    expect(frame(1)).toHaveStyle({ width: "100%", maxWidth: "500px" })
    const first = frame(1)
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.preview.angular })
    )
    await userEvent.click(
      screen.getByRole("button", {
        name: hu.editor.preview.desktop.replace("%{width}", "1280"),
      })
    )
    expect(frame(1)).toBeNull()
    expect(frame(1, "angular")).toHaveStyle({ width: "1280px" })
    expect(frame(1, "angular")).not.toBe(first)
    const kept = frame(1, "angular")
    act(() => pick("<p>Más</p>"))
    // A frame for each body: the unchanged one is not loaded again.
    expect(frames()).toEqual([kept, frame(2, "angular")])
    expect(frame(2, "angular")!.srcdoc).toContain("Más")
  })

  it("are gone with the comparison", () => {
    const { unmount } = renderHungarian(
      comparison({ value: "<p>Régi</p>" }, { value: "<p>Új</p>" })
    )
    expect(frames()).toHaveLength(2)
    unmount()
    expect(frames()).toEqual([])
  })
})

describe("the comparison", () => {
  it("names the changed words of the text, not by colour alone", async () => {
    renderHungarian(
      comparison(
        { value: "<p>A menza <strong>hétfőn</strong> zárva.</p>" },
        { value: "<p>A menza kedden zárva.</p>" }
      )
    )
    await show("text")
    expect(frames()).toEqual([])
    expect(marked("deletion")).toEqual([`${TEXTS.removed} hétfőn`])
    expect(marked("insertion")).toEqual([`${TEXTS.added} kedden`])
    expect(screen.getByRole("deletion")).toHaveTextContent("−")
    expect(screen.getByRole("insertion")).toHaveTextContent("+")
    expect(screen.getByText(TEXTS.legend)).toBeVisible()
  })

  it("names the changed lines of the source, with their tags as text", async () => {
    renderHungarian(
      comparison(
        { value: "<h2>Cím</h2><p>A <strong>b</strong></p>" },
        { value: "<h2>Cím</h2><p>A b</p>" }
      )
    )
    await show("source")
    expect(marked("deletion")).toEqual([
      `${TEXTS.removed} <p>A <strong>b</strong></p>`,
    ])
    expect(marked("insertion")).toEqual([`${TEXTS.added} <p>A b</p>`])
    expect(screen.getByText("<h2>Cím</h2>")).toBeVisible()
    // The text did not change, which its view says, with no empty list.
    await show("text")
    expect(screen.getByText(TEXTS.text_same)).toBeVisible()
    expect(screen.queryByText(TEXTS.legend)).toBeNull()
    await show("rendered")
    expect(frames()).toHaveLength(2)
  })

  it("says when only white space of the source changed", async () => {
    renderHungarian(
      comparison({ value: "<p>a</p><p>b</p>" }, { value: "<p>a</p>\n<p>b</p>" })
    )
    await show("source")
    expect(screen.getByText(TEXTS.source_same)).toBeVisible()
  })

  it("says when only lines are compared, and when nothing is", async () => {
    // More changed words, all of them in both texts, than the limit allows.
    const words = (first: string, second: string) =>
      `<p>${`${first} ${first} ${second} `.repeat(4_000)}</p>`
    const { unmount } = renderHungarian(
      comparison({ value: words("a", "b") }, { value: words("b", "a") })
    )
    await show("text")
    expect(
      screen.getByText(`${TEXTS.legend} ${TEXTS.lines_only}`)
    ).toBeVisible()
    expect(marked("deletion")).toHaveLength(1)
    unmount()
    const lines = (first: string, second: string) =>
      `<p>${first}</p><p>${first}</p><p>${second}</p>`.repeat(4_000)
    renderHungarian(
      comparison({ value: lines("a", "b") }, { value: lines("b", "a") })
    )
    await show("text")
    expect(screen.getByText(TEXTS.not_compared)).toBeVisible()
    expect(marked("deletion")).toEqual([])
  })

  it("shows a long comparison piece by piece", async () => {
    const word = "a".repeat(LETTERS_AT_ONCE / 3)
    renderHungarian(
      comparison({ value: "" }, { value: `<p>${word}</p>`.repeat(4) })
    )
    await show("text")
    const letters = () =>
      screen
        .getAllByRole("insertion")
        .map((element) => element.lastChild!.textContent!.length)
    const [first, second, third, ...none] = letters()
    expect([first, second, none]).toEqual([word.length, word.length, []])
    // The third line is cut, so it is one of the two that are left.
    expect(third).toBeLessThan(word.length)
    const more = { name: TEXTS.more.replace("%{count}", "2") }
    await userEvent.click(screen.getByRole("button", more))
    expect(letters()).toEqual(Array.from({ length: 4 }, () => word.length))
    expect(screen.queryByRole("button", more)).toBeNull()
  })

  it("starts again at the first piece for another view and other versions", async () => {
    const word = "a".repeat(LETTERS_AT_ONCE / 3)
    const body = (lines: number) => ({ value: `<p>${word}</p>`.repeat(lines) })
    let pick: (number: number) => void = () => {}
    function Panel() {
      const [number, setNumber] = useState(2)
      pick = setNumber
      return comparison({ value: "" }, { number, ...body(number + 2) })
    }
    renderHungarian(<Panel />)
    await show("text")
    const pieces = () => screen.getAllByRole("insertion").length
    const more = () =>
      userEvent.click(screen.getByRole("button", { name: /^További sorok/ }))
    // The third line is cut, and what is left comes with the button.
    expect(pieces()).toBe(3)
    await more()
    expect(pieces()).toBe(4)
    await show("source")
    expect(pieces()).toBe(3)
    await more()
    expect(pieces()).toBe(4)
    act(() => pick(3))
    expect(pieces()).toBe(3)
    expect(screen.getByRole("button", { name: /^További sorok/ })).toBeVisible()
  })

  it("explains the signs of changed white space, only where there are some", async () => {
    const signs = `${TEXTS.legend} ${TEXTS.signs}`
    const { unmount } = renderHungarian(
      comparison({ value: "<p>20 C</p>" }, { value: "<p>20&nbsp;C</p>" })
    )
    await show("text")
    expect(screen.getByText(signs)).toBeVisible()
    expect(marked("deletion")).toEqual([`${TEXTS.removed} ·`])
    expect(marked("insertion")).toEqual([`${TEXTS.added} °`])
    // In the source it is an entity.
    await show("source")
    expect(screen.getByText(TEXTS.legend)).toBeVisible()
    unmount()
    // A sign's letter that is the body's own.
    renderHungarian(
      comparison({ value: "<p>20 C</p>" }, { value: "<p>20 °C</p>" })
    )
    await show("text")
    expect(marked("insertion")).toEqual([`${TEXTS.added} °`])
    expect(screen.getByText(TEXTS.legend)).toBeVisible()
  })

  it.each(["text", "source"] as const)(
    "says that a body of too many elements is not compared, however little changed (%s)",
    async (view) => {
      const body = (word: string) =>
        `<p>${word}</p>${"<hr>".repeat(MAX_ELEMENTS)}`
      renderHungarian(comparison({ value: body("a") }, { value: body("b") }))
      await show(view)
      expect(screen.getByText(TEXTS.too_long)).toBeVisible()
      expect(marked("insertion")).toEqual([])
    }
  )

  it("counts the unchanged lines between two changes", async () => {
    const body = (word: string) =>
      `<p>${word}</p>${"<p>sor</p>".repeat(10)}<p>${word}</p>`
    renderHungarian(comparison({ value: body("a") }, { value: body("b") }))
    await show("text")
    expect(
      screen.getByText(TEXTS.unchanged.replace("%{smart_count}", "6"))
    ).toBeVisible()
  })
})

/** The line about the old admin's original of a version. */
const converted = (number: number) =>
  TEXTS.converted.replace("%{number}", String(number))

describe("a version with nothing to show", () => {
  const refused = (reason: keyof typeof hu.editor.refused) =>
    hu.history.compare.refused.replace("%{reason}", hu.editor.refused[reason])

  it("says why the server refused it, beside the other's frame", () => {
    renderHungarian(
      comparison(
        { value: "", refusal: "content_too_deep" },
        { value: "<p>Új</p>" }
      )
    )
    expect(screen.getByText(refused("content_too_deep"))).toBeVisible()
    expect(frames()).toEqual([frame(2)])
    // Nothing can be compared with it.
    expect(screen.queryByRole("group", { name: TEXTS.views })).toBeNull()
  })

  it("does not say that two refused versions are equal", () => {
    renderHungarian(
      comparison(
        { value: "", refusal: "content_too_large" },
        { value: "", refusal: "content_too_large" }
      )
    )
    expect(screen.getAllByText(refused("content_too_large"))).toHaveLength(2)
    expect(screen.queryByText(TEXTS.same)).toBeNull()
    expect(frames()).toEqual([])
    expect(screen.queryByRole("button")).toBeNull()
  })

  it.each([
    ["no body", null, TEXTS.missing],
    ["no such field", undefined, TEXTS.missing],
    ["an empty body", "", TEXTS.empty],
    ["an empty paragraph", "<p></p>", TEXTS.empty],
  ])("says that it has %s, and still compares", async (_name, value, line) => {
    renderHungarian(comparison({ value }, { value: "<p>Új szöveg</p>" }))
    expect(screen.getByText(line)).toBeVisible()
    expect(frames()).toEqual([frame(2)])
    await show("text")
    expect(marked("insertion")).toContain(`${TEXTS.added} Új szöveg`)
  })

  it("says that the old admin's original is not what is shown, beside the import's equal copy", () => {
    renderHungarian(
      comparison(
        { value: "<p>Szöveg</p>", hasOriginal: true },
        { value: "<p>Szöveg</p>" }
      )
    )
    // Of the copies only: what the two versions store differs.
    expect(screen.getByText(TEXTS.same)).toBeVisible()
    expect(TEXTS.same).toContain("itt látható")
    expect(screen.getByText(converted(1))).toBeVisible()
    expect(screen.queryByText(converted(2))).toBeNull()
    expect(frames()).toEqual([frame(2)])
  })

  it.each([
    ["with another body", "<p>Régi</p>"],
    // The import may have taken out all that the original held.
    ["with an empty copy", ""],
  ])("says it also of an original %s", async (_name, value) => {
    renderHungarian(
      comparison({ value, hasOriginal: true }, { value: "<p>Új</p>" })
    )
    expect(screen.getByText(converted(1))).toBeVisible()
    for (const view of ["text", "source"] as const) {
      await show(view)
      expect(screen.getByText(converted(1))).toBeVisible()
    }
  })

  it.each([
    ["the server refused", { value: "", refusal: "content_too_deep" }],
    ["is not there", { value: null }],
  ] as const)(
    "says nothing of an original whose copy %s",
    (_name, version: Version) => {
      renderHungarian(
        comparison({ ...version, hasOriginal: true }, { value: "<p>Új</p>" })
      )
      expect(frames()).toEqual([frame(2)])
      expect(screen.queryByText(converted(1))).toBeNull()
    }
  )

  it("shows two equal bodies once", () => {
    renderHungarian(
      comparison({ value: "<p>Szöveg</p>" }, { value: "<p>Szöveg</p>" })
    )
    expect(screen.getByText(TEXTS.same)).toBeVisible()
    expect(frames()).toEqual([frame(2)])
    expect(screen.getByText("1. és 2. változat")).toBeVisible()
    // Neither has an original of the old admin.
    expect(screen.queryByText(/a régi adminban/)).toBeNull()
    expect(screen.queryByRole("group", { name: TEXTS.views })).toBeNull()
    expect(screen.queryByText(hu.history.compare.changed)).toBeNull()
  })

  it.each([
    [null, TEXTS.missing],
    ["", TEXTS.empty],
  ])(
    "shows two equal versions without a body (%j) as a line",
    (value, line) => {
      renderHungarian(comparison({ value }, { value }))
      expect(screen.getByText(TEXTS.same)).toBeVisible()
      expect(screen.getByText(line)).toBeVisible()
      expect(frames()).toEqual([])
      expect(screen.queryByRole("button")).toBeNull()
    }
  )

  it("says so when the site cannot show it, and the other site can", async () => {
    // The live site's step throws on an image without an address.
    renderHungarian(
      comparison({ value: "<p>Kép: <img></p>" }, { value: "<p>Új</p>" })
    )
    expect(frame(1)).not.toBeNull()
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.preview.angular })
    )
    expect(frame(1, "angular")).toBeNull()
    expect(screen.getByText(TEXTS.failed)).toBeVisible()
    expect(frame(2, "angular")).not.toBeNull()
  })
})

it("names its part of the page by the field", () => {
  renderHungarian(comparison({ value: "<p>a</p>" }, { value: "<p>b</p>" }))
  const section = within(screen.getByRole("region", { name: /^Tartalom/ }))
  expect(section.getByText(hu.history.compare.changed)).toBeVisible()
  expect(
    section
      .getByRole("group", { name: TEXTS.views })
      .querySelectorAll("[aria-pressed=true]")
  ).toHaveLength(1)
})
