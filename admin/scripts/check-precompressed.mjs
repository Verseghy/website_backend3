// @ts-check
/**
 * Checks that every text file of a finished admin build has its compressed
 * copies (ADR 0055). Without them backend3 sends the plain files, which work
 * but are three to four times as large, so nothing else would fail.
 *
 * The Containerfile's admin stage runs it on the files that go into the
 * image.
 *
 * Usage: node scripts/check-precompressed.mjs DIR
 *
 * Exit codes: 0 complete, 1 at least one problem, 2 usage error.
 */
import { statSync } from "node:fs"
import { resolve } from "node:path"

import { findCopyProblems } from "./precompress.mjs"

const [dir, ...rest] = process.argv.slice(2)
if (
  dir === undefined ||
  rest.length > 0 ||
  !statSync(dir, { throwIfNoEntry: false })?.isDirectory()
) {
  console.error("usage: check-precompressed.mjs DIR (the built admin)")
  process.exit(2)
}

const problems = await findCopyProblems(resolve(dir))
for (const problem of problems) {
  console.error(`error: ${problem}`)
}
process.exit(problems.length === 0 ? 0 : 1)
