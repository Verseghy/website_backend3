/**
 * What the notice of the drift canary names (editor.md §7.7), and that every
 * rule of the server has a phrase and a weight: the rules are read from the
 * generated binding, so a rule that the server gains fails here as well as in
 * the compiler.
 */
import { describe, expect, it } from "vitest"

import bindingSource from "@/bindings/RemovalRuleName.ts?raw"
import { hu } from "@/i18n/hu"

import { NAMED_CHANGES, summarizeBodyChanges } from "./body-changes-summary"

/** The rules of the generated binding. */
const RULES = [
  ...(bindingSource.split("export type RemovalRuleName =")[1] ?? "").matchAll(
    /"([a-z_]+)"/g
  ),
].map((match) => match[1] as string)

describe("the phrases", () => {
  it("are one for each rule of the server, and none for another", () => {
    expect(RULES.length).toBeGreaterThan(0)
    expect(Object.keys(hu.editor.changed.rules).sort()).toEqual(
      [...RULES].sort()
    )
  })

  it("say how often, each in words of its own, without a name of HTML", () => {
    const phrases = Object.values(hu.editor.changed.rules)
    expect(new Set(phrases).size).toBe(phrases.length)
    for (const phrase of phrases) {
      expect(phrase).toMatch(/^%\{count\} /)
      expect(phrase).not.toMatch(/[<>_]|img|src|iframe|href|style|attrib/)
    }
  })
})

describe("summarizeBodyChanges", () => {
  it.each(RULES)("names %s alone", (rule) => {
    expect(summarizeBodyChanges([{ rule, count: 3 }])).toEqual({
      named: [{ rule, count: 3 }],
      others: 0,
    })
  })

  it("names nothing for a change that no rule counted", () => {
    expect(summarizeBodyChanges([])).toEqual({ named: [], others: 0 })
  })

  it("names what went from the text first, then the look, then the defaults", () => {
    expect(
      summarizeBodyChanges([
        { rule: "default_value_omitted", count: 9 },
        { rule: "value_canonicalised", count: 1 },
        { rule: "style_rejected", count: 2 },
        { rule: "element_removed", count: 1 },
      ])
    ).toEqual({
      named: [
        { rule: "element_removed", count: 1 },
        { rule: "value_canonicalised", count: 1 },
        { rule: "style_rejected", count: 2 },
        { rule: "default_value_omitted", count: 9 },
      ],
      others: 0,
    })
  })

  it("names a few and counts the others", () => {
    const summary = summarizeBodyChanges(
      RULES.map((rule) => ({ rule, count: 1 }))
    )
    expect(summary.named).toHaveLength(NAMED_CHANGES)
    // Without the two that the refused addresses explain.
    expect(summary.others).toBe(RULES.length - 2 - NAMED_CHANGES)
  })

  it("names an image or embed with a refused address once", () => {
    expect(
      summarizeBodyChanges([
        { rule: "image_src_rejected", count: 2 },
        { rule: "embed_src_rejected", count: 1 },
        { rule: "image_without_src_removed", count: 3 },
        { rule: "iframe_without_src_removed", count: 1 },
      ])
    ).toEqual({
      named: [
        { rule: "image_src_rejected", count: 2 },
        { rule: "embed_src_rejected", count: 1 },
        // One of the three never had an address.
        { rule: "image_without_src_removed", count: 1 },
      ],
      others: 0,
    })
  })

  it("counts the changes of a rule that it does not know", () => {
    expect(
      summarizeBodyChanges([
        { rule: "a_new_rule", count: 2 },
        { rule: "toString", count: 1 },
        { rule: "comment_removed", count: 1 },
      ])
    ).toEqual({ named: [{ rule: "comment_removed", count: 1 }], others: 3 })
    expect(summarizeBodyChanges([{ rule: "a_new_rule", count: 2 }])).toEqual({
      named: [],
      others: 2,
    })
  })

  it("adds up a rule that is listed twice", () => {
    expect(
      summarizeBodyChanges([
        { rule: "comment_removed", count: 1 },
        { rule: "comment_removed", count: 2 },
      ])
    ).toEqual({ named: [{ rule: "comment_removed", count: 3 }], others: 0 })
  })
})
