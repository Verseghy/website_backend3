/**
 * The private round trip of the body editor (editor.md §13.4,
 * data-migration.md §10 V13): does the admin's editor return every stored body
 * byte for byte?
 *
 *     npm run editor-corpus -- <directory>          # in admin/, after npm ci
 *     node dist-ssr/editor-corpus.mjs <directory>   # the built file alone
 *
 * `<directory>` is what `backend3-cli task export_rich_text_bodies
 * dir:<directory>` wrote. `vite.editor-corpus.config.ts` builds this module and
 * everything it needs into that one file, which runs with Node.js alone,
 * without `node_modules`.
 *
 * The file is the program and also its worker thread: a file without others
 * beside it can start only itself.
 */
import { fileURLToPath } from "node:url"
import { isMainThread, Worker } from "node:worker_threads"

if (isMainThread) {
  const { BodyChecker, WORKER_OPTIONS } = await import("./body-checker")
  const { NOT_JUDGED, run } = await import("./run")
  const { className } = await import("./class-name")
  // The last resort: Node.js would print the error with its text.
  process.on("uncaughtException", (error) => {
    process.stderr.write(
      `editor-corpus: no result: the program failed (${className(error)}).\n`
    )
    process.exit(NOT_JUDGED)
  })
  const checker = new BodyChecker(
    () => new Worker(fileURLToPath(import.meta.url), WORKER_OPTIONS)
  )
  process.exitCode = await run(process.argv.slice(2), checker, {
    out: (text) => process.stdout.write(text),
    err: (text) => process.stderr.write(text),
  })
} else {
  await import("./worker")
}
