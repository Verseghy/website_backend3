/**
 * The weekly drift check (`site-drift.ts`, editor.md §13.7), against a local
 * site that is made from the committed copy, never the public one: that it
 * finds nothing when the site is as it was copied, finds one changed rule,
 * tells a changed site from one that does not answer and from one that has not
 * the article, asks for no more than one page view of that article, and says
 * nothing of what stands on the site.
 *
 * Nothing here needs backend3 or the admin.
 */
import { execFile } from "node:child_process"
import { readFileSync } from "node:fs"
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
  type Outcome,
  type Replica,
  targetOf,
} from "./site-drift.ts"

/** Words of the local site that no report may have. */
const TITLE = "Tehetséggondozóprogramsorozatunkmeghirdetésérőlszólóhosszúcím"
const TEXT = "Titokzatos szöveg"

/** The article that the check is told to open. */
const ARTICLE = 1207
const PAGE = `/posts/${String(ARTICLE)}`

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

/** The head of a page of the site, as far as the check looks at it. */
const HTML = { "Content-Type": "text/html; charset=utf-8" }

/**
 * Writes the pages of a site that shows a body as the copy does, as the public
 * one's server writes them: the scopes have Angular's numbers, the fonts and a
 * component's styles stand in the page, and the global stylesheet is a file,
 * which a browser without scripts gets from the `noscript`. The front page has
 * no link to an article, only the sign that its lists are still to come. The
 * header, which every page has, holds an `h1` too.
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
      .replaceAll("content-post", "content-sc85")
      .replaceAll("content-renderer", "content-sc31")
      .replaceAll("host-app", "host-sc112")
  expect(styles).toContain(change[0])
  const changed = angular(styles.replace(...change))
  // Section 1 of the copy is the site's global stylesheet.
  const components = changed.indexOf("[_nghost-sc112]")
  expect(components).toBeGreaterThan(0)

  const page = (content: string) => ({
    headers: {
      ...HTML,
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
  const header =
    '<verseghy-header><img src="/logo.png"><h1>Fejléc</h1></verseghy-header>'
  const article = angular(surroundings)
    .replace("<main>", `${header}$&`)
    .replace(
      'class="container">',
      `$&<h1 style="font-size: 24px">${TITLE}</h1><img src="/storage/index.jpg">`
    )
    .replace("</article>", `<p>${TEXT}</p>$&`)
  return {
    "/": page(
      `<verseghy-root>${header}<main><verseghy-loaders></verseghy-loaders></main></verseghy-root>`
    ),
    [PAGE]: page(article),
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

/** One page view: the article and its stylesheet, and not the front page. */
const PAGE_VIEW = [`GET ${PAGE}`, "GET /styles.css"]

/** What the check is told of a local site. */
const at = ({ origin }: LocalSite) => ({ site: origin, article: ARTICLE })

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
  const outcome = await checkSite(browser, at(site), replica, {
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
  expect(await checkSite(browser, at(site), replica, { bodies: [] })).toEqual({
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

test("takes the fonts of a page that links to them for the copy's too", async ({
  browser,
  replica,
  serve,
}) => {
  const site = await serve(siteOf(replica, undefined, LINKED_FONTS))
  expect(
    await checkSite(browser, at(site), replica, { bodies: SOME })
  ).toMatchObject({ kind: "same", fixtures: SOME.length })
  expect(site.asked).toEqual(PAGE_VIEW)
})

/** Sites that are not as they should be, and what is said of each. */
const ABSENT: readonly {
  readonly what: string
  /** What the site answers in place of its own answers. */
  readonly answers?: Readonly<Record<string, Answer>>
  /** A text of the article's page, and another in its place. */
  readonly change?: readonly [string, string]
  readonly outcome: Outcome
  readonly asked: readonly string[]
}[] = [
  {
    what: "an article with an error",
    answers: { [PAGE]: { status: 503 } },
    outcome: {
      kind: "unanswered",
      reason: "the article's document: status 503",
    },
    asked: [`GET ${PAGE}`],
  },
  {
    what: "an article that never comes",
    answers: { [PAGE]: { silent: true } },
    outcome: {
      kind: "unanswered",
      reason: "the article's document: no answer in time",
    },
    asked: [`GET ${PAGE}`],
  },
  {
    what: "a redirect to another host",
    answers: {
      [PAGE]: { status: 302, headers: { Location: "http://localhost:1/" } },
    },
    outcome: {
      kind: "unanswered",
      reason: "the article's document: a redirect to another host",
    },
    asked: [`GET ${PAGE}`],
  },
  {
    what: "redirects without an end",
    answers: { [PAGE]: { status: 302, headers: { Location: PAGE } } },
    outcome: {
      kind: "unanswered",
      reason: "the article's document: too many redirects",
    },
    asked: Array.from({ length: 6 }, () => `GET ${PAGE}`),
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
    // The files of a deploy are not the article.
    what: "an article whose stylesheet is gone",
    answers: { "/styles.css": { status: 404 } },
    outcome: {
      kind: "unanswered",
      reason: "the article's stylesheet: status 404",
    },
    asked: PAGE_VIEW,
  },
  ...[404, 410].map((status) => ({
    what: `an article with the status ${String(status)}`,
    answers: { [PAGE]: { status } },
    outcome: {
      kind: "no-article" as const,
      reason: `its page has the status ${String(status)}`,
    },
    asked: [`GET ${PAGE}`],
  })),
  {
    // What the public site sent for such a number on 2026-12-26: 200, its own
    // page around this element, and no article.
    what: "an article that the site no longer has",
    answers: {
      [PAGE]: {
        headers: HTML,
        body: "<verseghy-root><main><router-outlet></router-outlet><verseghy-page-not-found><h1>404</h1></verseghy-page-not-found></main></verseghy-root>",
      },
    },
    outcome: {
      kind: "no-article",
      reason: "the site shows its page for what it does not have",
    },
    asked: [`GET ${PAGE}`],
  },
  {
    what: "an article that leads to the front page",
    answers: { [PAGE]: { status: 302, headers: { Location: "/" } } },
    outcome: {
      kind: "no-article",
      reason: "its page holds neither its title nor its body",
    },
    asked: [`GET ${PAGE}`, "GET /", "GET /styles.css"],
  },
  // What a deploy that changes the page renderer sends: the article is there,
  // so another one, or another try, would change nothing.
  ...(
    [
      ["whose body stands in another element", ["<article", "<div"]],
      ["whose body stands elsewhere", ["<verseghy-page-renderer", "<x-body"]],
      ["with a second body", ["</article>", "$&<article></article>"]],
    ] as const
  ).map(([what, change]) => ({
    what: `an article ${what}`,
    change,
    outcome: {
      kind: "replaced" as const,
      what: "the article is on its page, but its body is not where the copied site has it",
    },
    asked: PAGE_VIEW,
  })),
  {
    what: "another site's article",
    answers: {
      [PAGE]: { headers: HTML, body: "<article><p>x</p></article>" },
    },
    outcome: {
      kind: "replaced",
      what: "the article's page is not made by the site that was copied",
    },
    asked: [`GET ${PAGE}`],
  },
  {
    what: "a page with other fonts",
    change: [COPIED_FONTS.replaceAll("<style", '<style nonce="site"'), ""],
    outcome: {
      kind: "replaced",
      what: "the article's page asks for no Roboto",
    },
    asked: PAGE_VIEW,
  },
]

for (const { what, answers, change = ["", ""], outcome, asked } of ABSENT) {
  test(`calls ${what} by its name`, async ({ browser, replica, serve }) => {
    const own = siteOf(replica)
    const article = own[PAGE]!
    expect(article.body).toContain(change[0])
    const site = await serve({
      ...own,
      [PAGE]: { ...article, body: article.body?.replace(change[0], change[1]) },
      ...answers,
    })
    expect(
      await checkSite(browser, at(site), replica, {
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
  expect(await checkSite(browser, at(site), replica, { bodies: SOME })).toEqual(
    {
      kind: "unanswered",
      reason: "the article's document: ECONNREFUSED",
    }
  )
})

test("measures an article whose own text holds another one", async ({
  browser,
  replica,
  serve,
}) => {
  const answers = siteOf(replica)
  const { body, ...rest } = answers[PAGE]!
  expect(body).toContain(`<p>${TEXT}</p>`)
  const site = await serve({
    ...answers,
    [PAGE]: {
      ...rest,
      body: body?.replace(`<p>${TEXT}</p>`, "<article>$&</article>"),
    },
  })
  expect(
    await checkSite(browser, at(site), replica, { bodies: SOME })
  ).toMatchObject({ kind: "same", fixtures: SOME.length })
})

test("follows a redirect of the site itself", async ({
  browser,
  replica,
  serve,
}) => {
  const answers = siteOf(replica)
  const site = await serve({
    ...answers,
    [PAGE]: { status: 301, headers: { Location: `${PAGE}/cikk` } },
    [`${PAGE}/cikk`]: answers[PAGE]!,
  })
  expect(
    await checkSite(browser, at(site), replica, { bodies: SOME })
  ).toMatchObject({ kind: "same", fixtures: SOME.length })
  expect(site.asked).toEqual([
    `GET ${PAGE}`,
    `GET ${PAGE}/cikk`,
    "GET /styles.css",
  ])
})

test.describe("the command", () => {
  /** The arguments for a local site. */
  const told = (site: LocalSite) => [
    "--site",
    site.origin,
    "--article",
    String(ARTICLE),
  ]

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
    const { code, output } = await run(...told(site))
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
    const { code, output } = await run(...told(site))
    expect(output).toMatch(
      /^The site has changed: .*\n(?: {2}[a-z0-9-]+ \(1280 px\): .*\btable 1 .*\n){20} {2}and \d+ more\n.*§12\.1 says what to do\.\n$/
    )
    expect(code).toBe(1)
    for (const own of [TITLE, TEXT, PAGE, site.origin]) {
      expect(output).not.toContain(own)
    }
    expect(site.asked).toEqual(PAGE_VIEW)
  })

  test("says that the site has changed when the article is there without its body", async ({
    replica,
    serve,
  }) => {
    const answers = siteOf(replica)
    const article = answers[PAGE]!
    const site = await serve({
      ...answers,
      [PAGE]: { ...article, body: article.body?.replace("<article", "<div") },
    })
    expect(await run(...told(site))).toEqual({
      code: 1,
      output:
        "The site has changed: the article is on its page, but its body is not where the copied site has it.\nThe preview „Jelenlegi honlap” shows bodies as the site no longer does. editor.md §12.1 says what to do.\n",
    })
  })

  test("says that a site which does not answer has not drifted", async ({
    serve,
  }) => {
    const site = await serve({ [PAGE]: { status: 503 } })
    expect(await run(...told(site))).toEqual({
      code: 3,
      output:
        "The site did not answer, which is no drift: the article's document: status 503. Nothing was measured. Run the check again later.\n",
    })
  })

  test("says what to do when the article is gone", async ({ serve }) => {
    const site = await serve({ [PAGE]: { status: 404 } })
    expect(await run(...told(site))).toEqual({
      code: 4,
      output:
        "Article 1207 cannot be measured, which is no drift: its page has the status 404. Nothing was measured. Open it on the site in a browser. When it is gone, choose another article that the site shows, and change the number in .github/workflows/site-drift.yml. When it is there, run the check again. When that gives the same answer, editor.md §12.1 says what to do.\n",
    })
    expect(site.asked).toEqual([`GET ${PAGE}`])
  })

  test("says what is wrong and how it is called", async ({ serve }) => {
    const site = await serve({})
    expect(await run("--site", site.origin)).toEqual({
      code: 2,
      output:
        "--article is missing. It is the number of any article that the site shows, as its address /posts/NUMBER has it.\nUsage: npm run site-drift -- --site https://HOST --article NUMBER\n",
    })
    expect(site.asked).toEqual([])
  })
})

test("says the kind of an error that it did not expect, and no more", () => {
  const error = new TypeError(`https://site.invalid${PAGE}: ${TEXT}`)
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

test("takes the origin of a site and the number of an article, and nothing else", () => {
  expect(
    targetOf(["--site", "https://site.invalid", "--article", "7"])
  ).toEqual({ site: "https://site.invalid", article: 7 })
  expect(targetOf(["--article=1207", "--site=http://127.0.0.1:81/"])).toEqual({
    site: "http://127.0.0.1:81",
    article: 1207,
  })
  for (const site of [
    [],
    ["--site="],
    ["--site", "site.invalid"],
    ["--site", "file:///x"],
    ["--site", "https://site.invalid/posts/1"],
    ["--site", "https://a:b@site.invalid"],
  ]) {
    expect(targetOf([...site, "--article", "7"]), site.join(" ")).toMatch(
      /^--site must be /
    )
  }
  const site = ["--site", "https://site.invalid"]
  expect(targetOf(site)).toMatch(/^--article is missing\. /)
  for (const article of [
    "",
    "0",
    "07",
    "-7",
    "+7",
    "7.5",
    "7e2",
    " 7",
    "7/../../x",
    "/posts/7",
    "x",
    "٧",
    "1234567890123456",
  ]) {
    expect(targetOf([...site, `--article=${article}`]), article).toMatch(
      /^--article must be the number of an article, in digits only/
    )
  }
  for (const others of [["--article"], ["7"], ["--articles", "7"]]) {
    expect(targetOf([...site, ...others]), others.join(" ")).toMatch(
      /^The command takes --site and --article, each with a value, /
    )
  }
})

test("is called by the scheduled workflow with both arguments", () => {
  const workflow = readFileSync(
    resolve(import.meta.dirname, "../../.github/workflows/site-drift.yml"),
    "utf8"
  )
  const command = /run: npm run --silent site-drift -- (.+)$/m.exec(workflow)
  // Otherwise it is the sentence that says what is wrong.
  expect(targetOf(command?.[1]?.split(" ") ?? [])).toHaveProperty("article")
})
