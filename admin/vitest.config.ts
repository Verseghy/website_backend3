import { resolve } from "node:path"
import react from "@vitejs/plugin-react"
import { defineConfig } from "vitest/config"

/**
 * Unit tests (`npm run test`, the `Admin test` CI job, ADR 0022 §3).
 *
 * Kept apart from `vite.config.ts` so tests never depend on build-only
 * settings (base path, dev proxy, source-commit validation). Playwright's
 * end-to-end tests in `e2e/` are not unit tests and are excluded. Every
 * test here runs under jsdom, but for the files that ask for Node.js alone;
 * `vitest.browser.config.ts` runs the paste tests and the editor's round trip
 * over the importer's fixtures again in Chromium, Firefox and WebKit
 * (`npm run test:browser`), and the `*.browser.test.tsx` files, which need a
 * real browser, only there.
 */
export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      "@": resolve(import.meta.dirname, "./src"),
    },
  },
  server: {
    fs: {
      // The stored-HTML serialiser's tests read the server's sanitiser
      // regression fixtures (editor.md §13.4, "Over every committed
      // fixture"), and the editor round trip reads the import normaliser's
      // fixture outputs (data-migration.md §12; src/test/stored-html.ts).
      // Vite serves nothing outside admin/ unless it is listed, so those
      // two directories are added here.
      allow: [
        import.meta.dirname,
        resolve(import.meta.dirname, "../tests/fixtures/regressions"),
        resolve(import.meta.dirname, "../tests/fixtures/normalise"),
      ],
    },
  },
  test: {
    environment: "jsdom",
    // Vitest's defaults, 5 and 10 seconds, are too short for correct tests on
    // a slow or loaded machine, above all the property tests. A longer limit
    // only makes a test that hangs fail later, so every machine gets it.
    testTimeout: 60_000,
    hookTimeout: 60_000,
    include: [
      "src/**/*.test.{ts,tsx}",
      "scripts/**/*.test.{mjs,ts}",
      "eslint-rules/**/*.test.mjs",
    ],
    exclude: [
      "node_modules/**",
      "e2e/**",
      "dist/**",
      "src/**/*.browser.test.tsx",
    ],
    // In this order: see src/test/finish-react-tasks.ts.
    setupFiles: ["./src/test/finish-react-tasks.ts", "./src/test/setup.ts"],
    restoreMocks: true,
    unstubGlobals: true,
  },
})
