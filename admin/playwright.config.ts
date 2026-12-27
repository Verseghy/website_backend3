import { defineConfig, devices } from "@playwright/test"

/**
 * End-to-end tests (`npm run e2e`, the `E2E` CI job, ADR 0022 §3).
 *
 * They run against the built admin served by a running backend3, never the
 * Vite dev server (ADR 0004 "What must be true"): CI builds `admin/dist`,
 * starts backend3 with `LOCO_ENV=e2e` on port 5150 and waits for `/_ping`
 * first. There is deliberately no `webServer` entry; starting backend3 is the
 * caller's job.
 *
 * `baseURL` is the admin's root. The tests navigate with root-absolute paths
 * (`/admin/about`): a relative `about` would resolve against a base without a
 * trailing slash to `/about`, outside the admin.
 *
 * The admin runs in Chromium, in two projects. Every admin test signs in with
 * the one seed account (ADR 0040), in parallel, and a sign-out ends every
 * session of that account (ADR 0006 §2), as a password change does. A sign-out among the other tests
 * would therefore end their sessions mid-test. So the files that sign out
 * (`SIGN_OUT_SPECS`) run in the `sign-out` project, which Playwright starts
 * only after every test of the `chromium` project has passed, and each of them
 * runs its tests one after another (`mode: "serial"`).
 *
 * Four files run in all three engines instead (`ENGINE_SPECS`), in the three
 * `engine-*` projects: `e2e/storage.spec.ts`, the files under `/storage`
 * (editor.md §13 P9); `e2e/body-preview-engines.spec.ts`, the isolation and
 * the geometry of the body editor's preview (editor.md §12.2, §13.7);
 * `e2e/revision-view-engines.spec.ts`, the frames of the history panel, in
 * which nothing is allowed (editor.md §12.3); and `e2e/sink-chain.spec.ts`,
 * what the sanitiser writes in the public site's page (editor.md §13.6 P6),
 * which needs no backend3.
 * Each project has its PDF viewer on for the first of them, as in the
 * browsers people use: Playwright's default Chromium is
 * the headless shell, which has no PDF viewer, so the full Chromium build runs
 * it (`channel: "chromium"`, new headless mode); and Playwright's Firefox
 * turns pdf.js off by default (`pdfjs.disabled`), so the project turns it back
 * on. Playwright's WebKit for Linux has no PDF viewer at all. CI installs all
 * three (`npx playwright install --with-deps`). The three sign in to nothing,
 * so a sign-out cannot touch them, and they run beside the admin projects.
 */

/**
 * The most time that one test may take, and the most that one `expect` waits:
 * guards against a test that hangs, not times that a test is meant to need. An
 * `expect` ends as soon as the page shows what it waits for, so a longer limit
 * makes no passing test slower, and a page that never shows it still fails.
 * Playwright's own 30 and 5 seconds were reached by pages that did everything
 * right: on a machine that other jobs keep busy, a page of the admin takes
 * several seconds to render, and React may put off a change of page for five
 * seconds by itself while other updates go on.
 *
 * What the admin takes away by itself would be gone before such a wait ends,
 * and a check that it was there, or that a press took it away, would say
 * nothing: so the notices, which a person sees for 4 or 10 seconds, stay in
 * the tests until something closes them (`keepNotices` in
 * `e2e/sonner-notices.ts`).
 */
const TEST_LIMIT_MS = 90_000
/** See {@link TEST_LIMIT_MS}. */
const EXPECT_LIMIT_MS = 15_000

/** The spec files whose tests end the seed account's sessions. */
const SIGN_OUT_SPECS = /[/\\]sign-out\.spec\.ts$/

/** The specs that run in all three engines, and only in these projects. */
const ENGINE_SPECS =
  /[/\\](body-preview-engines|revision-view-engines|sink-chain|storage)\.spec\.ts$/

export default defineConfig({
  testDir: "./e2e",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  // No retries: a flaky routing or CSP check is a defect to fix, not to hide.
  retries: 0,
  // An admin that no test gets into fails every test, each at its limit. CI
  // stops after 20, so that the job still uploads the report within its own
  // time limit.
  maxFailures: process.env.CI ? 20 : 0,
  timeout: TEST_LIMIT_MS,
  // `toPass` has no limit of its own by default.
  expect: {
    timeout: EXPECT_LIMIT_MS,
    toPass: { timeout: EXPECT_LIMIT_MS },
  },
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: "http://localhost:5150/admin",
    locale: "hu-HU",
    timezoneId: "Europe/Budapest",
    trace: "retain-on-failure",
  },
  projects: [
    {
      name: "chromium",
      use: { ...devices["Desktop Chrome"] },
      testIgnore: [SIGN_OUT_SPECS, ENGINE_SPECS],
    },
    {
      name: "sign-out",
      use: { ...devices["Desktop Chrome"] },
      testMatch: SIGN_OUT_SPECS,
      // After every other admin test: see the documentation above.
      dependencies: ["chromium"],
    },
    {
      name: "engine-chromium",
      testMatch: ENGINE_SPECS,
      use: { ...devices["Desktop Chrome"], channel: "chromium" },
    },
    {
      name: "engine-firefox",
      testMatch: ENGINE_SPECS,
      use: {
        ...devices["Desktop Firefox"],
        launchOptions: { firefoxUserPrefs: { "pdfjs.disabled": false } },
      },
    },
    {
      name: "engine-webkit",
      testMatch: ENGINE_SPECS,
      use: { ...devices["Desktop Safari"] },
    },
  ],
})
