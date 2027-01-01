// @vitest-environment node
/** Tests of a run with a stand-in for the editor: report, words and codes. */
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { POLICY_VERSION } from "@/rich-text/policy"

import type { Verdict } from "./body-checker"
import { EditorStartError } from "./body-checker"
import { BODIES_FILE } from "./export-file"
import type { Checker, Report } from "./run"
import { BODY_FAILED, NOT_JUDGED, PASSED, run } from "./run"

/** Text that stands for a piece of a body: nothing written may hold it. */
const MARKER = "Titkos-Piszkozat-7f3a"

const PASSES: Verdict = { failed: [], exception: null }

let directory: string
let out: string
let err: string

beforeEach(() => {
  directory = mkdtempSync(join(tmpdir(), "editor-corpus-run-"))
  out = ""
  err = ""
})

afterEach(() => rmSync(directory, { recursive: true }))

/** Writes an export of posts with these bodies and one page without a body. */
function exportOf(bodies: readonly string[], policy = POLICY_VERSION): void {
  const lines = bodies.map((body, index) =>
    JSON.stringify({ resource: "posts", id: index + 1, policy, body })
  )
  lines.push('{"resource":"pages","id":1,"policy":null,"body":null}')
  lines.push(JSON.stringify({ end: { posts: bodies.length, pages: 1 } }), "")
  writeFileSync(join(directory, BODIES_FILE), lines.join("\n"))
}

/**
 * Runs with a checker that answers from `verdictOn`.
 *
 * @param verdictOn - the verdict on a body.
 * @param args - the command line's arguments.
 * @param late - what each body fails after its verdict, by the body.
 * @param stillRunning - whether the thread did not end by itself.
 */
async function runWith(
  verdictOn: (body: string) => Promise<Verdict>,
  args: readonly string[] = [directory],
  late: Readonly<Record<string, Verdict>> = {},
  stillRunning = false
) {
  let before: Verdict | null = null
  const check: Checker["check"] = async (body) => {
    const checked = { before, verdict: await verdictOn(body) }
    before = late[body] ?? null
    return checked
  }
  const finish = vi.fn(async () => ({ before, stillRunning }))
  const close = vi.fn(async () => {})
  const code = await run(
    args,
    { check, finish, close },
    {
      out: (text) => {
        out += text
      },
      err: (text) => {
        err += text
      },
    }
  )
  expect(out + err).not.toContain(MARKER)
  return { code, finish, close }
}

describe("run", () => {
  it("passes when every body does", async () => {
    exportOf([`<p>${MARKER}</p>`, ""])
    const { code, close } = await runWith(async () => PASSES)
    expect(code).toBe(PASSED)
    expect(JSON.parse(out)).toEqual({
      policy: POLICY_VERSION,
      rows: { posts: 2, pages: 1 },
      checked: 2,
      empty: 1,
      without_body: 1,
      other_policy: 0,
      checks: {
        bytes: 0,
        stable: 0,
        style_facts: 0,
        inventory: 0,
        time: 0,
        error: 0,
      },
      failures: [],
      slowest_ms: expect.any(Number),
    })
    expect(err).toBe(
      "editor-corpus: the editor returns all 2 bodies unchanged.\n"
    )
    expect(close).toHaveBeenCalledOnce()
  })

  it("names the records that fail and their checks, and no more", async () => {
    exportOf([`<p>${MARKER}</p>`, "", `<b>${MARKER}</b>`], "content-v2")
    const { code } = await runWith(async (body) =>
      body === ""
        ? PASSES
        : body.startsWith("<b>")
          ? { failed: ["error"], exception: "RangeError" }
          : { failed: ["bytes", "inventory"], exception: null }
    )
    expect(code).toBe(BODY_FAILED)
    expect(JSON.parse(out)).toMatchObject({
      checked: 3,
      other_policy: 3,
      checks: {
        bytes: 1,
        stable: 0,
        style_facts: 0,
        inventory: 1,
        time: 0,
        error: 1,
      },
      failures: [
        { resource: "posts", id: 1, checks: ["bytes", "inventory"] },
        {
          resource: "posts",
          id: 3,
          checks: ["error"],
          exception: "RangeError",
        },
      ],
    })
    expect(err).toBe(
      "editor-corpus: 2 of 3 bodies fail; the report names them.\n"
    )
  })

  it("counts what breaks after a verdict for that body", async () => {
    exportOf(["passes", "fails", "breaks", "hangs", "ends"])
    const { code, finish } = await runWith(
      async (body) =>
        body === "fails"
          ? { failed: ["bytes"], exception: null }
          : body === "breaks"
            ? { failed: ["error"], exception: "EvalError" }
            : PASSES,
      [directory],
      {
        passes: { failed: ["error"], exception: "TypeError" },
        fails: { failed: ["error"], exception: "RangeError" },
        breaks: { failed: ["error"], exception: "SyntaxError" },
        hangs: { failed: ["time"], exception: null },
        ends: { failed: ["error"], exception: "unknown" },
      }
    )
    expect(finish).toHaveBeenCalledOnce()
    expect(code).toBe(BODY_FAILED)
    const { checked, checks, failures } = JSON.parse(out) as Report
    expect(checked).toBe(5)
    expect(checks).toMatchObject({ bytes: 1, stable: 0, time: 1, error: 4 })
    expect(failures).toEqual([
      { resource: "posts", id: 1, checks: ["error"], exception: "TypeError" },
      {
        resource: "posts",
        id: 2,
        checks: ["bytes", "error"],
        exception: "RangeError",
      },
      { resource: "posts", id: 3, checks: ["error"], exception: "EvalError" },
      { resource: "posts", id: 4, checks: ["time"] },
      { resource: "posts", id: 5, checks: ["error"], exception: "unknown" },
    ])
    expect(err).toBe(
      "editor-corpus: 5 of 5 bodies fail; the report names them.\n"
    )
  })

  it.each([
    [
      "passes",
      PASSED,
      "editor-corpus: the editor returns all 1 bodies unchanged.\n",
    ],
    [
      "fails",
      BODY_FAILED,
      "editor-corpus: 1 of 1 bodies fail; the report names them.\n",
    ],
  ])(
    "says that the thread was still running, and keeps the result: %s",
    async (body, code, closing) => {
      exportOf([body])
      const verdict: Verdict =
        body === "passes" ? PASSES : { failed: ["bytes"], exception: null }
      const answer = await runWith(async () => verdict, [directory], {}, true)
      expect(answer.code).toBe(code)
      expect(err).toBe(
        `editor-corpus: the editor's thread was still running 30 seconds after the last body and was ended, so what it had left to do was not seen; no body fails for that.\n${closing}`
      )
    }
  )

  it.each([
    ["no argument", []],
    ["an option", ["--help"]],
    ["two arguments", ["/a", "/b"]],
  ])("has no result with %s", async (_, args) => {
    const check = vi.fn(async () => PASSES)
    expect((await runWith(check, args)).code).toBe(NOT_JUDGED)
    expect(err).toContain("Usage: editor-corpus <directory>")
    expect(out).toBe("")
    expect(check).not.toHaveBeenCalled()
  })

  it.each([
    ["without a file", null, "the file bodies.jsonl cannot be read (ENOENT)"],
    [
      "of an empty database",
      '{"end":{"posts":0,"pages":0}}\n',
      "the export holds no body, so nothing was checked",
    ],
    [
      "with rows but no body",
      '{"resource":"posts","id":1,"policy":null,"body":null}\n{"end":{"posts":1,"pages":0}}\n',
      "the export holds no body, so nothing was checked",
    ],
    [
      "cut off after a body",
      `{"resource":"posts","id":1,"policy":null,"body":"${MARKER}"}\n`,
      "the file has no last line that counts its rows, so it was cut off (1 lines read)",
    ],
  ])("has no result for an export %s", async (_, content, words) => {
    if (content !== null) {
      writeFileSync(join(directory, BODIES_FILE), content)
    }
    const { code, close } = await runWith(async () => PASSES)
    expect(code).toBe(NOT_JUDGED)
    expect(out).toBe("")
    expect(err).toBe(`editor-corpus: no result: ${words}.\n`)
    expect(close).toHaveBeenCalledOnce()
  })

  it.each([
    [
      new EditorStartError("the editor's thread did not start (late)"),
      "the editor's thread did not start (late)",
    ],
    [new TypeError(MARKER), "the program failed (TypeError)"],
  ])("has no result when the program breaks: %o", async (error, words) => {
    exportOf([`<p>${MARKER}</p>`])
    const { code } = await runWith(async () => {
      throw error
    })
    expect(code).toBe(NOT_JUDGED)
    expect(out).toBe("")
    expect(err).toBe(`editor-corpus: no result: ${words}.\n`)
  })
})
