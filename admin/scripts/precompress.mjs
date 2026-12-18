// @ts-check
/**
 * The compressed copies of the admin build's text files (ADR 0055).
 *
 * Why this module exists. The files that backend3 serves from `admin/dist`
 * change only with a new build, so the build compresses them once, at a level
 * that would be too slow for a server, and backend3 only picks a file:
 * `app.js.br` (Brotli), `app.js.gz` (gzip) or `app.js` itself
 * (`src/controllers/admin_ui.rs`).
 *
 * {@link precompress} is the Vite plugin that writes the copies. It uses
 * Node's own zlib, so it adds no package. {@link findCopyProblems} checks a
 * finished directory, for `check-precompressed.mjs`, which the image build
 * runs, and for the tests.
 */
import { readdir, readFile, stat, utimes, writeFile } from "node:fs/promises"
import { extname, join, relative } from "node:path"
import { promisify } from "node:util"
import {
  brotliCompress,
  brotliDecompress,
  constants,
  gunzip,
  gzip,
} from "node:zlib"

/**
 * The file types that get copies: the text that a build of the admin writes.
 * Fonts and bitmap images are compressed already. Source maps are left out
 * because no image has them.
 */
export const TEXT_TYPES = [".css", ".html", ".js", ".json", ".svg", ".txt"]

/**
 * One kind of copy.
 *
 * @typedef {object} Copy
 * @property {string} suffix - what the copy's name adds to the file's.
 * @property {(content: Buffer) => Promise<Buffer>} encode - compresses.
 * @property {(content: Buffer) => Promise<Buffer>} decode - decompresses.
 */

/**
 * The copies, at each format's highest level: they are written once and sent
 * many times. tower-http's `ServeDir` expects these suffixes, and
 * `COPY_SUFFIXES` of `src/domain/admin_path.rs` lists them too.
 *
 * @type {Copy[]}
 */
export const COPIES = [
  {
    suffix: ".br",
    encode: (content) =>
      promisify(brotliCompress)(content, {
        params: {
          [constants.BROTLI_PARAM_MODE]: constants.BROTLI_MODE_TEXT,
          [constants.BROTLI_PARAM_QUALITY]: constants.BROTLI_MAX_QUALITY,
          [constants.BROTLI_PARAM_SIZE_HINT]: content.length,
        },
      }),
    decode: (content) => promisify(brotliDecompress)(content),
  },
  {
    suffix: ".gz",
    encode: (content) =>
      promisify(gzip)(content, { level: constants.Z_BEST_COMPRESSION }),
    decode: (content) => promisify(gunzip)(content),
  },
]

/**
 * Lists the files below a directory.
 *
 * @param {string} dir - the directory.
 * @returns {Promise<string[]>} their paths relative to `dir`, sorted.
 */
async function filesBelow(dir) {
  const entries = await readdir(dir, { recursive: true, withFileTypes: true })
  return entries
    .filter((entry) => entry.isFile())
    .map((entry) => relative(dir, join(entry.parentPath, entry.name)))
    .sort()
}

/**
 * Whether a file gets copies.
 *
 * @param {string} path - a file name or path.
 * @returns {boolean} whether it ends in one of {@link TEXT_TYPES}.
 */
export function getsCopies(path) {
  return TEXT_TYPES.includes(extname(path))
}

/**
 * Writes the copies of every text file below a directory, beside the files.
 *
 * A copy gets its file's modification time. backend3 sends that time as
 * `Last-Modified`, so it stays the same whichever copy a client asks for.
 *
 * @param {string} dir - the build's output directory.
 * @returns {Promise<void>} settles when every copy is written.
 */
export async function writeCopies(dir) {
  const files = (await filesBelow(dir)).filter(getsCopies)
  await Promise.all(
    files.map(async (file) => {
      const path = join(dir, file)
      const content = await readFile(path)
      const { atimeMs, mtimeMs } = await stat(path)
      for (const { suffix, encode } of COPIES) {
        await writeFile(path + suffix, await encode(content))
        // In seconds: a Date would round to milliseconds, and so now and
        // then up to the next second.
        await utimes(path + suffix, atimeMs / 1000, mtimeMs / 1000)
      }
    })
  )
}

/**
 * Looks for what is wrong with the copies in a directory.
 *
 * @param {string} dir - a directory as {@link writeCopies} leaves it.
 * @returns {Promise<string[]>} one sentence for each text file without a
 *   copy, each copy that does not decode to its file or has another
 *   modification time (in whole seconds, as HTTP sends it), and each copy
 *   without a file; and one when there is no text file at all.
 */
export async function findCopyProblems(dir) {
  const files = new Set(await filesBelow(dir))
  const originals = [...files].filter(getsCopies)
  const problems = originals.length === 0 ? [`${dir} has no text file`] : []
  const second = async (/** @type {string} */ file) =>
    Math.floor((await stat(join(dir, file))).mtimeMs / 1000)

  for (const { suffix, decode } of COPIES) {
    for (const file of originals) {
      const copy = file + suffix
      if (!files.has(copy)) {
        problems.push(`${copy} is missing`)
        continue
      }
      const content = await readFile(join(dir, file))
      const decoded = await decode(await readFile(join(dir, copy))).catch(
        () => null
      )
      if (!decoded?.equals(content)) {
        problems.push(`${copy} does not decode to ${file}`)
      }
      if ((await second(copy)) !== (await second(file))) {
        problems.push(`${copy} has another modification time than ${file}`)
      }
    }
    for (const copy of files) {
      const file = copy.slice(0, -suffix.length)
      if (copy.endsWith(suffix) && !originals.includes(file)) {
        problems.push(`${copy} is a copy of no text file`)
      }
    }
  }
  return problems
}

/**
 * The plugin that writes the copies into the build's output directory.
 *
 * @returns {import("vite").Plugin} a build-only plugin. It runs when every
 *   file is on the disk, the licence notices and the files of `public/`
 *   included, and not in a build that writes nothing.
 */
export function precompress() {
  return {
    name: "backend3:precompress",
    apply: "build",
    writeBundle: {
      order: "post",
      sequential: true,
      async handler({ dir }) {
        if (dir === undefined) {
          this.error("the build has no output directory to compress")
        }
        await writeCopies(dir)
      },
    },
  }
}
