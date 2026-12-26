/**
 * The command of the weekly drift check (editor.md §13.7;
 * `.github/workflows/site-drift.yml`), in `admin/`:
 * `npm run site-drift -- --site ORIGIN --article NUMBER`. `site-drift.ts` says
 * what it does, and why it is told the article.
 *
 * Its output is public, so it holds only names of fixtures and elements, and
 * numbers. Of an error that the check does not expect it says only the kind
 * (`brokenCheck`).
 *
 * Exit codes: 0 the site shows a body as the copy does, 1 it does not, 2 a
 * usage error or a broken check, 3 the site did not answer, 4 it answered
 * without the article, most likely because that is gone. After the last two
 * nothing is known of the site, and they fail a run too: a check that has
 * measured nothing for months must not look like one that has passed.
 */
import { chromium } from "@playwright/test"

import {
  brokenCheck,
  checkSite,
  type Difference,
  loadReplica,
  type Outcome,
  targetOf,
} from "./site-drift.ts"

/** How many bodies, and how many numbers of each, a report shows. */
const MOST_BODIES = 20
const MOST_NUMBERS = 4

const USAGE =
  "Usage: npm run site-drift -- --site https://HOST --article NUMBER"

const number = (value: number) => String(Math.round(value * 10) / 10)

/**
 * Writes the bodies that differ, one line each.
 *
 * @param differences - what differs.
 */
function table(differences: readonly Difference[]): string {
  const bodies = new Map<string, Difference[]>()
  for (const difference of differences) {
    const body = `${difference.fixture} (${String(difference.window)} px)`
    bodies.set(body, [...(bodies.get(body) ?? []), difference])
  }
  const lines = [...bodies].slice(0, MOST_BODIES).map(([body, all]) => {
    const shown = all
      .slice(0, MOST_NUMBERS)
      .map(
        ({ element, what, site, copy }) =>
          `${element} ${what} ${number(site)}, in the copy ${number(copy)}`
      )
    const rest = all.length - shown.length
    return `  ${body}: ${shown.join("; ")}${rest > 0 ? `; and ${String(rest)} more` : ""}`
  })
  const rest = bodies.size - lines.length
  return [...lines, ...(rest > 0 ? [`  and ${String(rest)} more`] : [])].join(
    "\n"
  )
}

/** What to do, for whoever reads the run. */
const NEXT =
  "The preview „Jelenlegi honlap” shows bodies as the site no longer does. editor.md §12.1 says what to do."

/**
 * Writes what the check found.
 *
 * @param outcome - what it found.
 * @param article - the number of the article that it was told to open.
 * @returns the text for whoever reads the run, and the command's exit code.
 */
function report(
  outcome: Outcome,
  article: number
): [text: string, code: number] {
  switch (outcome.kind) {
    case "same":
      return [
        `The site shows the ${String(outcome.fixtures)} golden bodies as the committed copy does (${String(outcome.elements)} elements measured).`,
        0,
      ]
    case "changed":
      return [
        `The site has changed: it does not show these bodies as the committed copy does.\n${table(outcome.differences)}\n${NEXT}`,
        1,
      ]
    case "replaced":
      return [`The site has changed: ${outcome.what}.\n${NEXT}`, 1]
    case "unanswered":
      return [
        `The site did not answer, which is no drift: ${outcome.reason}. Nothing was measured. Run the check again later.`,
        3,
      ]
    case "no-article":
      return [
        `Article ${String(article)} cannot be measured, which is no drift: ${outcome.reason}. Nothing was measured. Open it on the site in a browser. When it is gone, choose another article that the site shows, and change the number in .github/workflows/site-drift.yml. When it is there, run the check again. When that gives the same answer, editor.md §12.1 says what to do.`,
        4,
      ]
  }
}

const target = targetOf(process.argv.slice(2))
if (typeof target === "string") {
  console.error(`${target}\n${USAGE}`)
  process.exitCode = 2
} else {
  let step = "reading the copy"
  const fail = (error: unknown) => {
    console.error(brokenCheck(target.site, step, error))
    process.exitCode = 2
  }
  // Node.js would print the error, and end with the code of a changed site.
  process.on("uncaughtException", (error) => {
    fail(error)
    process.exit()
  })
  try {
    const replica = await loadReplica()
    step = "starting the browser"
    const browser = await chromium.launch()
    try {
      step = "measuring"
      const [text, code] = report(
        await checkSite(browser, target, replica),
        target.article
      )
      console.log(text)
      process.exitCode = code
    } finally {
      await browser.close()
    }
  } catch (error) {
    fail(error)
  }
}
