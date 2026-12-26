/**
 * The live sink chain (editor.md §13.6, P6), in Chromium, Firefox and WebKit
 * (the `engine-*` projects of `playwright.config.ts`): what the sanitiser
 * lets through stays harmless, and stays whole, on its way into the public
 * site's page, whose own code cleans nothing. `sink-chain.ts` says what the
 * chain is and `sink-chain-page.ts` what is checked at its end.
 *
 * Two sets of bodies go through it:
 *
 * - the fixtures: every golden body of the editor (`tests/fixtures/e1/`) and
 *   every regression output (`tests/fixtures/regressions/*.out.html`);
 * - the generated bodies: what the sanitiser of this commit made of every
 *   input of P1. `scripts/ci/sanitiser-outputs.sh` writes them to the
 *   directory that `RICH_TEXT_OUTPUTS_DIR` names, 512 of each generator in
 *   the `E2E` job and 20,000 in the nightly run. Without the variable these
 *   tests are skipped on a developer's machine and fail in CI.
 *
 * Every check is first seen to fail, on a body or a page that breaks it and
 * nothing else, while the bodies beside it pass. A chain in which nothing is
 * found because nothing was in the page fails too: the elements are counted.
 *
 * Nothing here needs backend3 or the admin.
 */
import { readdirSync, readFileSync } from "node:fs"
import { writeFile } from "node:fs/promises"
import { resolve } from "node:path"

import type { TestInfo } from "@playwright/test"

import { expect, unguardedTest as test } from "./fixtures.ts"
import { OUTPUTS_VARIABLE, readOutputs } from "./sanitised-outputs.ts"
import type { Check } from "./sink-chain-page.ts"
import {
  type ChainResult,
  type Departures,
  type Leg,
  LISTS,
  runChain,
  type StoredBody,
} from "./sink-chain.ts"

// The guard of the other specs would fail every test here: the page's policy
// is broken on purpose, once in every page. A trace would hold every body.
test.use({ trace: "off" })

const LEGS: readonly Leg[] = ["browser", "server"]

/** The most failing cases that one report and one file hold. */
const MOST_REPORTED = 5
const MOST_KEPT = 100

/**
 * Reads the bodies of a directory of fixtures.
 *
 * @param directory - below `tests/fixtures/`.
 * @param suffix - how the names of its bodies end.
 * @param label - what stands in front of their names in a report.
 */
function fixtures(
  directory: string,
  suffix: string,
  label: string
): StoredBody[] {
  const path = resolve(import.meta.dirname, "../../tests/fixtures", directory)
  return readdirSync(path)
    .filter((file) => file.endsWith(suffix))
    .sort()
    .map((file) => ({
      name: `${label} ${file.slice(0, -suffix.length)}`,
      stored: readFileSync(resolve(path, file), "utf8"),
    }))
}

/** The golden bodies and the regression outputs. */
const GOLDEN = fixtures("e1", ".html", "golden")
const REGRESSIONS = fixtures("regressions", ".out.html", "regression")

/**
 * Fails the test when a chain found something, and says what, where, and how
 * to see it again.
 *
 * @param result - what came of the chain.
 * @param testInfo - the running test; the failing cases go into its output
 *   directory as `failing-cases.jsonl`, which CI uploads.
 * @param repeat - how to make the same bodies again.
 */
async function expectClean(
  { failures }: ChainResult,
  testInfo: TestInfo,
  repeat: string
): Promise<void> {
  if (failures.length === 0) {
    return
  }
  await writeFile(
    testInfo.outputPath("failing-cases.jsonl"),
    failures
      .slice(0, MOST_KEPT)
      .map((failure) => `${JSON.stringify(failure)}\n`)
      .join("")
  )
  const lines = failures
    .slice(0, MOST_REPORTED)
    .map(
      ({ body, check, detail }) =>
        `${body?.name ?? "a page"}: ${check}: ${detail}\n    ${JSON.stringify(body?.stored.slice(0, 2000) ?? "")}`
    )
  throw new Error(
    `${String(failures.length)} findings at the end of the live sink chain, of which the first:\n${lines.join("\n")}\n${repeat}`
  )
}

test.describe("the checks", () => {
  /** Two bodies that are right. */
  const RIGHT = ["<p>before</p>", "<p>after</p>"].map((stored) => ({
    name: stored,
    stored,
  }))

  /** Bodies that break one check, or two that no body can break alone. */
  const PLANTED: readonly {
    readonly what: string
    readonly stored: string
    readonly checks: readonly Check[]
    /** The legs in which it is wrong; both when absent. */
    readonly legs?: readonly Leg[]
  }[] = [
    {
      what: "an image without an address, on which the site's step fails",
      stored: '<p>x<img alt="x"></p>',
      checks: ["step"],
      legs: ["browser"],
    },
    {
      what: "a handler that no browser knows",
      stored: '<p onsomething="x">x</p>',
      checks: ["handler"],
    },
    {
      what: "a handler that the policy stops",
      stored:
        '<p><img src="/storage/uploads/a.png" alt="" onerror="void 0"></p>',
      checks: ["handler", "violation"],
    },
    {
      what: "an element of another namespace",
      stored: "<p>x<svg></svg></p>",
      checks: ["namespace"],
    },
    {
      what: "an element that content-v1 does not have",
      stored: "<div>x</div>",
      checks: ["element"],
    },
    {
      what: "a comment",
      stored: "<p>x<!-- y --></p>",
      checks: ["comment"],
    },
    {
      what: "an attribute that the element may not have",
      stored: '<p href="/x" class="x">x</p>',
      checks: ["attribute"],
    },
    ...[
      "javascript:void 0",
      "java\tscript:void 0",
      "data:text/html,x",
      "//elsewhere.invalid/x",
      "//verseghy-gimnazium.net/x",
      "/\\elsewhere.invalid/x",
      "/storage/x.svg",
      "/storage/uploads/%2e%2e/X.HTML",
      // A server decodes a path before it looks for the file.
      "/%73torage/x.svg",
      "/x/..%2Fstorage/x.svg",
      "https://backend.verseghy-gimnazium.net/storage/x.svg",
      // The page's own host.
      "https://site.invalid/storage/x.svg",
      // From the front page.
      "storage/x.svg",
      // Without two slashes after the scheme, on a page of that scheme.
      "https:/storage/x.svg",
      "https:storage/x.svg",
      "http:/storage/x.svg",
      "http:storage/x.svg",
      "HTTPS:\\storage/x.svg",
      "ht\ttps:/storage/x.svg",
    ].map((href) => ({
      what: `a link to ${JSON.stringify(href)}`,
      stored: `<p><a href="${href}" target="_blank" rel="noopener noreferrer">x</a></p>`,
      checks: ["href"] as const,
    })),
    ...[
      "/uploads/a.png",
      "/storage/uploads/a.svg",
      "/storage/uploads/a.png?x",
      "/storage/uploads/a%2Fb.png",
    ].map((src) => ({
      what: `an image from ${JSON.stringify(src)}`,
      stored: `<p><img src="${src}" alt=""></p>`,
      checks: ["src"] as const,
    })),
    {
      // The step gives every image the images' origin; the server does not.
      what: "an image with a host in its address",
      stored:
        '<p><img src="https://elsewhere.invalid/storage/uploads/a.png" alt=""></p>',
      checks: ["src"],
      legs: ["server"],
    },
    ...[
      "/embed/AbCdEfGhIjK",
      "http://www.youtube.com/embed/AbCdEfGhIjK",
      "https://www.youtube.com:8443/embed/AbCdEfGhIjK",
      "https://user@www.youtube.com/embed/AbCdEfGhIjK",
      "https://:x@www.youtube.com/embed/AbCdEfGhIjK",
      "https://www.youtube.com/embed/AbCdEfGhIjK#x",
      "https://www.youtube.com.elsewhere.invalid/embed/AbCdEfGhIjK",
      "https://www.youtube.com/watch/AbCdEfGhIjK",
      "https://www.youtube.com/embed/AbCdEfGhIjKl",
      "https://www.youtube.com/embed/AbCdEfGhIj/",
      "https://www.youtube.com/embed/videoseries",
      "https://www.youtube.com/embed/AbCdEfGhIjK?autoplay=1",
      "https://www.youtube.com/embed/AbCdEfGhIjK?list=a&start=1",
      "https://www.youtube.com/embed/AbCdEfGhIjK?start=x",
      "https://padlet.com/embed/KEY?start=1",
    ].map((src) => ({
      what: `an embed of ${JSON.stringify(src)}`,
      stored: `<iframe src="${src}"></iframe>`,
      checks: ["src"] as const,
    })),
    {
      // The first parser keeps it, the second reads a line feed.
      what: "a text that changes when it is read a second time",
      stored: "<p>x&#13;y</p>",
      checks: ["text"],
    },
    {
      // The site's step reads it by the rules of quirks mode, in which a
      // table does not end a paragraph; the page does not.
      what: "a table in a paragraph",
      stored: "<p>x<table><tbody><tr><td>y</td></tr></tbody></table></p>",
      checks: ["outline"],
    },
    {
      // An element that ends a paragraph for browsers, and is younger than
      // domino.
      what: "an element that the server's parser nests in another way",
      stored: "<p>x<search>y</search></p>",
      checks: ["element", "outline"],
    },
  ]

  for (const leg of LEGS) {
    test(`fail on a planted body and on nothing else (${leg})`, async ({
      context,
    }) => {
      // All of them in one page, with a right body before each of them.
      const { failures } = await runChain(
        context,
        leg,
        PLANTED.flatMap(({ what, stored }) => [
          { name: `before ${what}`, stored: "<p>x</p>" },
          { name: what, stored },
        ])
      )
      const actual: Record<string, Check[]> = {}
      for (const { body, check } of failures) {
        const name = body?.name ?? "a page"
        actual[name] = [...new Set([...(actual[name] ?? []), check])].sort()
      }
      expect(actual).toEqual(
        Object.fromEntries(
          PLANTED.filter(({ legs = LEGS }) => legs.includes(leg)).map(
            ({ what, checks }) => [what, checks]
          )
        )
      )
    })

    test(`fail on a request that is no image's and no embed's (${leg})`, async ({
      context,
    }) => {
      // The page cannot tell whose request it is, only what was asked for.
      const { failures, refused } = await runChain(context, leg, [
        ...RIGHT,
        {
          name: "planted",
          stored:
            '<p style="background-image: url(https://elsewhere.invalid/a.png)">x</p>',
        },
      ])
      expect(failures).toEqual([
        {
          body: null,
          check: "request",
          detail: "the page asked for https://elsewhere.invalid/a.png",
        },
      ])
      expect(refused).toBe(1)
    })

    test(`refuse a page that is not the site's (${leg})`, async ({
      context,
    }) => {
      const run = (departures: Departures) =>
        runChain(context, leg, RIGHT, departures)
      // The page itself breaks the policy, and no body does.
      const { failures } = await run({
        replace: ["<title>", "<script>0</script><title>"],
      })
      expect(failures.map(({ body, check }) => [body, check])).toEqual([
        [null, "violation"],
      ])
      await expect(run({ replace: ["<!DOCTYPE html>", ""] })).rejects.toThrow(
        "The page is in quirks mode"
      )
      // The page's own script is asked for, and never stopped.
      await expect(run({ policy: null, limit: 2000 })).rejects.toThrow(
        "The page still waits for the violation of its own script"
      )
    })
  }

  test("find a body that stands in another one's article (server)", async ({
    context,
  }) => {
    // No body can do this without another fault, so the page is changed: the
    // first article is never closed.
    const { failures } = await runChain(context, "server", RIGHT, {
      replace: ["</article>", ""],
    })
    expect(new Set(failures.map(({ check }) => check))).toContain("article")
  })
})

for (const leg of LEGS) {
  test(`every golden body and regression output comes through whole (${leg})`, async ({
    context,
  }, testInfo) => {
    // Both directories were read.
    expect(GOLDEN.length).toBeGreaterThan(100)
    expect(REGRESSIONS.length).toBeGreaterThan(20)

    const result = await runChain(context, leg, [...GOLDEN, ...REGRESSIONS])
    await expectClean(result, testInfo, "The bodies are in tests/fixtures/.")

    // Every body was looked at.
    expect(result.checked).toBe(GOLDEN.length + REGRESSIONS.length)
    // Every element of content-v1 was there, and nothing else.
    expect(Object.keys(result.seen).sort()).toEqual([...LISTS.tags].sort())
    // The images and the embeds asked for their files, and were refused.
    expect(result.refused).toBeGreaterThan(0)
  })

  test(`every generated body comes through whole (${leg})`, async ({
    context,
  }, testInfo) => {
    const directory = process.env[OUTPUTS_VARIABLE]
    if (directory === undefined || directory === "") {
      // The job must never pass because its input was forgotten.
      expect(
        process.env.CI,
        `${OUTPUTS_VARIABLE} is not set: run scripts/ci/sanitiser-outputs.sh first`
      ).toBeUndefined()
      test.skip(true, `${OUTPUTS_VARIABLE} names no directory`)
      return
    }
    const tags = new Set<string>()
    for (const { generator, seed, cases } of await readOutputs(directory)) {
      // The slowest engine took 12 ms for a body on a busy machine.
      testInfo.setTimeout(testInfo.timeout + cases.length * 40)
      const result = await runChain(
        context,
        leg,
        cases.map(({ input, output }, index) => ({
          name: `${generator} ${String(index + 1)}`,
          stored: output,
          input,
        }))
      )
      await expectClean(
        result,
        testInfo,
        `The number is the line of ${generator}.jsonl, where the input stands. The same cases again: bash scripts/ci/sanitiser-outputs.sh --cases ${String(cases.length)} --seed ${String(seed)} --out DIR, then ${OUTPUTS_VARIABLE}=DIR npx playwright test e2e/sink-chain.spec.ts in admin/. Its input, shortened, becomes a fixture of tests/fixtures/regressions/.`
      )
      // Every one of them was looked at, in whatever page it stood.
      expect(result.checked, generator).toBe(cases.length)
      // The outputs held elements, and the page showed them. Most of what the
      // generators write is refused, so many bodies are text or empty: the
      // poorer one leaves about 16 elements in 100 cases.
      const elements = Object.values(result.seen).reduce((a, b) => a + b, 0)
      expect(elements, generator).toBeGreaterThan(cases.length / 16)
      for (const tag of Object.keys(result.seen)) {
        tags.add(tag)
      }
    }
    // Together they reach most tags of content-v1; 512 cases of each held
    // about 23 of the 26.
    expect(tags.size).toBeGreaterThan(LISTS.tags.length / 2)
  })
}
