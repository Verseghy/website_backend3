/**
 * The live sink chain (editor.md §13.6, P6): what the public site does to a
 * body on its way to a visitor, and the checks of what stands in the page at
 * the end.
 *
 * There are two ways, and a body goes through both:
 *
 * - **In the browser**: the site's own step, the committed copy that the
 *   preview runs (`src/rich-text/preview/angular/process-custom-tags.ts`,
 *   used here and never copied again), and then `article.innerHTML` in a page
 *   without quirks mode.
 * - **On the site's server**, for the first view of a page: there the step
 *   returns a body as it is, because it asks `isPlatformBrowser` first, so
 *   the server needs no `DOMParser`. domino, in the version that the site
 *   renders with (`package.json`), puts the body into an `article`'s
 *   `innerHTML` and writes the page out, and the visitor's browser parses
 *   that.
 *
 * The page is served with `Content-Security-Policy: script-src 'none'` and
 * tells every violation, and nothing in it reaches the network: every request
 * is answered here, all but the page's own with a refusal, and written down.
 * Hundreds of bodies stand in one page, each in its own `article`.
 *
 * The checks themselves run in the page (`sink-chain-page.ts`).
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import type { BrowserContext, Page } from "@playwright/test"
import { createWindow } from "domino"

import { createProcessCustomTags } from "../src/rich-text/preview/angular/process-custom-tags.ts"
import {
  inspectBodies,
  type Finding,
  type Lists,
  outlineOf,
  putBodies,
  settle,
  watch,
} from "./sink-chain-page.ts"

/** Where the bodies are put into the page. */
export type Leg = "browser" | "server"

/** A body as the server stores it. */
export interface StoredBody {
  /** What names it in a report, such as `golden table-basic` or `soup 17`. */
  readonly name: string
  /** Its HTML. */
  readonly stored: string
  /** What the sanitiser made it of, for the report of a generated one. */
  readonly input?: string
}

/** One thing that is wrong with one body, or with a page of them. */
export interface Failure extends Omit<Finding, "body"> {
  /** The body, `null` when the page cannot tell which one it is. */
  readonly body: StoredBody | null
}

/** What came of a chain. */
export interface ChainResult {
  readonly failures: readonly Failure[]
  /** How many elements of each name stood in the pages and were checked. */
  readonly seen: Readonly<Record<string, number>>
  /** How many bodies went through every check. */
  readonly checked: number
  /** How many requests the bodies made, all refused. */
  readonly refused: number
}

/** How a test departs from the site's page, to see a check fail. */
export interface Departures {
  /** The policy of the page, `null` for none. */
  readonly policy?: string | null
  /** A text of the page's HTML, and what is served in its place. */
  readonly replace?: readonly [string, string]
  /** How long the page may take to load its bodies, in milliseconds. */
  readonly limit?: number
}

/** The policy that the brief of P6 names: no script runs, of any kind. */
const POLICY = "script-src 'none'"

/**
 * The page's own address and that of its images, on names that no server can
 * have (RFC 6761). The page's is `https`, as the site's is.
 */
const PAGE = "https://site.invalid/posts/1"
const IMAGE_ORIGIN = "https://images.invalid"
/** The script that only the policy keeps from being asked for. */
const OWN_SCRIPT = "/own.js"
/** The image that is asked for last. */
const LAST_IMAGE = "/last.png"

/**
 * How many bodies stand in one page: enough that loading pages costs little,
 * few enough that a page stays small.
 */
const BODIES_PER_PAGE = 250

/** How long a page may take to finish loading its bodies, in milliseconds. */
const SETTLE_LIMIT_MS = 60_000

/** The committed policy manifest, which the server generates. */
const manifest = JSON.parse(
  readFileSync(
    resolve(import.meta.dirname, "../src/rich-text/policy.json"),
    "utf8"
  )
) as {
  readonly tags: readonly string[]
  readonly elements: Readonly<
    Record<string, { attributes: readonly { name: string }[] }>
  >
  readonly urls: Lists["urls"]
}

/** The lists that the checks go by. */
export const LISTS: Lists = {
  tags: manifest.tags,
  attributes: Object.fromEntries(
    Object.entries(manifest.elements).map(([tag, { attributes }]) => [
      tag,
      attributes.map(({ name }) => name),
    ])
  ),
  urls: manifest.urls,
}

/** The start of the site's page, as far as a parser cares. */
const EMPTY_PAGE =
  '<!DOCTYPE html><html lang="hu"><head><meta charset="utf-8"><title>Sink</title></head><body></body></html>'

/** What domino adds to a document: its HTML, as the site's server sends it. */
type DominoDocument = Document & { serialize: () => string }

/**
 * Writes bodies as the site's server does.
 *
 * @param bodies - the bodies' stored HTML.
 * @returns the page, and the outline of each body in domino's own tree.
 */
function serverPage(bodies: readonly string[]): {
  html: string
  outlines: string[]
} {
  const document = createWindow(EMPTY_PAGE).document as DominoDocument
  const outlines = bodies.map((body, index) => {
    const article = document.createElement("article")
    article.setAttribute("data-body", String(index))
    document.body.appendChild(article)
    article.innerHTML = body
    return outlineOf(article)
  })
  return { html: document.serialize(), outlines }
}

/**
 * Sends one page of bodies through one leg.
 *
 * @param page - a new page, whose requests this function answers.
 * @param leg - which leg.
 * @param bodies - the bodies of this page.
 * @param departures - see {@link Departures}.
 */
async function runPage(
  page: Page,
  leg: Leg,
  bodies: readonly StoredBody[],
  {
    policy = POLICY,
    replace: [text, other] = ["", ""],
    limit = SETTLE_LIMIT_MS,
  }: Departures
): Promise<ChainResult> {
  const stored = bodies.map((body) => body.stored)
  const server = serverPage(stored)
  const html = (leg === "server" ? server.html : EMPTY_PAGE).replace(
    text,
    other
  )

  const refused: string[] = []
  await page.route("**/*", async (route) => {
    const url = route.request().url()
    if (url === PAGE) {
      await route.fulfill({
        contentType: "text/html; charset=utf-8",
        headers: policy === null ? {} : { "Content-Security-Policy": policy },
        body: html,
      })
      return
    }
    refused.push(url)
    // An answer and not a broken connection, so that a frame loads something
    // in every engine and tells it.
    await route.fulfill({ status: 403, contentType: "text/plain", body: "No" })
  })
  await page.addInitScript(watch)
  await page.addInitScript(`
    globalThis.createSiteStep = ${createProcessCustomTags.toString()}
    globalThis.outlineOfElement = ${outlineOf.toString()}
  `)
  await page.goto(PAGE)

  const failed =
    leg === "browser"
      ? await page.evaluate(putBodies, {
          bodies: stored,
          imageOrigin: IMAGE_ORIGIN,
        })
      : []
  await page.evaluate(settle, {
    script: OWN_SCRIPT,
    image: LAST_IMAGE,
    limit,
  })
  const { findings, sources, seen, checked } = await page.evaluate(
    inspectBodies,
    {
      leg,
      bodies: stored,
      outlines: server.outlines,
      lists: LISTS,
      imageOrigin: leg === "browser" ? IMAGE_ORIGIN : new URL(PAGE).origin,
      script: OWN_SCRIPT,
    }
  )
  await page.close()

  // What an image or a frame asks for is its `src`, which has been checked.
  const known = new Set([...sources, new URL(LAST_IMAGE, PAGE).href])
  const others = refused.filter((url) => !known.has(url))
  return {
    failures: [
      ...failed,
      ...findings,
      ...others.map((url): Finding => ({
        body: null,
        check: "request",
        detail: `the page asked for ${url.slice(0, 200)}`,
      })),
    ].map(({ body, ...finding }) => ({
      ...finding,
      body: body === null ? null : (bodies[body] ?? null),
    })),
    seen,
    checked,
    refused: refused.filter((url) => url !== new URL(LAST_IMAGE, PAGE).href)
      .length,
  }
}

/**
 * Sends bodies through one leg of the chain and checks what comes out.
 *
 * @param context - the browser, which opens a page for every
 *   {@link BODIES_PER_PAGE} bodies.
 * @param leg - which leg.
 * @param bodies - the bodies.
 * @param departures - how a test changes the page, to see a check fail.
 * @returns what is wrong, and what was looked at. It throws when a page is in
 *   quirks mode or has no policy, because its checks would mean nothing.
 */
export async function runChain(
  context: BrowserContext,
  leg: Leg,
  bodies: readonly StoredBody[],
  departures: Departures = {}
): Promise<ChainResult> {
  const failures: Failure[] = []
  const seen: Record<string, number> = {}
  let checked = 0
  let refused = 0
  for (let start = 0; start < bodies.length; start += BODIES_PER_PAGE) {
    const result = await runPage(
      await context.newPage(),
      leg,
      bodies.slice(start, start + BODIES_PER_PAGE),
      departures
    )
    failures.push(...result.failures)
    checked += result.checked
    refused += result.refused
    for (const [name, count] of Object.entries(result.seen)) {
      seen[name] = (seen[name] ?? 0) + count
    }
  }
  return { failures, seen, checked, refused }
}
