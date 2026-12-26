/**
 * Tests of the checks themselves, under jsdom with the site's real editor:
 * a body that passes, and for each check a body that fails it. That the
 * committed fixtures pass is `normaliser-round-trip.test.ts`'s and
 * `program.build.test.ts`'s.
 */
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest"

import type { StoredHtmlHarness } from "@/test/stored-html"
import { storedHtmlHarness } from "@/test/stored-html"

import {
  BODY_CHECKS,
  EMPTY_BODY_SAVED,
  EXPECTED_LOSSES,
  failedChecks,
  styleFacts,
} from "./checks"

let harness: StoredHtmlHarness

beforeAll(() => {
  harness = storedHtmlHarness()
})

afterAll(() => harness.destroy())

/** The checks that a body fails in the site's editor. */
function failed(body: string): string[] {
  return failedChecks(body, harness.J, document)
}

describe("failedChecks", () => {
  it.each([
    ["a paragraph", "<p>Kész <strong>szöveg</strong></p>"],
    ["the empty body", ""],
    ["what the editor stores for it", EMPTY_BODY_SAVED],
    ["line separators and a lone reference", "<p>a\u{2028}b\u{2029}&amp;</p>"],
  ])("passes %s", (_, body) => {
    expect(failed(body)).toEqual([])
  })

  it.each([
    [
      "another spelling of the same body",
      "<p><strong>a</strong><strong>b</strong></p>",
      ["bytes"],
    ],
    [
      "one style fact fewer, but none gone",
      '<p><span style="color: #ff0000;">a</span><span style="color: #ff0000;">b</span></p>',
      ["bytes", "style_facts"],
    ],
    [
      "a lost element",
      "<p><u>a</u><marquee>b</marquee></p>",
      ["bytes", "inventory"],
    ],
  ])("names the checks that %s fails", (_, body, checks) => {
    expect(failed(body)).toEqual(checks)
  })

  // What `style_facts` and `inventory` do not see. A report with `bytes` alone
  // is therefore no harmless one (the module's documentation, editor.md §13.4).
  it.each([
    ["a text", "<p>egy ketto</p>", "<p>egy</p>"],
    ["a paragraph", "<p>a</p><p>b</p>", "<p>a</p>"],
    [
      "one of two marks",
      "<p><strong>a</strong> <strong>b</strong></p>",
      "<p><strong>a</strong> b</p>",
    ],
    [
      "a link's address",
      '<p><a href="/x">a</a></p>',
      '<p><a href="/y">a</a></p>',
    ],
    [
      "a picture and its alternative text",
      '<img src="/storage/a.png" alt="a">',
      '<img src="/storage/b.png" alt="b">',
    ],
  ])("names `bytes` alone for a save that changes %s", (_, body, saved) => {
    expect(failedChecks(body, () => saved, document)).toEqual(["bytes"])
  })

  it("names `bytes` alone for a link that the editor itself drops", () => {
    const body = '<p><a href="javascript:x">a</a> <a href="/x">b</a></p>'
    expect(harness.J(body)).not.toContain("javascript")
    expect(failed(body)).toEqual(["bytes"])
  })

  it.each([
    ["as stored", "<p>a</p>", "<p>c</p>", ["stable"]],
    ["changed", "<p>b</p>", "<p>c</p>", ["bytes", "stable"]],
  ])(
    "loads again what a first save returned %s, and fails a second change",
    (_, first, second, checks) => {
      const J = vi.fn((html: string) => html)
      J.mockReturnValueOnce(first).mockReturnValueOnce(second)
      expect(failedChecks("<p>a</p>", J, document)).toEqual(checks)
      expect(J.mock.calls).toEqual([["<p>a</p>"], [first]])
    }
  )

  it("takes the empty body's one exception for the empty body only", () => {
    const same = (html: string) => html
    expect(failedChecks("", same, document)).toEqual(["bytes"])
    expect(
      failedChecks("<p>a</p>", () => EMPTY_BODY_SAVED, document)
    ).toContain("bytes")
  })

  it("lets a load lose what the expectation names, and nothing else", () => {
    const body = "<p><marquee>b</marquee></p>"
    const check = (expected: readonly string[]) =>
      failedChecks(body, harness.J, document, expected)
    expect(check(["<marquee>"])).toEqual(["bytes"])
    expect(check(["<blink>"])).toEqual(["bytes", "inventory"])
  })

  it("expects no loss today", () => {
    expect(EXPECTED_LOSSES).toEqual([])
    expect(BODY_CHECKS).toEqual(["bytes", "stable", "style_facts", "inventory"])
  })

  it("passes on what the editor throws", () => {
    const broken = () => {
      throw new RangeError("broken")
    }
    expect(() => failedChecks("<p>a</p>", broken, document)).toThrow(RangeError)
  })
})

describe("styleFacts", () => {
  it("counts each stored declaration of each element", () => {
    const facts = styleFacts(
      '<p style="text-align: center;">a</p><p style="text-align: center;">b</p>' +
        '<p><span style="color: #ff0000; font-size: 1.5em;">c</span></p>',
      document
    )
    expect([...facts]).toEqual([
      ["p text-align: center", 2],
      ["span color: #ff0000", 1],
      ["span font-size: 1.5em", 1],
    ])
  })

  it("has no fact for a declaration that is not stored", () => {
    expect(
      styleFacts('<p style="position: fixed">a</p><p style>b</p>', document)
        .size
    ).toBe(0)
  })
})
