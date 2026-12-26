// @vitest-environment node
/**
 * Tests of the program as it runs: built into one file, copied nowhere near a
 * `node_modules`, started as a process of its own over an export. The export's
 * form is written by hand here; the Contract CI job runs the program over a
 * file that the task itself wrote (`.github/workflows/ci.yml`).
 */
import { spawnSync } from "node:child_process"
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"

import { build } from "vite"
import { afterAll, beforeAll, describe, expect, it } from "vitest"

import { POLICY_VERSION } from "@/rich-text/policy"

import { BODIES_FILE } from "./export-file"
import type { Report } from "./run"
import { BODY_FAILED, NOT_JUDGED, PASSED } from "./run"

/** Text that stands in bodies here and may stand in no output. */
const MARKER = "titkospiszkozat7f3a"

/** The admin's directory. */
const ADMIN = resolve(import.meta.dirname, "../..")

/** The importer's golden outputs (tests/fixtures/normalise/README.md). */
const FIXTURES = resolve(ADMIN, "../tests/fixtures/normalise")

/** A build and the runs take a while on a loaded machine. */
const TIME_LIMIT = 300_000

let directory: string
let program: string

beforeAll(async () => {
  directory = mkdtempSync(join(tmpdir(), "editor-corpus-program-"))
  const outDir = join(directory, "built")
  await build({
    root: ADMIN,
    configFile: join(ADMIN, "vite.editor-corpus.config.ts"),
    build: { outDir, emptyOutDir: true },
  })
  // One file, whatever the program imports.
  expect(readdirSync(outDir)).toEqual(["editor-corpus.mjs"])
  program = join(outDir, "editor-corpus.mjs")
}, TIME_LIMIT)

afterAll(() => rmSync(directory, { recursive: true, force: true }))

/** Runs the program with these arguments. */
function start(...args: string[]) {
  const { status, stdout, stderr } = spawnSync(
    process.execPath,
    [program, ...args],
    // Its own directory, and no option of this process's Node.js.
    { cwd: directory, encoding: "utf8", env: { PATH: process.env.PATH } }
  )
  expect(stdout + stderr).not.toContain(MARKER)
  return { status, stdout, stderr }
}

/** Writes a file as an export and runs the program over it. */
function startOver(name: string, content: string) {
  const dir = join(directory, name)
  mkdirSync(dir)
  writeFileSync(join(dir, BODIES_FILE), content)
  return start(dir)
}

/** The file that the task writes for posts with these bodies. */
function exportOf(bodies: readonly (string | null)[]): string {
  const rows = bodies.map((body, index) =>
    JSON.stringify({
      resource: "posts",
      id: index + 1,
      policy: body === null ? null : POLICY_VERSION,
      body,
    })
  )
  const end = JSON.stringify({ end: { posts: bodies.length, pages: 0 } })
  return [...rows, end, ""].join("\n")
}

describe("the built program", () => {
  it(
    "passes over every output of the importer's fixtures",
    () => {
      const outputs = readdirSync(FIXTURES)
        .filter((name) => name.endsWith(".out.html"))
        .map((name) => readFileSync(join(FIXTURES, name), "utf8"))
      expect(outputs.length).toBeGreaterThanOrEqual(100)
      const { status, stdout, stderr } = startOver(
        "fixtures",
        exportOf([...outputs, "", null])
      )
      expect(stderr).toBe(
        `editor-corpus: the editor returns all ${outputs.length + 1} bodies unchanged.\n`
      )
      expect(JSON.parse(stdout)).toMatchObject({
        checked: outputs.length + 1,
        empty: 1,
        without_body: 1,
        other_policy: 0,
        failures: [],
      })
      expect(status).toBe(PASSED)
    },
    TIME_LIMIT
  )

  it(
    "names each body that fails by its id and quotes none",
    () => {
      const { status, stdout, stderr } = startOver(
        "failing",
        exportOf([
          `<p>${MARKER}</p>`,
          `<p><strong>${MARKER}</strong><strong>${MARKER}</strong></p>`,
          `<p><span style="color: #ff0000;">${MARKER}</span><span style="color: #ff0000;">b</span></p>`,
          `<${MARKER} ${MARKER}="1">a</${MARKER}>`,
          `<p style="${MARKER}: ${MARKER}">a</p>`,
          `<p>${MARKER}</p>`,
        ])
      )
      expect(status).toBe(BODY_FAILED)
      const report = JSON.parse(stdout) as Report
      expect(report.failures).toEqual([
        { resource: "posts", id: 2, checks: ["bytes"] },
        { resource: "posts", id: 3, checks: ["bytes", "style_facts"] },
        { resource: "posts", id: 4, checks: ["bytes", "inventory"] },
        { resource: "posts", id: 5, checks: ["bytes", "inventory"] },
      ])
      expect(report.checked).toBe(6)
      expect(stderr).toBe(
        "editor-corpus: 4 of 6 bodies fail; the report names them.\n"
      )
    },
    TIME_LIMIT
  )

  it.each([
    ["no export", null, "cannot be read (ENOENT)"],
    ["an empty export", exportOf([]), "the export holds no body"],
    ["a line that is no JSON", `${MARKER}\n`, "line 1 is not JSON in UTF-8"],
    [
      "an export that was cut off",
      exportOf([`<p>${MARKER}</p>`]).slice(0, -5),
      "breaks off in the middle of a line",
    ],
  ])(
    "has no result over %s",
    (name, content, words) => {
      const { status, stdout, stderr } =
        content === null
          ? start(join(directory, "nowhere"))
          : startOver(name.replaceAll(" ", "-"), content)
      expect(status).toBe(NOT_JUDGED)
      expect(stdout).toBe("")
      expect(stderr).toContain(words)
    },
    TIME_LIMIT
  )
})
