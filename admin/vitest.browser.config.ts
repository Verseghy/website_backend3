import { resolve } from "node:path"
import tailwindcss from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineBrowserCommand, playwright } from "@vitest/browser-playwright"
import { defineConfig } from "vitest/config"

/**
 * The paste tests, the editing surface's tests and the round trip of the import
 * normaliser's outputs in real browsers
 * (`npm run test:browser`, run by the `Admin test` CI job after `npm test`;
 * editor.md §13.5).
 *
 * The paste filter reads the styles of clipboard HTML through each engine's
 * CSSOM (`src/rich-text/paste/inline-styles.ts`), and prosemirror-view reads
 * pasted HTML with the engine's parser, so every test of the filter's steps,
 * the degrade-safely suite and the paste extension's tests also run in
 * Chromium, Firefox and WebKit, through Vitest's browser mode with
 * Playwright's browsers
 * (`npx playwright install --with-deps chromium firefox webkit` first). The
 * same files run under jsdom with the other unit tests
 * (`vitest.config.ts`). Kept apart from `vitest.config.ts`, which runs every
 * unit test under jsdom, so `npm test` needs no browser.
 *
 * The round trip of the import normaliser's outputs
 * (`src/rich-text/normaliser-round-trip.test.ts`; data-migration.md §10, V13)
 * runs here too: loading and saving a body depends on each engine's own HTML
 * parser and CSSOM, and the editors use no jsdom. The check over the site's
 * own bodies runs under jsdom only (`scripts/editor-corpus/`, editor.md
 * §13.4): over the same bodies, the fixtures, both must find the same.
 *
 * Every engine builds the `<style>` sheets of a `DOMParser` document, and
 * jsdom does not; the filter reads a constructed sheet there instead, so
 * both runs exercise the same step 6.
 *
 * A `*.browser.test.tsx` file runs only here: it measures what jsdom does not
 * compute, the layout and the cascade of the admin's real stylesheets, or needs
 * an engine's own keys, clipboard and cursor
 * (`src/resources/SaveOnce.browser.test.tsx`), or its own drags, which start
 * only from the mouse ({@link mouse};
 * `src/components/tree/TreeDrag.browser.test.tsx`). The Tailwind plugin
 * compiles the stylesheets as in `vite.config.ts`. The paste tests load
 * no stylesheet.
 */

/**
 * The browser command `mouse`: one step of the page's own mouse, for a test
 * that looks at the page in the middle of a drag, which Vitest's
 * `userEvent.dragAndDrop` makes in one go.
 *
 * @param step - `move` to the point, or `down` or `up` where the mouse is.
 * @param x - the point in the test's own window, for `move`.
 * @param y - as `x`.
 */
const mouse = defineBrowserCommand<
  [step: "move" | "down" | "up", x?: number, y?: number]
>(async ({ iframe, page }, step, x = 0, y = 0) => {
  if (step !== "move") {
    await page.mouse[step]()
    return
  }
  // The test runs in a frame, which Vitest may place anywhere in the page.
  const frame = await iframe.owner().boundingBox()
  // Two moves: during a drag, Playwright's Chromium answers the move onto
  // another element with `dragenter` alone, and sends `dragover`, which a real
  // mouse repeats even at rest, with the next one.
  await page.mouse.move((frame?.x ?? 0) + x, (frame?.y ?? 0) + y - 1)
  await page.mouse.move((frame?.x ?? 0) + x, (frame?.y ?? 0) + y)
})

export default defineConfig({
  // Vitest serves its own pages; Vite must serve none. Its default, "spa",
  // answers a request for a missing file, such as the `/storage/...` images of
  // the editing surface's tests, with `index.html`, and starts to load the
  // whole admin behind it. With an empty Vite cache, as in CI, that finds
  // packages which no test imports (Vitest has the imports of every test file
  // scanned before the run), so Vite optimised them during the run, reloaded
  // the tests' pages, and some never became ready. Now the file is a 404.
  appType: "custom",
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": resolve(import.meta.dirname, "./src"),
    },
  },
  server: {
    fs: {
      // The round trip reads the import normaliser's fixtures, and the module
      // that reads them the sanitiser's too (src/test/stored-html.ts), as in
      // vitest.config.ts.
      allow: [
        import.meta.dirname,
        resolve(import.meta.dirname, "../tests/fixtures/regressions"),
        resolve(import.meta.dirname, "../tests/fixtures/normalise"),
      ],
    },
  },
  test: {
    include: [
      "src/rich-text/paste/*.test.ts",
      "src/rich-text/extensions/office-paste.test.ts",
      "src/rich-text/normaliser-round-trip.test.ts",
      "src/**/*.browser.test.tsx",
    ],
    setupFiles: ["./src/test/setup.ts"],
    restoreMocks: true,
    unstubGlobals: true,
    browser: {
      enabled: true,
      // Playwright starts a headless Chromium without scrollbars. With them,
      // as on Windows, a scrollbar takes room, which the preview's frame has
      // to give its page (`BodyPreview.browser.test.tsx`). The other two
      // engines show none that take room here, and have no such argument.
      provider: playwright({
        launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] },
      }),
      headless: true,
      commands: { mouse },
      // No screenshots: the suite asserts markup, not pixels.
      screenshotFailures: false,
      instances: [
        { browser: "chromium" },
        { browser: "firefox" },
        { browser: "webkit" },
      ],
    },
  },
})
