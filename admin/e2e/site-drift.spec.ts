/**
 * The weekly drift check (`site-drift.ts`, editor.md §13.7), against a local
 * site that is made from the committed copy, never the public one: that it
 * finds nothing when the site is as it was copied, finds one changed rule,
 * tells a changed site from one that does not answer, asks for no more than a
 * page view, and says nothing of what stands on the site.
 *
 * Nothing here needs backend3 or the admin.
 */
import { execFile } from "node:child_process"
import { createServer } from "node:http"
import type { AddressInfo } from "node:net"
import { resolve } from "node:path"
import { promisify } from "node:util"

import { expect, unguardedTest as base } from "./fixtures.ts"
import {
  brokenCheck,
  checkSite,
  differences,
  loadReplica,
  newestArticle,
  originOf,
  type Outcome,
  type Replica,
} from "./site-drift.ts"

/** Words of the local site that no report may have. */
const TITLE = "Tehetséggondozóprogramsorozatunkmeghirdetésérőlszólóhosszúcím"
const TEXT = "Titokzatos szöveg"
const NEWEST = "/posts/1207"

/**
 * The fonts in the head of the site's pages. The production build of Angular
 * copies Google's stylesheet into the page, where its files stay Google's;
 * these are its rules, shortened, with invented names of the files.
 */
const COPIED_FONTS = `<style type="text/css">${[300, 400, 700]
  .map(
    (weight) =>
      `@font-face{font-family:'Roboto';font-style:normal;font-weight:${String(weight)};font-display:swap;src:url(https://fonts.gstatic.com/s/roboto/v1/${String(weight)}.woff2) format('woff2');}`
  )
  .join("")}</style>`

/** The same as the site's source has it, and a build without optimisation. */
const LINKED_FONTS =
  '<link href="https://fonts.googleapis.com/css?family=Cabin|Open+Sans|Roboto:300,300i,400,700&amp;display=swap" rel="stylesheet">'

/** What a local site answers for one path. */
interface Answer {
  readonly status?: number
  readonly headers?: Readonly<Record<string, string>>
  readonly body?: string
  /** No answer ever comes. */
  readonly silent?: boolean
}

/**
 * Writes the pages of a site that shows a body as the copy does, as the public
 * one's server writes them: the scopes have Angular's numbers, the fonts and a
 * component's styles stand in the page, and the global stylesheet is a file,
 * which a browser without scripts gets from the `noscript`.
 *
 * @param replica - the copy.
 * @param change - a text of the stylesheet, and another in its place.
 * @param fonts - what the head has for the fonts.
 * @returns the answers by path.
 */
function siteOf(
  { styles, surroundings }: Replica,
  change: readonly [string, string] = ["", ""],
  fonts = COPIED_FONTS
): Record<string, Answer> {
  const angular = (text: string) =>
    text
      .replaceAll("content-post", "content-serverApp-c85")
      .replaceAll("content-renderer", "content-serverApp-c31")
      .replaceAll("host-app", "host-serverApp-c112")
  expect(styles).toContain(change[0])
  const changed = angular(styles.replace(...change))
  // Section 1 of the copy is the site's global stylesheet.
  const components = changed.indexOf("[_nghost-serverApp-c112]")
  expect(components).toBeGreaterThan(0)

  const page = (content: string) => ({
    headers: {
      "Content-Type": "text/html; charset=utf-8",
      // A site may well have one, which lets its own styles through and not
      // the fonts that the check adds.
      "Content-Security-Policy":
        "style-src 'self' https: 'nonce-site'; style-src-attr 'unsafe-inline'",
    },
    body: (
      '<!DOCTYPE html><html lang="hu"><head><meta charset="utf-8">' +
      `<title>${TITLE}</title><base href="/">` +
      fonts +
      `<link rel="stylesheet" href="styles.css" media="print" onload="this.media='all'">` +
      '<noscript><link rel="stylesheet" href="styles.css"></noscript>' +
      `<style>${changed.slice(components)}</style></head>` +
      `<body>${content}<script src="main.js"></script></body></html>`
    ).replaceAll("<style", '<style nonce="site"'),
  })
  const article = angular(surroundings)
    .replace(
      "<main>",
      `<verseghy-header><img src="/logo.png">Fejléc</verseghy-header><main>`
    )
    .replace(
      'class="container">',
      `$&<h1 style="font-size: 24px">${TITLE}</h1><img src="/storage/index.jpg">`
    )
    .replace("</article>", `<p>${TEXT}</p>$&`)
  return {
    "/": page(
      `<verseghy-root><a href="/posts/980">a</a><a href="${NEWEST}">b</a><a href="/posts/1206">c</a></verseghy-root>`
    ),
    [NEWEST]: page(article),
    "/styles.css": {
      headers: { "Content-Type": "text/css" },
      body: changed.slice(0, components),
    },
  }
}

/** A site on this machine. */
interface LocalSite {
  readonly origin: string
  /** Every request that came, such as `GET /`. */
  readonly asked: readonly string[]
}

const test = base.extend<{ serve: typeof startSite }, { replica: Replica }>({
  replica: [
    // eslint-disable-next-line no-empty-pattern -- Playwright wants a pattern.
    async ({}, runTest) => {
      await runTest(await loadReplica())
    },
    { scope: "worker" },
  ],
  // eslint-disable-next-line no-empty-pattern -- as above.
  serve: async ({}, runTest) => {
    const stops: (() => Promise<void>)[] = []
    await runTest(async (answers) => {
      const { stop, ...site } = await startSite(answers)
      stops.push(stop)
      return { ...site, stop }
    })
    await Promise.all(stops.map((stop) => stop()))
  },
})

/** Starts a site; the test stops it. */
async function startSite(
  answers: Readonly<Record<string, Answer>>
): Promise<LocalSite & { stop: () => Promise<void> }> {
  const asked: string[] = []
  const server = createServer((request, response) => {
    const path = request.url ?? ""
    asked.push(`${request.method ?? ""} ${path}`)
    const {
      status,
      headers = {},
      body,
      silent,
    } = answers[path] ?? {
      status: 404,
    }
    if (!silent) {
      response.writeHead(status ?? 200, { ...headers }).end(body)
    }
  })
  await new Promise<void>((resolve) => {
    server.listen(0, "127.0.0.1", resolve)
  })
  const { port } = server.address() as AddressInfo
  return {
    origin: `http://127.0.0.1:${String(port)}`,
    asked,
    stop: async () => {
      server.closeAllConnections()
      await new Promise((resolve) => server.close(resolve))
    },
  }
}

// A trace of some hundred measurements takes longer than they do.
test.use({ trace: "off" })

/** One page view: the front page, the article and its stylesheet. */
const PAGE_VIEW = ["GET /", `GET ${NEWEST}`, "GET /styles.css"]

/** A few bodies, for the tests in which it does not matter which. */
const SOME = [
  "canonical-aligned-paragraph",
  "table-merged-cells",
  "media-image",
]

test("finds one changed rule, and says which elements it moves", async ({
  browser,
  replica,
  serve,
}) => {
  const site = await serve(
    siteOf(replica, ["padding: 0.5rem", "padding: 0.8rem"])
  )
  const outcome = await checkSite(browser, site.origin, replica, {
    bodies: SOME,
  })
  expect(outcome.kind).toBe("changed")
  const { differences } = outcome as Outcome & { kind: "changed" }
  // Only one of them has cells, and it has them in both windows.
  expect([
    ...new Set(
      differences.map(({ fixture, window }) => `${fixture} ${String(window)}`)
    ),
  ]).toEqual(["table-merged-cells 1280", "table-merged-cells 500"])
  expect(differences.map(({ element }) => element)).toContain("td 1")
})

test("finds a text column of another width", async ({
  browser,
  replica,
  serve,
}) => {
  const site = await serve(
    siteOf(replica, ["max-width: 1000px", "max-width: 1100px"])
  )
  expect(
    await checkSite(browser, site.origin, replica, { bodies: [] })
  ).toEqual({
    kind: "changed",
    differences: [
      ["article 1", "x", 90, 140],
      ["article 1", "width", 1100, 1000],
    ].map(([element, what, site, copy]) => ({
      fixture: "the text's column",
      window: 1280,
      element,
      what,
      site,
      copy,
    })),
  })
})

test("compares every box, and tells other elements from moved ones", () => {
  const box = { element: "p 1", x: 1, y: 2, width: 3, height: 4 }
  expect(differences("a", 500, [box], [{ ...box, x: 2 }])).toEqual([])
  for (const what of ["x", "y", "width", "height"] as const) {
    expect(
      differences("a", 500, [{ ...box, [what]: box[what] - 1.1 }], [box])
    ).toEqual([
      {
        fixture: "a",
        window: 500,
        element: "p 1",
        what,
        site: box[what] - 1.1,
        copy: box[what],
      },
    ])
  }
  expect(
    differences("a", 500, [box, { ...box, element: "td 1" }], [box])
  ).toEqual([
    {
      fixture: "a",
      window: 500,
      element: "all",
      what: "count",
      site: 2,
      copy: 1,
    },
  ])
})

test("takes the article with the highest number", () => {
  const page = (links: string) => `<verseghy-root ng-version="14">${links}`
  expect(
    newestArticle(
      page(
        '<a href="/posts/980"></a><a class="x" href="/posts/1207"></a><a href="/posts/99/x"></a><a href="/pages/5000"></a>'
      )
    )
  ).toBe("/posts/1207")
})

test("takes the fonts of a page that links to them for the copy's too", async ({
  browser,
  replica,
  serve,
}) => {
  const site = await serve(siteOf(replica, undefined, LINKED_FONTS))
  expect(
    await checkSite(browser, site.origin, replica, { bodies: SOME })
  ).toMatchObject({ kind: "same", fixtures: SOME.length })
  expect(site.asked).toEqual(PAGE_VIEW)
})

/** Sites that are not as they should be, and what is said of each. */
const ABSENT: readonly {
  readonly what: string
  /** What the site answers in place of its own answers. */
  readonly answers?: Readonly<Record<string, Answer>>
  /** A text that the article's page has not. */
  readonly without?: string
  readonly outcome: Outcome
  readonly asked: readonly string[]
}[] = [
  {
    what: "a front page with an error",
    answers: { "/": { status: 503 } },
    outcome: { kind: "unanswered", reason: "the front page: status 503" },
    asked: ["GET /"],
  },
  {
    what: "a front page that never comes",
    answers: { "/": { silent: true } },
    outcome: {
      kind: "unanswered",
      reason: "the front page: no answer in time",
    },
    asked: ["GET /"],
  },
  {
    what: "a redirect to another host",
    answers: {
      "/": { status: 302, headers: { Location: "http://localhost:1/" } },
    },
    outcome: {
      kind: "unanswered",
      reason: "the front page: a redirect to another host",
    },
    asked: ["GET /"],
  },
  {
    what: "redirects without an end",
    answers: { "/": { status: 302, headers: { Location: "/" } } },
    outcome: {
      kind: "unanswered",
      reason: "the front page: too many redirects",
    },
    asked: Array.from({ length: 6 }, () => "GET /"),
  },
  {
    what: "a front page without articles",
    answers: { "/": { body: "<verseghy-root></verseghy-root>" } },
    outcome: {
      kind: "unanswered",
      reason: "the front page has no link to an article",
    },
    asked: ["GET /"],
  },
  {
    what: "an article with an error",
    answers: { [NEWEST]: { status: 500 } },
    outcome: {
      kind: "unanswered",
      reason: "the article's document: status 500",
    },
    asked: ["GET /", `GET ${NEWEST}`],
  },
  {
    what: "an article without its body",
    answers: {
      [NEWEST]: {
        headers: { "Content-Type": "text/html" },
        body: "<verseghy-root></verseghy-root>",
      },
    },
    outcome: {
      kind: "unanswered",
      reason: "the article's page has 0 bodies, not one",
    },
    asked: ["GET /", `GET ${NEWEST}`],
  },
  {
    what: "an article without its stylesheet",
    answers: { "/styles.css": { status: 502 } },
    outcome: {
      kind: "unanswered",
      reason: "the article's stylesheet: status 502",
    },
    asked: PAGE_VIEW,
  },
  {
    what: "another site's front page",
    answers: { "/": { body: "<h1>x</h1>" } },
    outcome: {
      kind: "replaced",
      what: "the front page is not made by the site that was copied",
    },
    asked: ["GET /"],
  },
  {
    what: "another site's article",
    answers: {
      [NEWEST]: {
        headers: { "Content-Type": "text/html" },
        body: "<article><p>x</p></article>",
      },
    },
    outcome: {
      kind: "replaced",
      what: "the article's page is not made by the site that was copied",
    },
    asked: ["GET /", `GET ${NEWEST}`],
  },
  {
    what: "a page with other fonts",
    without: COPIED_FONTS.replaceAll("<style", '<style nonce="site"'),
    outcome: {
      kind: "replaced",
      what: "the article's page asks for no Roboto",
    },
    asked: PAGE_VIEW,
  },
]

for (const { what, answers, without = "", outcome, asked } of ABSENT) {
  test(`calls ${what} by its name`, async ({ browser, replica, serve }) => {
    const own = siteOf(replica)
    const article = own[NEWEST]!
    expect(article.body).toContain(without)
    const site = await serve({
      ...own,
      [NEWEST]: { ...article, body: article.body?.replace(without, "") },
      ...answers,
    })
    expect(
      await checkSite(browser, site.origin, replica, {
        bodies: SOME,
        timeout: 3_000,
      })
    ).toEqual(outcome)
    expect(site.asked).toEqual(asked)
  })
}

test("calls a site that is not there by its name", async ({
  browser,
  replica,
  serve,
}) => {
  const site = await serve({})
  await site.stop()
  expect(
    await checkSite(browser, site.origin, replica, { bodies: SOME })
  ).toEqual({ kind: "unanswered", reason: "the front page: ECONNREFUSED" })
})

test("follows a redirect of the site itself", async ({
  browser,
  replica,
  serve,
}) => {
  const answers = siteOf(replica)
  const site = await serve({
    ...answers,
    "/": { status: 301, headers: { Location: "/fooldal" } },
    "/fooldal": answers["/"]!,
  })
  expect(
    await checkSite(browser, site.origin, replica, { bodies: SOME })
  ).toMatchObject({ kind: "same", fixtures: SOME.length })
  expect(site.asked).toEqual(["GET /", "GET /fooldal", ...PAGE_VIEW.slice(1)])
})

test.describe("the command", () => {
  /** Runs the command as the scheduled workflow does. */
  const run = async (...args: string[]) => {
    try {
      const { stdout, stderr } = await promisify(execFile)(
        process.execPath,
        ["e2e/site-drift-cli.ts", ...args],
        { cwd: resolve(import.meta.dirname, "..") }
      )
      return { code: 0, output: stdout + stderr }
    } catch (error) {
      const { code, stdout, stderr } = error as {
        code: number
        stdout: string
        stderr: string
      }
      return { code, output: stdout + stderr }
    }
  }

  test("finds nothing on a site that shows bodies as the copy does", async ({
    replica,
    serve,
  }) => {
    const site = await serve(siteOf(replica))
    const { code, output } = await run("--site", site.origin)
    const [, fixtures, elements] =
      /^The site shows the (\d+) golden bodies as the committed copy does \((\d+) elements measured\)\.\n$/.exec(
        output
      ) ?? [output]
    expect(code, output).toBe(0)
    // It did measure: every golden body, of several elements each, twice.
    expect(Number(fixtures)).toBeGreaterThan(100)
    expect(Number(elements)).toBeGreaterThan(Number(fixtures) * 2 * 3)
    // No script, no image, no icon, and nothing twice.
    expect(site.asked).toEqual(PAGE_VIEW)
  })

  test("says what has changed in names and numbers, never what stands on the site", async ({
    replica,
    serve,
  }) => {
    const site = await serve(
      siteOf(replica, ["padding: 0.5rem", "padding: 0.8rem"])
    )
    const { code, output } = await run("--site", site.origin)
    expect(output).toMatch(
      /^The site has changed: .*\n(?: {2}[a-z0-9-]+ \(1280 px\): .*\btable 1 .*\n){20} {2}and \d+ more\n.*§12\.1 says what to do\.\n$/
    )
    expect(code).toBe(1)
    for (const own of [TITLE, TEXT, NEWEST, site.origin]) {
      expect(output).not.toContain(own)
    }
    expect(site.asked).toEqual(PAGE_VIEW)
  })

  test("says that a site which does not answer has not drifted", async ({
    serve,
  }) => {
    const site = await serve({ "/": { status: 503 } })
    expect(await run("--site", site.origin)).toEqual({
      code: 3,
      output:
        "The site did not answer, which is no drift: the front page: status 503. Nothing was measured. Run the check again later.\n",
    })
  })

  test("says how it is called", async () => {
    expect(await run()).toEqual({
      code: 2,
      output: "Usage: npm run site-drift -- --site https://HOST\n",
    })
  })
})

test("says the kind of an error that it did not expect, and no more", () => {
  const error = new TypeError(`https://site.invalid${NEWEST}: ${TEXT}`)
  const said = (kind: string) =>
    `The check itself failed while measuring: ${kind}. To see more, run it against a local site (e2e/site-drift.spec.ts).`
  expect(brokenCheck("https://site.invalid", "measuring", error)).toBe(
    said("TypeError")
  )
  // Anything can be thrown.
  expect(brokenCheck("https://site.invalid", "measuring", TEXT)).toBe(
    said("string")
  )
  // Whoever looks for the cause does so with a site of their own.
  const local = brokenCheck("http://127.0.0.1:81", "measuring", error)
  expect(local).toContain(`${said("TypeError")}\n`)
  expect(local).toContain(TEXT)
})

test("takes the origin of a site and nothing else", () => {
  expect(originOf(["--site", "https://site.invalid"])).toBe(
    "https://site.invalid"
  )
  expect(originOf(["--site=http://127.0.0.1:81/"])).toBe("http://127.0.0.1:81")
  for (const args of [
    [],
    ["--site"],
    ["--site", "site.invalid"],
    ["--site", "file:///x"],
    ["--site", "https://site.invalid/posts/1"],
    ["--site", "https://a:b@site.invalid"],
    ["--article", "1"],
  ]) {
    expect(originOf(args), args.join(" ")).toBeNull()
  }
})
