// @vitest-environment node
/**
 * Tests of the program as it runs: built into one file, copied nowhere near a
 * `node_modules`, started as a process of its own over an export. The export's
 * form is written by hand here; the Contract CI job runs the program over a
 * file that the task itself wrote (`.github/workflows/ci.yml`).
 *
 * The build also writes the licence notices of what it bundled, which go into
 * the image with the program (`Containerfile.editor-check`, ADR 0145). They are
 * compared with the source map and the module list of the same build, which
 * name every file that the program holds.
 */
import { spawnSync } from "node:child_process"
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join, relative, resolve } from "node:path"

import { build } from "vite"
import { afterAll, beforeAll, describe, expect, it } from "vitest"

import { POLICY_VERSION } from "@/rich-text/policy"

import {
  LICENCE_NOTICES_FILE,
  ancestorDirs,
  packageOfPath,
  parseNotices,
  readNoticeEntry,
} from "../licence-notices.mjs"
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
let notices: ReturnType<typeof parseNotices>
/** The files of the program's modules, absolute. */
const bundledFiles = new Set<string>()

beforeAll(async () => {
  directory = mkdtempSync(join(tmpdir(), "editor-corpus-program-"))
  const outDir = join(directory, "built")
  const result = await build({
    root: ADMIN,
    configFile: join(ADMIN, "vite.editor-corpus.config.ts"),
    build: { outDir, emptyOutDir: true, sourcemap: "hidden" },
  })
  // One file, whatever the program imports, and its notices.
  expect(readdirSync(outDir).sort()).toEqual([
    "editor-corpus.mjs",
    "editor-corpus.mjs.map",
    LICENCE_NOTICES_FILE,
  ])
  program = join(outDir, "editor-corpus.mjs")
  notices = parseNotices(
    readFileSync(join(outDir, LICENCE_NOTICES_FILE), "utf8")
  )
  const { sources } = JSON.parse(readFileSync(`${program}.map`, "utf8")) as {
    sources: string[]
  }
  for (const source of sources) {
    bundledFiles.add(resolve(outDir, source))
  }
  // A JSON module, such as those of mdn-data, has no place in the map.
  for (const output of [result].flat()) {
    for (const file of "output" in output ? output.output : []) {
      if (file.type === "chunk") {
        file.moduleIds.forEach((id) => bundledFiles.add(id.split("?")[0]))
      }
    }
  }
}, TIME_LIMIT)

afterAll(() => rmSync(directory, { recursive: true, force: true }))

/** Runs the program with these arguments. */
function start(...args: string[]) {
  return startFile(program, ...args)
}

/** Runs a built file with these arguments. */
function startFile(file: string, ...args: string[]) {
  const { status, stdout, stderr } = spawnSync(
    process.execPath,
    [file, ...args],
    // Its own directory, and no option of this process's Node.js.
    { cwd: directory, encoding: "utf8", env: { PATH: process.env.PATH } }
  )
  expect(stdout + stderr).not.toContain(MARKER)
  return { status, stdout, stderr }
}

/** Writes a file as an export and runs a built file over it. */
function startOver(name: string, content: string, file: string = program) {
  const dir = join(directory, name)
  mkdirSync(dir)
  writeFileSync(join(dir, BODIES_FILE), content)
  return startFile(file, dir)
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

/**
 * An editor that returns every body unchanged and leaves something for later:
 * a timer that throws, at once or after a while. The one at once first keeps
 * the thread busy, so that the program has given out the next body by then.
 */
const EDITOR_THAT_LEAVES_WORK = `
  export function headlessEditor() {
    const fail = (html) => { throw new RangeError(html) }
    return {
      J: (html) => {
        if (html.includes("throws at once")) {
          setTimeout(() => {
            for (const start = Date.now(); Date.now() - start < 200;);
            fail(html)
          })
        }
        if (html.includes("throws after a while")) setTimeout(fail, 200, html)
        return html
      },
    }
  }
`

describe("the program with an editor that breaks after the verdict", () => {
  let broken: string

  beforeAll(async () => {
    const outDir = join(directory, "broken")
    await build({
      root: ADMIN,
      configFile: join(ADMIN, "vite.editor-corpus.config.ts"),
      build: { outDir, emptyOutDir: true },
      plugins: [
        {
          name: "test:editor-that-leaves-work",
          enforce: "pre",
          load: (id) =>
            id.endsWith("/src/rich-text/headless-editor.ts")
              ? EDITOR_THAT_LEAVES_WORK
              : null,
        },
      ],
    })
    broken = join(outDir, "editor-corpus.mjs")
  }, TIME_LIMIT)

  const passes = `<p>${MARKER}</p>`
  const throwsAtOnce = `<p>${MARKER} throws at once</p>`
  const throwsAfterAWhile = `<p>${MARKER} throws after a while</p>`

  it.each([
    [
      "a body before others",
      [passes, throwsAtOnce, passes, throwsAtOnce, throwsAtOnce, passes],
      [2, 4, 5],
    ],
    ["the last body", [passes, throwsAfterAWhile], [2]],
  ])(
    "names the record of %s",
    (name, bodies, ids) => {
      const { status, stdout, stderr } = startOver(
        name.replaceAll(" ", "-"),
        exportOf(bodies),
        broken
      )
      const report = JSON.parse(stdout) as Report
      expect(report.failures).toEqual(
        ids.map((id) => ({
          resource: "posts",
          id,
          checks: ["error"],
          exception: "RangeError",
        }))
      )
      expect(report.checked).toBe(bodies.length)
      expect(stderr).toBe(
        `editor-corpus: ${ids.length} of ${bodies.length} bodies fail; the report names them.\n`
      )
      expect(status).toBe(BODY_FAILED)
    },
    TIME_LIMIT
  )
})

/** The directories of the bundled packages. */
function bundledPackages(): string[] {
  const dirs = [...bundledFiles].map((file) => packageOfPath(file)?.dir)
  return [...new Set(dirs)].filter((dir) => dir !== undefined)
}

describe("the licence notices of the program", () => {
  it("list every bundled package with the text of its licence", () => {
    const listed = new Map(
      notices.packages.map(({ name, version, body }) => [
        `${name}@${version}`,
        body,
      ])
    )
    const bundled = bundledPackages()
      .map(readNoticeEntry)
      .map(({ name, version }) => `${name}@${version}`)
    // A control on both readings: of the map, and of the module list alone.
    for (const name of ["jsdom", "@tiptap/core", "prosemirror-model"]) {
      expect(
        bundled.some((id) => id.startsWith(`${name}@`)),
        name
      ).toBe(true)
    }
    expect(bundled.some((id) => id.startsWith("mdn-data@"))).toBe(true)
    expect(bundled.filter((id) => !listed.has(id))).toEqual([])
    // When this names a package, its npm package has no licence file: add the
    // text of its repository to MISSING_LICENCE_TEXTS of the build.
    expect([...listed].filter(([, body]) => body === "")).toEqual([])
  })

  it("hold the text that the repository keeps for saxes", () => {
    const saxes = notices.packages.find(({ name }) => name === "saxes")
    expect(saxes?.body).toMatch(
      /^The ISC License\n\nCopyright \(c\) Contributors/
    )
    expect(saxes?.body).toContain("Isaac Z. Schlueter and Contributors")
  })

  it("name the list under MPL-2.0 that tldts holds as data", () => {
    const list = notices.further.find(({ path }) =>
      path.startsWith("node_modules/tldts/")
    )
    // What MPL-2.0 §3.2 asks of a form that is not the source: the licence,
    // and where the source is.
    expect(list?.text).toMatch(/Mozilla Public\s+License, v\. 2\.0/)
    expect(list?.text).toContain("https://publicsuffix.org/list/")
  })

  it("lose no licence or notice file beside a bundled module or above it", () => {
    // Wider than the names that the plugin reads, so a file under a name that
    // it does not know, or a directory of licences, fails here.
    const looksLikeOne = (name: string) =>
      /licen[cs]e|copying|notice|copyright|(third|3rd).?party|patents/i.test(
        name
      ) && !/\.([cm]?[jt]sx?|json|map|css)$/i.test(name)
    const entryOf = (dir: string) => {
      const { name, version } = readNoticeEntry(dir)
      return notices.packages.find(
        (entry) => entry.name === name && entry.version === version
      )?.body
    }
    const found = new Set<string>()
    for (const file of bundledFiles) {
      const owner = packageOfPath(file)?.dir
      if (owner === undefined) continue
      for (const dir of ancestorDirs(file, resolve(owner))) {
        for (const name of readdirSync(dir).filter(looksLikeOne)) {
          found.add(join(dir, name))
        }
      }
    }
    const paths = [...found]
      // The one file whose text stands in the package's own entry.
      .filter((file) => {
        const dir = dirname(file)
        const isEntry =
          dir === resolve(packageOfPath(file)?.dir ?? "") &&
          statSync(file).isFile() &&
          readFileSync(file, "utf8").trim() === entryOf(dir)
        return !isEntry
      })
      .map((file) => relative(ADMIN, file))
    // Controls: undici's fetch is under somebody else's copyright, and
    // @tiptap/pm lists ProseMirror's licence beside its own.
    expect(paths.some((path) => path.endsWith("/web/fetch/LICENSE"))).toBe(true)
    expect(paths).toContain("node_modules/@tiptap/pm/THIRD_PARTY_LICENSES.md")
    const listed = notices.further.map(({ path }) => path)
    expect(paths.filter((path) => !listed.includes(path))).toEqual([])
  })
})
