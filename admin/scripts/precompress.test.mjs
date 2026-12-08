// @vitest-environment node
import { execFile } from "node:child_process"
import { randomBytes } from "node:crypto"
import {
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  stat,
  utimes,
  writeFile,
} from "node:fs/promises"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { promisify } from "node:util"

import fc from "fast-check"
import { build } from "vite"
import { afterEach, beforeEach, describe, expect, it } from "vitest"

import {
  COPIES,
  findCopyProblems,
  getsCopies,
  precompress,
  writeCopies,
} from "./precompress.mjs"

const SCRIPT = "export const answer = 42\n".repeat(200)

let dir = ""

beforeEach(async () => {
  dir = await mkdtemp(join(tmpdir(), "admin-precompress-"))
})

afterEach(async () => {
  await rm(dir, { recursive: true, force: true })
})

/** Writes a small build: a page, a script and a font. */
async function writeBuild() {
  await mkdir(join(dir, "assets"))
  await writeFile(join(dir, "index.html"), "<!doctype html>")
  await writeFile(join(dir, "assets/app-1a2b.js"), SCRIPT)
  await writeFile(join(dir, "assets/inter.woff2"), randomBytes(64))
}

describe("getsCopies", () => {
  it("takes the text files of a build, and no copy, font, image or map", () => {
    for (const path of ["assets/a.js", "a.css", "index.html", "licenses.txt"]) {
      expect(getsCopies(path), path).toBe(true)
    }
    for (const path of ["a.js.br", "a.js.gz", "a.woff2", "a.png", "a.js.map"]) {
      expect(getsCopies(path), path).toBe(false)
    }
  })
})

describe("COPIES", () => {
  it.each(COPIES)("$suffix decodes to the same bytes", async (copy) => {
    await fc.assert(
      fc.asyncProperty(fc.uint8Array({ maxLength: 4096 }), async (bytes) => {
        const content = Buffer.from(bytes)
        const decoded = await copy.decode(await copy.encode(content))
        expect(decoded.equals(content)).toBe(true)
      }),
      { numRuns: 50 }
    )
  })
})

describe("writeCopies", () => {
  it("writes both copies of each text file, smaller and as old as the file", async () => {
    await writeBuild()
    // Just below a full second, where rounding would go up.
    await utimes(
      join(dir, "assets/app-1a2b.js"),
      1_790_000_000,
      1_790_000_000.9996
    )
    await writeCopies(dir)

    expect((await readdir(join(dir, "assets"))).sort()).toEqual([
      "app-1a2b.js",
      "app-1a2b.js.br",
      "app-1a2b.js.gz",
      "inter.woff2",
    ])
    for (const { suffix, decode } of COPIES) {
      const copy = join(dir, `assets/app-1a2b.js${suffix}`)
      const content = await readFile(copy)
      expect(content.length).toBeLessThan(SCRIPT.length / 10)
      expect((await decode(content)).toString()).toBe(SCRIPT)
      expect(Math.floor((await stat(copy)).mtimeMs / 1000)).toBe(1_790_000_000)
    }
    expect(await findCopyProblems(dir)).toEqual([])
  })
})

describe("findCopyProblems", () => {
  it("names each missing, wrong, newer and left-over copy", async () => {
    await writeBuild()
    await writeCopies(dir)
    await rm(join(dir, "index.html.br"))
    await writeFile(join(dir, "index.html.gz"), "not gzip")
    // A valid copy of other content, as an older build could leave behind.
    // It is as old as the file, so only its content can give it away.
    const script = join(dir, "assets/app-1a2b.js")
    const { atimeMs, mtimeMs } = await stat(script)
    const [brotli] = COPIES
    await writeFile(
      script + brotli.suffix,
      await brotli.encode(Buffer.from("export const answer = 41\n"))
    )
    await utimes(script + brotli.suffix, atimeMs / 1000, mtimeMs / 1000)
    await utimes(join(dir, "assets/app-1a2b.js.gz"), 1, 1)
    await writeFile(join(dir, "assets/old-3c4d.js.br"), "")

    expect(await findCopyProblems(dir)).toEqual([
      "assets/app-1a2b.js.br does not decode to assets/app-1a2b.js",
      "index.html.br is missing",
      "assets/old-3c4d.js.br is a copy of no text file",
      "assets/app-1a2b.js.gz has another modification time than assets/app-1a2b.js",
      "index.html.gz does not decode to index.html",
    ])
  })

  it("does not accept a directory without text files", async () => {
    expect(await findCopyProblems(dir)).toEqual([`${dir} has no text file`])
  })
})

describe("precompress", () => {
  it("compresses what a Vite build writes, files from public/ included", async () => {
    const root = join(dir, "app")
    await mkdir(join(root, "public"), { recursive: true })
    await writeFile(join(root, "public/robots.txt"), "User-agent: *\n")
    await writeFile(join(root, "main.js"), "console.log('built')\n")
    await writeFile(
      join(root, "index.html"),
      '<script type="module" src="/main.js"></script>'
    )
    /** @type {import("vite").InlineConfig} */
    const options = {
      configFile: false,
      root,
      logLevel: "error",
      plugins: [precompress()],
    }

    // A build that writes nothing has nothing to compress.
    await build({ ...options, build: { write: false } })
    expect(await readdir(root)).not.toContain("dist")

    await build(options)
    expect(await findCopyProblems(join(root, "dist"))).toEqual([])
    const files = await readdir(join(root, "dist"), { recursive: true })
    expect(files).toEqual(
      expect.arrayContaining(["index.html.br", "robots.txt.gz"])
    )
    expect(files.some((file) => /^assets\/.+\.js\.br$/.test(file))).toBe(true)
  })
})

describe("check-precompressed.mjs", () => {
  /**
   * Runs the script.
   *
   * @param {string[]} args - its arguments.
   * @returns {Promise<{ code: number, stderr: string }>} how it ended.
   */
  async function check(...args) {
    const script = resolve(import.meta.dirname, "check-precompressed.mjs")
    try {
      await promisify(execFile)(process.execPath, [script, ...args])
      return { code: 0, stderr: "" }
    } catch (error) {
      return /** @type {{ code: number, stderr: string }} */ (error)
    }
  }

  it("fails on a build without its copies, and on a wrong argument", async () => {
    await writeBuild()
    expect(await check(dir)).toMatchObject({
      code: 1,
      stderr: expect.stringContaining("error: index.html.br is missing\n"),
    })
    await writeCopies(dir)
    expect((await check(dir)).code).toBe(0)

    for (const args of [[], [join(dir, "none")], [dir, dir]]) {
      expect((await check(...args)).code, args.join(" ")).toBe(2)
    }
  })
})
