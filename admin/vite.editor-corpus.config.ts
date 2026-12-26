import { readFileSync } from "node:fs"
import { dirname, resolve } from "node:path"
import type { Plugin } from "vite"
import { defineConfig } from "vite"

/**
 * Builds the private round trip of the body editor
 * (`scripts/editor-corpus/main.ts`) into one file for Node.js,
 * `dist-ssr/editor-corpus.mjs`, with every package inside, so that it runs
 * where there is no `node_modules` (`npm run editor-corpus`, editor.md §13.4).
 *
 * Kept apart from `vite.config.ts`, which builds the admin itself for the
 * browser and needs the source commit.
 */

/**
 * The two places where jsdom looks for a file beside its own code, which a
 * bundle does not have: the module, the expression, and the file whose text
 * replaces it, or `null` for an empty string.
 */
const JSDOM_FILES: readonly {
  readonly module: string
  readonly expression: RegExp
  readonly file: string | null
}[] = [
  {
    // The browser's default style sheet, as text.
    module: "/jsdom/lib/jsdom/living/css/helpers/computed-style.js",
    expression:
      /fs\.readFileSync\(\s*path\.resolve\(__dirname, "\.\.\/\.\.\/\.\.\/browser\/default-stylesheet\.css"\),\s*\{ encoding: "utf-8" \}\s*\)/g,
    file: "../../../browser/default-stylesheet.css",
  },
  {
    // The process of a synchronous XMLHttpRequest, which the check never
    // makes.
    module: "/jsdom/lib/jsdom/living/xhr/XMLHttpRequest-impl.js",
    expression: /require\.resolve\("\.\/xhr-sync-worker\.js"\)/g,
    file: null,
  },
]

/**
 * Replaces {@link JSDOM_FILES}. A jsdom release that reads them another way
 * fails the build here, not the program where it runs.
 */
function inlineJsdomFiles(): Plugin {
  const done = new Set<string>()
  return {
    name: "editor-corpus:inline-jsdom-files",
    enforce: "pre",
    transform(code, id) {
      const place = JSDOM_FILES.find(({ module }) => id.endsWith(module))
      if (place === undefined) {
        return null
      }
      if (code.match(place.expression)?.length !== 1) {
        return this.error(
          `${place.module} does not read its file the way vite.editor-corpus.config.ts expects; adapt JSDOM_FILES to this jsdom release.`
        )
      }
      done.add(place.module)
      const text =
        place.file === null
          ? ""
          : readFileSync(resolve(dirname(id), place.file), "utf8")
      return {
        code: code.replace(place.expression, () => JSON.stringify(text)),
        map: null,
      }
    },
    buildEnd(error) {
      const missing = JSDOM_FILES.filter(({ module }) => !done.has(module))
      if (error === undefined && missing.length > 0) {
        this.error(
          `jsdom has no ${missing.map(({ module }) => module).join(", ")}; adapt JSDOM_FILES in vite.editor-corpus.config.ts to this jsdom release.`
        )
      }
    },
  }
}

export default defineConfig({
  // Only the program: nothing of public/ belongs beside it.
  publicDir: false,
  logLevel: "warn",
  plugins: [inlineJsdomFiles()],
  resolve: {
    alias: {
      "@": resolve(import.meta.dirname, "./src"),
    },
  },
  ssr: { noExternal: true, target: "node" },
  build: {
    ssr: resolve(import.meta.dirname, "scripts/editor-corpus/main.ts"),
    outDir: "dist-ssr",
    target: "node24",
    // The report names an exception by its class, which minifying renames.
    minify: false,
    // Over 500 kB by far, and nobody downloads it with a page.
    chunkSizeWarningLimit: 20_000,
    rolldownOptions: {
      // The site's extensions bring the React views of the editor's page,
      // whose "use client" lines mean nothing here.
      checks: { moduleLevelDirective: false },
      output: {
        entryFileNames: "editor-corpus.mjs",
        format: "es",
        codeSplitting: false,
      },
    },
  },
})
