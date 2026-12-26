/**
 * The weekly drift check of the preview's copy of the live site (editor.md
 * §13.7): does the public site still show a body as the committed copy
 * (`src/rich-text/preview/angular/`) does? The site is deployed on its own, so
 * nothing in this repository changes when it does.
 *
 * It opens one article of the site in a browser, puts the editor's golden
 * bodies (`tests/fixtures/e1/`) into that page's own `article`, in the browser
 * alone, and compares the place and the size of every element with those in
 * the copy, as `body-preview-engines.spec.ts` compares the surfaces.
 *
 * Which article it is does not matter, because its body is replaced and what
 * stands beside it is taken out. So whoever calls the check names one, by its
 * number. The check cannot find one itself: the site's server writes no link
 * to an article into the front page or the archive, whose lists it leaves to
 * the visitor's browser, and no script runs here.
 *
 * What it asks of the site is less than a visitor does: one view of that
 * article, without scripts, images or anything of another host. All of it is
 * `GET`, a redirect to another host is not followed, and once the article is
 * loaded nothing more is asked for. The page is the one that the site's server
 * writes, which is why no script is needed: it holds the article and the
 * styles of its components.
 *
 * Nothing that comes from the site may get into a report, because the reports
 * are public: no title and no text. So {@link checkSite} returns the names of
 * fixtures and elements, and numbers.
 *
 * `site-drift-cli.ts` is the command, and `site-drift.spec.ts` shows both
 * answers on a local site that is made from the copy. The check knows the
 * look of a body, not the site's step over it, which it runs from the copy.
 */
import { readdirSync, readFileSync } from "node:fs"
import { readFile } from "node:fs/promises"
import { basename, resolve } from "node:path"
import { inspect, parseArgs } from "node:util"

import type {
  APIResponse,
  Browser,
  BrowserContext,
  Page,
} from "@playwright/test"
import { createServer } from "vite"

import { createProcessCustomTags } from "../src/rich-text/preview/angular/process-custom-tags.ts"
import type { SiteRenderer } from "../src/rich-text/preview/preview-document.ts"

const ADMIN = resolve(import.meta.dirname, "..")
const FIXTURES = resolve(ADMIN, "../tests/fixtures/e1")

/** The windows of editor.md §13.7, on both sides of the site's 992 px. */
const WINDOWS = [
  { width: 1280, height: 900 },
  { width: 500, height: 844 },
] as const

/** How far two boxes may be apart, in pixels. */
const TOLERANCE = 1

/** Names that no server can have (RFC 6761), for what is answered here. */
const COPY = "https://copy.invalid"
const FILES = "https://files.invalid"

/**
 * The element of the site's page that holds a body. An `article` inside it is
 * a part of that body, which the check replaces.
 */
const ARTICLE =
  "verseghy-page-renderer article:not(verseghy-page-renderer article *)"

/**
 * The title that the site puts over the body of an article. Its template
 * writes both or neither (`posts.component.html`), so a page with the title
 * alone is that of an article whose body has gone elsewhere. The header and
 * the "not found" page have an `h1` too, outside this element.
 */
const TITLE = "verseghy-posts h1"

/**
 * What the site shows, with the status 200, for an address that it does not
 * have: for the number of an article that is gone, and also when it could not
 * read an article that it has.
 */
const NOT_FOUND = "verseghy-page-not-found"

/** One element that is not where the copy has it, or not of its size. */
export interface Difference {
  /** The golden body, or what was measured in its place. */
  readonly fixture: string
  /** The window's width. */
  readonly window: number
  /** Its name and its number among those of that name, such as `td 3`. */
  readonly element: string
  readonly what: "x" | "y" | "width" | "height" | "count"
  readonly site: number
  readonly copy: number
}

/** What the check found. */
export type Outcome =
  | {
      /** The site shows every golden body as the copy does. */
      readonly kind: "same"
      readonly fixtures: number
      readonly elements: number
    }
  | {
      /** It does not: the site has changed since it was copied. */
      readonly kind: "changed"
      readonly differences: readonly Difference[]
    }
  | {
      /** Its pages are no longer the ones that were copied. */
      readonly kind: "replaced"
      readonly what: string
    }
  | {
      /** The site did not answer, or not whole, which says nothing of it. */
      readonly kind: "unanswered"
      readonly reason: string
    }
  | {
      /**
       * The site answered, but without the article that the check was told to
       * open. That says nothing of the site either, and another article helps
       * where another try does not.
       */
      readonly kind: "no-article"
      readonly reason: string
    }

/** Ends a check with what it is about; `checkSite` returns the outcome. */
class Ended extends Error {
  readonly outcome: Outcome

  constructor(outcome: Outcome) {
    super(outcome.kind)
    this.outcome = outcome
  }
}

const unanswered = (reason: string) => new Ended({ kind: "unanswered", reason })
const noArticle = (reason: string) => new Ended({ kind: "no-article", reason })

/** What the check looks at. */
export interface Target {
  /** The origin of the site. */
  readonly site: string
  /**
   * The number of one of its articles, whose page is `/posts/<number>`: any
   * one that visitors see.
   */
  readonly article: number
}

/**
 * Reads the command's arguments (`site-drift-cli.ts`).
 *
 * @param args - what stands after the command.
 * @returns what `--site` and `--article` name, or a sentence that says which
 *   of them is missing or wrong, and what it must be.
 */
export function targetOf(args: string[]): Target | string {
  let given
  try {
    given = parseArgs({
      args,
      options: { site: { type: "string" }, article: { type: "string" } },
    }).values
  } catch {
    return "The command takes --site and --article, each with a value, and nothing else."
  }
  const { site = "", article } = given
  const url = URL.canParse(site) ? new URL(site) : null
  if (
    url === null ||
    !/^https?:$/.test(url.protocol) ||
    url.href !== `${url.origin}/`
  ) {
    return "--site must be the address of a site without a path, such as https://HOST."
  }
  if (article === undefined) {
    return "--article is missing. It is the number of any article that the site shows, as its address /posts/NUMBER has it."
  }
  // As many digits as a number holds exactly.
  if (!/^[1-9][0-9]{0,14}$/.test(article)) {
    return "--article must be the number of an article, in digits only, as its address /posts/NUMBER has it."
  }
  return { site: url.origin, article: Number(article) }
}

/** The committed copy of the site, as pages need it. */
export interface Replica {
  /** The site's stylesheet, without its fonts. */
  readonly styles: string
  /** The site's fonts, from {@link FILES}. */
  readonly faces: string
  /** The elements around a body on a post's page, with an empty article. */
  readonly surroundings: string
}

/**
 * Reads the copy that the preview uses, through Vite, as the admin's build
 * does: its stylesheet is an import of its renderer.
 *
 * @returns the copy.
 */
export async function loadReplica(): Promise<Replica> {
  const vite = await createServer({
    configFile: false,
    root: ADMIN,
    logLevel: "error",
    appType: "custom",
    server: { middlewareMode: true, hmr: false, ws: false, watch: null },
    optimizeDeps: { noDiscovery: true },
  })
  try {
    const { angularRenderers } = (await vite.ssrLoadModule(
      "/src/rich-text/preview/angular/renderer.ts"
    )) as { angularRenderers: { post: SiteRenderer } }
    const { styles, render } = angularRenderers.post
    const face = /@font-face\s*\{[^}]*\}/g
    return {
      styles: styles.replace(face, ""),
      faces: (styles.match(face) ?? [])
        .join("\n")
        .replace(/url\((["']?)[^)"']*\/([^/)"']+)\1\)/g, `url("${FILES}/$2")`),
      // An empty body needs no parser.
      surroundings: render("", {
        defaultView: {},
        location: { origin: FILES },
      } as unknown as Document),
    }
  } finally {
    await vite.close()
  }
}

/** The names of all golden bodies. */
const goldenNames = () =>
  readdirSync(FIXTURES)
    .filter((file) => file.endsWith(".html"))
    .sort()
    .map((file) => basename(file, ".html"))

/**
 * Answers for what is on {@link FILES} and for the embeds, the same way for
 * the site and for the copy: the fonts of the admin's own packages, one small
 * image for every address, and an empty page for a video or a board.
 *
 * @param url - what is asked for.
 * @returns the answer, `null` when it is another address.
 */
async function localAnswer(
  url: URL
): Promise<{ contentType: string; body: Buffer | string } | null> {
  if (url.origin !== FILES) {
    return /^(www\.youtube(-nocookie)?|padlet)\.com$/.test(url.hostname)
      ? { contentType: "text/html", body: "<!DOCTYPE html>" }
      : null
  }
  const name = basename(url.pathname)
  return /^roboto-[a-z0-9-]+\.woff2?$/.test(name)
    ? {
        contentType: "font/woff2",
        body: await readFile(
          resolve(ADMIN, "node_modules/@fontsource/roboto/files", name)
        ),
      }
    : {
        contentType: "image/gif",
        body: await readFile(
          resolve(ADMIN, "../tests/fixtures/images/gif/still.gif")
        ),
      }
}

/** One element of an article, and its place and size. */
interface Box {
  readonly element: string
  readonly x: number
  readonly y: number
  readonly width: number
  readonly height: number
}

/** How long one body may take to load its images and fonts, in milliseconds. */
const SHOWN_LIMIT_MS = 30_000

/**
 * Puts a body into the article of a page and measures it there.
 *
 * The function that runs in the page waits for nothing: in a page without
 * scripts a promise or a timer never ends, so the waiting is done here.
 *
 * @param page - the site's page or the copy's.
 * @param html - what the site's step made of the body.
 * @returns the article and every element in it, in the document's order. `x`
 *   is in the window, so that the place of the column counts too; `y` begins
 *   at the top of the article.
 */
async function measure(page: Page, html: string): Promise<Box[]> {
  const end = Date.now() + SHOWN_LIMIT_MS
  for (let put: string | null = html; ; put = null) {
    const boxes = await page.evaluate(
      ({ selector, put }): Box[] | null => {
        const article = document.querySelector(selector)!
        if (put !== null) {
          article.innerHTML = put
        }
        const { top } = article.getBoundingClientRect()
        const counts = new Map<string, number>()
        const boxes = [article, ...article.querySelectorAll("*")].map(
          (element) => {
            const name = element.localName
            const count = (counts.get(name) ?? 0) + 1
            counts.set(name, count)
            const { x, y, width, height } = element.getBoundingClientRect()
            return { element: `${name} ${count}`, x, y: y - top, width, height }
          }
        )
        // Reading the boxes is what makes the browser ask for the fonts.
        return document.fonts.status === "loaded" &&
          [...article.querySelectorAll("img")].every(
            ({ complete, naturalWidth }) => complete && naturalWidth > 0
          )
          ? boxes
          : null
      },
      { selector: ARTICLE, put }
    )
    if (boxes !== null) {
      return boxes
    }
    if (Date.now() > end) {
      throw new Error("A golden body does not get its images or its fonts.")
    }
    await new Promise((resolve) => setTimeout(resolve, 5))
  }
}

/**
 * Compares what one body looks like on the site and in the copy.
 *
 * @param fixture - the body's name.
 * @param window - the window's width.
 * @param site - its boxes on the site.
 * @param copy - its boxes in the copy.
 * @returns every number that differs by more than {@link TOLERANCE}.
 */
export function differences(
  fixture: string,
  window: number,
  site: readonly Box[],
  copy: readonly Box[]
): Difference[] {
  if (
    site.map(({ element }) => element).join() !==
    copy.map(({ element }) => element).join()
  ) {
    // The same HTML has other elements there.
    return [
      {
        fixture,
        window,
        element: "all",
        what: "count",
        site: site.length,
        copy: copy.length,
      },
    ]
  }
  return copy.flatMap((box, index) =>
    (["x", "y", "width", "height"] as const)
      .filter((what) => Math.abs(site[index]![what] - box[what]) > TOLERANCE)
      .map((what) => ({
        fixture,
        window,
        element: box.element,
        what,
        site: site[index]![what],
        copy: box[what],
      }))
  )
}

/**
 * Opens the copy: a page with its stylesheet and one empty article.
 *
 * @param browser - the browser.
 * @param replica - the copy.
 * @param bodies - the stored bodies.
 * @returns the page, and what the site's step makes of each body, which needs
 *   a page in which scripts run.
 */
async function openCopy(
  browser: Browser,
  { styles, faces, surroundings }: Replica,
  bodies: readonly string[]
): Promise<{ page: Page; shown: string[] }> {
  const context = await browser.newContext()
  await context.route("**/*", async (route) => {
    const url = new URL(route.request().url())
    if (url.origin === COPY && url.pathname === "/") {
      await route.fulfill({
        contentType: "text/html; charset=utf-8",
        body: `<!DOCTYPE html><html lang="hu"><head><meta charset="utf-8"><style>${styles}</style><style>${faces}</style></head><body>${surroundings}</body></html>`,
      })
      return
    }
    const answer = await localAnswer(url)
    await route.fulfill(
      answer === null
        ? { status: 403, body: "" }
        : { ...answer, headers: { "Access-Control-Allow-Origin": "*" } }
    )
  })
  const page = await context.newPage()
  await page.addInitScript(
    `globalThis.createSiteStep = ${createProcessCustomTags.toString()}`
  )
  await page.goto(`${COPY}/`)
  const shown = await page.evaluate(
    ({ bodies, origin }) =>
      bodies.map(globalThis.createSiteStep!(new URL(origin), DOMParser)),
    { bodies: [...bodies], origin: FILES }
  )
  return { page, shown }
}

/** How many redirects of the site itself are followed. */
const MOST_REDIRECTS = 5

/**
 * The errors of the network that a report names. An error has the address in
 * it, so nothing else of one is taken.
 */
const NETWORK_ERRORS =
  /\b(ECONNREFUSED|ECONNRESET|ECONNABORTED|EPIPE|ENOTFOUND|EAI_AGAIN|ETIMEDOUT|EHOSTUNREACH|ENETUNREACH|CERT_HAS_EXPIRED|ERR_TLS_CERT_ALTNAME_INVALID|(?:DEPTH_ZERO_)?SELF_SIGNED_CERT(?:_IN_CHAIN)?|UNABLE_TO_VERIFY_LEAF_SIGNATURE)\b/

/**
 * What the command says of an error that the check does not expect.
 *
 * @param site - the origin that it was given.
 * @param step - what it was doing, in this module's own words.
 * @param error - what was thrown.
 * @returns the kind of the error alone, because its text may hold something
 *   that stands on the site, and the log is public. Of a site on this machine,
 *   which is how somebody looks for the cause, all of it.
 */
export function brokenCheck(
  site: string,
  step: string,
  error: unknown
): string {
  const kind = error instanceof Error ? error.name : typeof error
  const said = `The check itself failed while ${step}: ${kind}. To see more, run it against a local site (e2e/site-drift.spec.ts).`
  return new URL(site).hostname === "127.0.0.1"
    ? `${said}\n${inspect(error)}`
    : said
}

/** What an error of the network is called. */
const networkError = (error: unknown): string =>
  NETWORK_ERRORS.exec(String(error))?.[1] ?? "no answer in time"

/**
 * Asks the site for the page of the article, or for a file of that page.
 *
 * @param context - the browser that asks, so that the request looks like its
 *   other ones.
 * @param site - the site's origin.
 * @param url - the address, on that origin.
 * @param type - what the browser takes it for: `document`, `stylesheet` or
 *   `font`. The report names this and never the address.
 * @param timeout - how long the site may take, in milliseconds.
 * @returns the answer. It ends the check when there is none, when it is an
 *   error, and when it leads to another origin.
 */
async function ask(
  context: BrowserContext,
  site: string,
  url: string,
  type: string,
  timeout: number
): Promise<APIResponse> {
  const what = `the article's ${type}`
  let next = url
  for (let redirects = 0; redirects <= MOST_REDIRECTS; redirects += 1) {
    let answer
    try {
      answer = await context.request.get(next, { maxRedirects: 0, timeout })
    } catch (error) {
      throw unanswered(`${what}: ${networkError(error)}`)
    }
    if (answer.ok()) {
      return answer
    }
    const status = answer.status()
    if (type === "document" && (status === 404 || status === 410)) {
      throw noArticle(`its page has the status ${String(status)}`)
    }
    const { location } = answer.headers()
    if (status < 300 || status > 399 || !location) {
      throw unanswered(`${what}: status ${String(status)}`)
    }
    const target = new URL(location, next)
    if (target.origin !== site) {
      throw unanswered(`${what}: a redirect to another host`)
    }
    next = target.href
  }
  throw unanswered(`${what}: too many redirects`)
}

/** The sign that a page is still made by the site that was copied. */
const COPIED_SITE = "<verseghy-root"

/**
 * Opens the page of the article.
 *
 * @param context - a browser in which no script runs, whose requests this
 *   function answers from now on.
 * @param target - the site and the number of the article.
 * @param faces - the fonts, from {@link FILES}.
 * @param timeout - see {@link ask}.
 * @returns the page, which reaches the site no more.
 */
async function openArticle(
  context: BrowserContext,
  { site, article }: Target,
  faces: string,
  timeout: number
): Promise<Page> {
  let loading = true
  let failure: unknown = null
  const answers = new Map<string, Promise<APIResponse>>()
  await context.route("**/*", async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    const own =
      loading &&
      request.method() === "GET" &&
      url.origin === site &&
      ["document", "stylesheet", "font"].includes(request.resourceType())
    if (own) {
      // The page names its stylesheet twice, for browsers with scripts and
      // without; the site is asked once.
      const answer =
        answers.get(url.href) ??
        ask(context, site, url.href, request.resourceType(), timeout)
      answers.set(url.href, answer)
      try {
        await route.fulfill({ response: await answer })
        return
      } catch (error) {
        // Without its stylesheet, a page looks changed when it is not.
        failure ??= error
      }
    }
    if (
      url.hostname === "fonts.googleapis.com" &&
      url.searchParams.get("family")?.includes("Roboto")
    ) {
      await route.fulfill({ contentType: "text/css", body: faces })
      return
    }
    const answer = await localAnswer(url)
    await route.fulfill(
      answer === null
        ? { status: 403, body: "" }
        : { ...answer, headers: { "Access-Control-Allow-Origin": "*" } }
    )
  })

  const page = await context.newPage()
  try {
    await page.goto(`${site}/posts/${String(article)}`, {
      timeout: 2 * timeout,
    })
  } catch (error) {
    failure ??= unanswered(`the article: ${networkError(error)}`)
  }
  loading = false
  if (failure !== null) {
    throw failure
  }
  const state = await page.evaluate(
    ({ selector, title, sign, notFound }) => ({
      bodies: document.querySelectorAll(selector).length,
      titled: document.querySelector(title) !== null,
      notFound: document.querySelector(notFound) !== null,
      copied: document.documentElement.outerHTML.includes(sign),
      roboto: [...document.fonts].some(({ family }) =>
        /^"?Roboto"?$/.test(family)
      ),
    }),
    {
      selector: ARTICLE,
      title: TITLE,
      sign: COPIED_SITE,
      notFound: NOT_FOUND,
    }
  )
  if (!state.copied) {
    throw new Ended({
      kind: "replaced",
      what: "the article's page is not made by the site that was copied",
    })
  }
  if (state.notFound) {
    throw noArticle("the site shows its page for what it does not have")
  }
  if (state.bodies === 0 && !state.titled) {
    throw noArticle("its page holds neither its title nor its body")
  }
  if (state.bodies !== 1) {
    // Another article has the same page, so this is not about the article.
    throw new Ended({
      kind: "replaced",
      what: "the article is on its page, but its body is not where the copied site has it",
    })
  }
  if (!state.roboto) {
    throw new Ended({
      kind: "replaced",
      what: "the article's page asks for no Roboto",
    })
  }
  // The same files for the same fonts as in the copy, whatever Google sends
  // today. A face that comes later stands before the page's own.
  await page.evaluate((faces) => {
    const style = document.createElement("style")
    style.textContent = faces
    document.head.append(style)
  }, faces)
  return page
}

/**
 * Takes everything beside the article out of a page, all but the styles: a
 * long title, the pictures and the labels of an article may widen a page on a
 * phone, and none of them is in the copy.
 *
 * @param page - the page.
 */
const keepOnlyTheArticle = (page: Page) =>
  page.evaluate((selector) => {
    let element = document.querySelector(selector)!
    while (element !== document.body) {
      const parent = element.parentElement!
      for (const other of [...parent.children]) {
        if (other !== element && !other.matches("style, link, noscript")) {
          other.remove()
        }
      }
      element = parent
    }
  }, ARTICLE)

/**
 * Compares the public site with the committed copy of it.
 *
 * @param browser - the browser that does both.
 * @param target - the site, and the article whose page is measured.
 * @param replica - the copy ({@link loadReplica}).
 * @param options - `timeout`, how long the site may take for one answer, in
 *   milliseconds; `bodies`, the names of the golden bodies to compare, all of
 *   them when it is left out.
 * @returns what it found. It throws only when the check itself is broken.
 */
export async function checkSite(
  browser: Browser,
  target: Target,
  replica: Replica,
  {
    timeout = 60_000,
    bodies = goldenNames(),
  }: { readonly timeout?: number; readonly bodies?: readonly string[] } = {}
): Promise<Outcome> {
  // The injected styles must hold whatever policy the site sends.
  const context = await browser.newContext({
    javaScriptEnabled: false,
    bypassCSP: true,
    locale: "hu-HU",
    viewport: WINDOWS[0],
  })
  const copy = await openCopy(
    browser,
    replica,
    bodies.map((name) =>
      readFileSync(resolve(FIXTURES, `${name}.html`), "utf8")
    )
  )
  try {
    const live = await openArticle(context, target, replica.faces, timeout)

    const found: Difference[] = []
    let elements = 0
    const compare = async (name: string, width: number, html: string) => {
      const [there, here] = await Promise.all([
        measure(live, html),
        measure(copy.page, html),
      ])
      elements += here.length
      found.push(...differences(name, width, there, here))
    }

    // First with everything of the page in its place, for the column in which
    // the text stands.
    await copy.page.setViewportSize(WINDOWS[0])
    await compare("the text's column", WINDOWS[0].width, "<p>x</p>")
    await keepOnlyTheArticle(live)
    for (const window of WINDOWS) {
      await live.setViewportSize(window)
      await copy.page.setViewportSize(window)
      for (const [index, name] of bodies.entries()) {
        await compare(name, window.width, copy.shown[index]!)
      }
    }
    return found.length === 0
      ? { kind: "same", fixtures: bodies.length, elements }
      : { kind: "changed", differences: found }
  } catch (error) {
    if (error instanceof Ended) {
      return error.outcome
    }
    throw error
  } finally {
    for (const used of [context, copy.page.context()]) {
      // A picture may still be on its way; without this, its handler fails
      // after the check has ended (e2e/fixtures.ts says more).
      await used.unrouteAll({ behavior: "ignoreErrors" })
      await used.close()
    }
  }
}
