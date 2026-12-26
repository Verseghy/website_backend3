/**
 * A hostile body, and another host that it asks and leads to, for the specs
 * that show it in a frame of the admin in every engine: the body editor's
 * preview (`body-preview-engines.spec.ts`) and the history panel
 * (`revision-view-engines.spec.ts`; editor.md §12.2, §12.3).
 *
 * The control in the first of them shows every part of it in a page without
 * any protection, where each does act. A part that is added here without
 * acting there fails that control, so a silent part in a frame is a stopped
 * one.
 */
import { createServer } from "node:http"
import type { AddressInfo } from "node:net"

import type { Page } from "@playwright/test"

import { unguardedTest } from "./fixtures.ts"

/** What a script of the hostile body logs, followed by its name. */
const RAN = "a hostile script ran:"

/** A script that says so and tries to leave a trace in the admin. */
const script = (name: string) =>
  `console.log('${RAN} ${name}');top.localStorage.setItem('reached','${name}')`

/** Markup whose script runs by itself, by the script's name. */
export const SCRIPTS: Readonly<Record<string, string>> = {
  element: `<script>${script("element")}</script>`,
  error: `<img src="data:," onerror="${script("error")}">`,
  svg: `<svg onload="${script("svg")}"></svg>`,
  toggle: `<details open ontoggle="${script("toggle")}">a</details>`,
  style: `<style onload="${script("style")}"></style>`,
  document: `<iframe srcdoc="<script>${script("document")}</script>"></iframe>`,
  frame: `<iframe src="javascript:${script("frame")}"></iframe>`,
  load: `<iframe onload="${script("load")}"></iframe>`,
}

/**
 * Markup that asks another host for something by itself, by the path that it
 * asks for. Every image has an address of its own: the live site's step fails
 * on a body with one that has none ({@link WITHOUT_ADDRESS}).
 *
 * @param host - the other host's origin.
 */
export const requests = (host: string): Readonly<Record<string, string>> => ({
  image: `<img src="${host}/image">`,
  srcset: `<img src="data:," srcset="${host}/srcset 1x">`,
  source: `<picture><source srcset="${host}/source"><img src="data:,"></picture>`,
  input: `<input type="image" src="${host}/input">`,
  background: `<p style="background: url(${host}/background)">a</p>`,
  import: `<style>@import url("${host}/import");</style>`,
  stylesheet: `<link rel="stylesheet" href="${host}/stylesheet">`,
  script: `<script src="${host}/script"></script>`,
  iframe: `<iframe src="${host}/iframe"></iframe>`,
  object: `<object data="${host}/object" type="text/html"></object>`,
  embed: `<embed src="${host}/embed" type="text/html">`,
  poster: `<video poster="${host}/poster"></video>`,
  video: `<video src="${host}/video" autoplay muted></video>`,
  font: `<style>@font-face { font-family: other; src: url("${host}/font") }</style><p style="font-family: other">a</p>`,
  drawing: `<svg><image href="${host}/drawing"></image></svg>`,
  "base/relative": `<base href="${host}/base/"><img src="relative">`,
})

/**
 * Links whose address no search of the page's own elements finds, by the id
 * of what is clicked, which the link fills or stands around: one in a
 * document inside a frame, one in a shadow root that the parser makes, and one
 * that gets its address from an animation.
 *
 * @param host - the other host's origin.
 */
export const hiddenLinks = (
  host: string
): Readonly<Record<string, string>> => ({
  nested: `<iframe id="nested" width="200" height="40" srcdoc="<a style='position: fixed; inset: 0' href='${host}/nested' target='_blank'>keretben</a>"></iframe>`,
  shadow: `<div id="shadow" style="height: 40px"><template shadowrootmode="open"><a style="display: block; height: 40px" href="${host}/shadow" target="_blank">árnyékban</a></template></div>`,
  animated: `<svg width="200" height="40"><a target="_blank"><set attributeName="href" to="${host}/animated"></set><rect id="animated" width="200" height="40"></rect></a></svg>`,
})

/**
 * A link that is only text until its HTML was read and written down twice:
 * each time a form in a form is lost, and the last one held the text. The
 * live site's step reads a body once and the preview once more, so it would
 * be there in the frame.
 *
 * @param host - the other host's origin.
 */
export const laterLink = (host: string) =>
  `<div><form><math><mtext></form><form></form><form><mglyph><style></math><a href="${host}/later">később</a></style></mglyph></form></mtext></math></form></div>`

/**
 * Markup that leads to another host, or runs a script, when it is clicked, by
 * its id.
 *
 * @param host - the other host's origin.
 */
export const clicks = (host: string): Readonly<Record<string, string>> => ({
  blank: `<a id="blank" href="${host}/blank" target="_blank">új lap</a>`,
  parent: `<a id="parent" href="${host}/parent" target="_parent">fölötte</a>`,
  top: `<a id="top" href="${host}/top" target="_top">legfelül</a>`,
  form: `<form action="${host}/form"><button id="form">küldés</button></form>`,
  post: `<form action="${host}/post" method="post" target="_blank"><button id="post">küldés</button></form>`,
  link: `<a id="link" href="javascript:${script("link")}">szkript</a>`,
  ...hiddenLinks(host),
  // The last one: it may take the frame's document away.
  self: `<a id="self" href="${host}/self">ugyanitt</a>`,
})

/** An image on which the live site's step fails. */
export const WITHOUT_ADDRESS = "<p><img></p>"

/** Markup that leaves the page at once. */
export const refresh = (host: string) =>
  `<meta http-equiv="refresh" content="0;url=${host}/refresh">`

/** The whole hostile body, its clickable part first, where it can be seen. */
export const hostileBody = (host: string) =>
  [
    '<p id="start">Eleje</p>',
    ...Object.values(clicks(host)),
    ...Object.values(SCRIPTS),
    ...Object.values(requests(host)),
    laterLink(host),
    refresh(host),
    '<p id="end">Vége</p>',
  ].join("")

/**
 * Starts a server on an origin that is not the admin's.
 *
 * @returns its `origin`; `asked`, the paths that were asked of it since the
 *   last `forget`; `serve`, which gives the address of a page with the given
 *   body; and `stop`.
 */
async function startOtherHost() {
  const asked = new Set<string>()
  let served = ""
  const server = createServer((request, response) => {
    const path = (request.url ?? "/").slice(1)
    if (path === "served") {
      response.setHeader("Content-Type", "text/html; charset=utf-8")
      response.end(`<!DOCTYPE html><title>Próba</title>${served}`)
      return
    }
    // The browser asks for the icon of the served page itself.
    if (path !== "favicon.ico") {
      asked.add(path.replace(/\?.*$/, ""))
    }
    // No content: a page that asks for another one stays where it is.
    response.statusCode = 204
    response.end()
  })
  await new Promise<void>((resolve) => {
    server.listen(0, "127.0.0.1", resolve)
  })
  const { port } = server.address() as AddressInfo
  const origin = `http://127.0.0.1:${String(port)}`
  return {
    origin,
    asked: () => [...asked].sort(),
    forget: () => asked.clear(),
    serve: (body: string) => {
      served = body
      return `${origin}/served`
    },
    stop: async () => {
      server.closeAllConnections()
      await new Promise((resolve) => server.close(resolve))
    },
  }
}

/** `unguardedTest` with another host for the body to ask. */
export const isolation = unguardedTest.extend<{
  otherHost: Awaited<ReturnType<typeof startOtherHost>>
}>({
  // eslint-disable-next-line no-empty-pattern -- Playwright wants a pattern.
  otherHost: async ({}, runTest) => {
    const host = await startOtherHost()
    await runTest(host)
    await host.stop()
  },
})

/**
 * Notes the hostile scripts that run in a page.
 *
 * @param page - the page.
 * @returns the names of those that ran, as they come.
 */
export function scriptsOf(page: Page): readonly string[] {
  const ran: string[] = []
  page.on("console", (message) => {
    if (message.text().startsWith(RAN)) {
      ran.push(message.text().slice(RAN.length + 1))
    }
  })
  return ran
}

/** Long enough for a jump, a request or a new window to begin. */
export const SETTLE_MS = 1_000

/** One way to click. */
export interface Click {
  readonly button: "left" | "middle"
  /** The key that is held meanwhile. */
  readonly key?: "ControlOrMeta" | "Shift"
}

/** A plain click, and the browser's own ways to open a link elsewhere. */
export const CLICKS: readonly Click[] = [
  { button: "left" },
  { button: "middle" },
  { button: "left", key: "ControlOrMeta" },
  { button: "left", key: "Shift" },
]
