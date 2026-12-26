/**
 * The part of the live sink chain's test that runs in the page (editor.md
 * §13.6, P6; `sink-chain.ts` is the other part).
 *
 * Every function here is given to the browser as text, by `addInitScript` or
 * `page.evaluate`, so none of them may use a name of this module or of an
 * import, types apart: what it needs, it gets as an argument or finds in
 * `globalThis`, under the names that are declared below.
 *
 * The checks are written for this test alone. They take the lists of names
 * from the committed policy (`src/rich-text/policy.json`) and share no code
 * with the sanitiser, its oracle or the editor, so that a mistake there is not
 * repeated here; and they read the addresses with the browser's own parser,
 * because a browser is what follows them.
 */
import type { createProcessCustomTags } from "../src/rich-text/preview/angular/process-custom-tags.ts"

/** The parts of the policy manifest (editor.md §3.9) that the checks read. */
export interface Lists {
  /** The elements that a stored body may hold. */
  readonly tags: readonly string[]
  /** The attributes that each of them may have. */
  readonly attributes: Readonly<Record<string, readonly string[]>>
  /** The rules of the addresses (editor.md §3.6). */
  readonly urls: {
    readonly schemes: readonly string[]
    readonly own_hosts: readonly string[]
    readonly storage_path_prefix: string
    readonly image: {
      readonly path_prefix: string
      readonly extensions: readonly string[]
    }
    readonly link: { readonly forbidden_storage_extensions: readonly string[] }
    readonly embed: {
      readonly scheme: string
      readonly id_alphabet: string
      readonly providers: readonly {
        readonly hosts: readonly string[]
        readonly path_prefix: string
        readonly id_length: number | null
        readonly list_only_id: string | null
        readonly query: readonly {
          readonly name: string
          readonly value: string
        }[]
      }[]
    }
  }
}

/**
 * What can be wrong with a body at the end of the chain:
 *
 * - `step`: the site's own step fails on it, so the site shows no text;
 * - `article`: it does not stand in its own `article`, as when a body before
 *   it was never closed;
 * - `violation`: the page's policy stopped something of it;
 * - `request`: it asks for something that is neither an uploaded image nor an
 *   embed;
 * - `namespace`: an element that is not HTML;
 * - `element`: an element that content-v1 does not have;
 * - `comment`: a node that is neither an element nor text;
 * - `handler`: an attribute whose name begins with `on`;
 * - `attribute`: an attribute that its element may not have;
 * - `href`, `src`: an address against the rules;
 * - `text`: its text is not the stored body's;
 * - `outline`: its elements are not the stored body's, or not the ones that
 *   the site's server reads in it.
 */
export type Check =
  | "step"
  | "article"
  | "violation"
  | "request"
  | "namespace"
  | "element"
  | "comment"
  | "handler"
  | "attribute"
  | "href"
  | "src"
  | "text"
  | "outline"

/** One thing that is wrong. */
export interface Finding {
  /** The body's place in the page, `null` when the page cannot tell. */
  readonly body: number | null
  readonly check: Check
  /** What was found. */
  readonly detail: string
}

/** A violation of the page's policy, as its event gives it. */
interface Violation {
  readonly body: number | null
  readonly directive: string
  readonly blocked: string
}

/** What the page's own scripts keep between two calls. */
interface PageState {
  readonly violations: Violation[]
  /** The images and frames whose `load` or `error` has come. */
  readonly finished: WeakSet<EventTarget>
}

declare global {
  var sinkChain: PageState | undefined
  /** What maker of the site's step the page was given (`sink-chain.ts`). */
  var createSiteStep: typeof createProcessCustomTags | undefined
  /** {@link outlineOf}, which the page was given beside {@link inspectBodies}. */
  var outlineOfElement: typeof outlineOf | undefined
}

/**
 * Notes the page's violations and what has loaded in it, from before its
 * first element on.
 */
export function watch(): void {
  const state: PageState = { violations: [], finished: new WeakSet() }
  globalThis.sinkChain = state
  document.addEventListener("securitypolicyviolation", (event) => {
    // The event goes to the element that broke the policy, if it still
    // stands in the document, and to the document otherwise.
    const { target } = event
    const article =
      target instanceof Element ? target.closest("article[data-body]") : null
    state.violations.push({
      body: article === null ? null : Number(article.getAttribute("data-body")),
      directive: event.effectiveDirective,
      blocked: event.blockedURI,
    })
  })
  for (const type of ["load", "error"]) {
    // Neither event bubbles; the document sees both on their way down.
    document.addEventListener(
      type,
      ({ target }) => {
        if (target !== null) {
          state.finished.add(target)
        }
      },
      true
    )
  }
}

/**
 * Puts bodies into the page as the site does in the browser: through its own
 * step, then into the `innerHTML` of an `article`.
 *
 * @param options - `bodies`, the stored HTML of each; `imageOrigin`, the
 *   origin that the site reads its images from.
 * @returns the bodies on which the step failed, whose `article` stays empty.
 */
export function putBodies({
  bodies,
  imageOrigin,
}: {
  bodies: readonly string[]
  imageOrigin: string
}): Finding[] {
  const step = globalThis.createSiteStep!(new URL(imageOrigin), DOMParser)
  const failed: Finding[] = []
  for (const [index, body] of bodies.entries()) {
    const article = document.createElement("article")
    article.setAttribute("data-body", String(index))
    document.body.append(article)
    let html
    try {
      html = step(body)
    } catch (error) {
      article.setAttribute("data-failed", "")
      failed.push({ body: index, check: "step", detail: String(error) })
      continue
    }
    article.innerHTML = html
  }
  return failed
}

/**
 * Waits until nothing of the bodies can still break the policy or ask for
 * anything:
 *
 * - every image and frame has loaded or failed, because WebKit asks the
 *   policy about a handler only when it is called;
 * - the page was drawn, which is when a style asks for its pictures;
 * - then one more image was refused and one more script stopped, both the
 *   page's own. A browser asks for things, and reports violations, in the
 *   order in which they come up, so by then it has done so for all of the
 *   bodies'. It also shows, in every page, that the policy is there and that
 *   a violation is seen.
 *
 * @param options - `script`, the address of that script, which only the
 *   policy keeps from being asked for; `image`, that of the image; `limit`,
 *   how long to wait, in milliseconds.
 */
export async function settle({
  script,
  image,
  limit,
}: {
  script: string
  image: string
  limit: number
}): Promise<void> {
  const { finished, violations } = globalThis.sinkChain!
  const end = Date.now() + limit
  const until = async (what: string, there: () => boolean) => {
    while (!there()) {
      if (Date.now() > end) {
        throw new Error(`The page still waits for ${what}.`)
      }
      await new Promise((resolve) => setTimeout(resolve, 5))
    }
  }
  // Of a frame with another scheme, or with a user name, a browser may load
  // nothing and say nothing: Chromium does so with `http` and with a name in
  // this page. Neither is an embed, and the check of its address says so.
  const loading = document.querySelectorAll(
    'img[src], iframe[src^="https:" i]:not([src*="@"]), iframe[src^="/"]'
  )
  for (const element of loading) {
    await until(element.outerHTML, () => finished.has(element))
  }
  for (let frame = 0; frame < 2; frame += 1) {
    await new Promise((resolve) => requestAnimationFrame(resolve))
  }
  const last = document.createElement("img")
  last.src = image
  document.head.append(last)
  await until("its last image", () => finished.has(last))
  const stopped = document.createElement("script")
  stopped.src = script
  document.head.append(stopped)
  await until("the violation of its own script", () =>
    violations.some(({ blocked }) => blocked === stopped.src)
  )
}

/**
 * Writes the elements below one down: each name with its depth, so that two
 * parsers that nest the same elements differently write different lines. The
 * images are only counted, because the site moves them.
 *
 * It has no name of this module in it, like the rest, but it also runs in
 * Node.js, over domino's tree: it keeps to what that has.
 *
 * @param root - the element.
 * @returns such as `1p 2strong 1table + 2 img`.
 */
export function outlineOf(root: Element): string {
  const parts: string[] = []
  let images = 0
  const visit = (parent: Element, depth: number) => {
    for (let node = parent.firstChild; node !== null; node = node.nextSibling) {
      if (node.nodeType !== 1) {
        continue
      }
      const element = node as Element
      const name = element.localName
      if (name === "head" || name === "body") {
        // The document's own, in the tree of a `DOMParser`.
        visit(element, depth)
      } else if (name === "img") {
        images += 1
      } else {
        parts.push(`${String(depth)}${name}`)
        visit(element, depth + 1)
      }
    }
  }
  visit(root, 1)
  return `${parts.join(" ")} + ${String(images)} img`
}

/**
 * Checks the bodies in the page.
 *
 * @param options - `leg`, whether the bodies were put in by {@link putBodies}
 *   (`browser`) or came in the page's HTML from the site's server (`server`);
 *   `bodies`, the stored HTML; `outlines`, what {@link outlineOf} writes of
 *   each in the server's own tree; `lists`, the policy's lists;
 *   `imageOrigin`, the origin that the images are asked from; `script`, the
 *   one of {@link settle}, whose violation is not a body's.
 * @returns what is wrong; the addresses of all images and frames; how many
 *   elements of each name were looked at; and in how many bodies. A body that
 *   does not stand in its own article, or on which the step failed, is not
 *   one of them.
 */
export function inspectBodies({
  leg,
  bodies,
  outlines,
  lists,
  imageOrigin,
  script,
}: {
  leg: "browser" | "server"
  bodies: readonly string[]
  outlines: readonly string[]
  lists: Lists
  imageOrigin: string
  script: string
}): {
  findings: Finding[]
  sources: string[]
  seen: Record<string, number>
  checked: number
} {
  const outline = globalThis.outlineOfElement!
  const { urls } = lists
  const findings: Finding[] = []
  const sources: string[] = []
  const seen: Record<string, number> = {}
  let checked = 0
  const cut = (text: string) => JSON.stringify(text.slice(0, 200))
  const parse = (value: string, base?: string) => {
    try {
      return new URL(value, base)
    } catch {
      return null
    }
  }
  const hasExtension = (name: string, extensions: readonly string[]) =>
    extensions.some((extension) => name.toLowerCase().endsWith(`.${extension}`))

  /** The rule of a link on the page `page`, `null` when it holds. */
  const linkProblemOn = (page: URL, value: string): string | null => {
    const url = parse(value, page.href)
    if (url === null) {
      return "cannot be read"
    }
    if (!urls.schemes.includes(url.protocol.slice(0, -1))) {
      return "has another scheme"
    }
    if (parse(value) === null && url.origin !== page.origin) {
      return "leads to another host without naming its scheme"
    }
    // The page stands for one of the site's, so its host is an own host too.
    const own =
      url.origin === page.origin ||
      (/^https?:$/.test(url.protocol) &&
        urls.own_hosts.includes(url.hostname.replace(/\.$/, "")))
    if (!own) {
      return null
    }
    // The file that a server reaches: it decodes the path first.
    const path = url.pathname.replace(/%([0-9a-f]{2})/gi, (_, code: string) =>
      String.fromCharCode(Number.parseInt(code, 16))
    )
    const names: string[] = []
    for (const name of path.split("/")) {
      if (name === "..") {
        names.pop()
      } else if (name !== "." && name !== "") {
        names.push(name)
      }
    }
    const file = `/${names.join("/")}`.toLowerCase()
    return !/\/\.{0,2}$/.test(path) &&
      file.startsWith(urls.storage_path_prefix) &&
      hasExtension(file, urls.link.forbidden_storage_extensions)
      ? "leads to an uploaded file that a browser runs"
      : null
  }
  // Where a link leads may depend on the page: a relative one starts at the
  // page's path, and one without two slashes after its scheme names a host
  // only on a page of another scheme. So it is read on this page and on the
  // site's front page, opened with `https` and with `http`.
  const pages = [
    document.baseURI,
    `https://${location.host}/`,
    `http://${location.host}/`,
  ].map((page) => new URL(page))
  /** The rule of a link on every one of them, `null` when it holds. */
  const linkProblem = (value: string): string | null =>
    pages
      .map((page) => linkProblemOn(page, value))
      .find((problem) => problem !== null) ?? null

  /** The rule of an image's address, `null` when it holds. */
  const imageProblem = (value: string): string | null => {
    const url = parse(value, document.baseURI)
    if (url?.origin !== imageOrigin) {
      return "is not on the images' origin"
    }
    // The server sends what is stored, which names no host at all.
    if (leg === "server" && !/^\/[^/\\]/.test(value)) {
      return "is not relative to the root"
    }
    if (/[?#]/.test(url.href)) {
      return "has a query or a fragment"
    }
    const names = url.pathname.split("/").map((name) => {
      try {
        return decodeURIComponent(name)
      } catch {
        return ".."
      }
    })
    if (
      !url.pathname.startsWith(urls.image.path_prefix) ||
      names.some((name) => /^\.{1,2}$|[/\\\0]/.test(name)) ||
      !hasExtension(url.pathname, urls.image.extensions)
    ) {
      return "is no uploaded image"
    }
    return null
  }

  /** The rule of an embed's address, `null` when it holds. */
  const embedProblem = (value: string): string | null => {
    const url = parse(value)
    if (
      url?.protocol !== `${urls.embed.scheme}:` ||
      url.username + url.password + url.port + url.hash !== "" ||
      value.includes("#")
    ) {
      return "is no plain address of an embed"
    }
    const provider = urls.embed.providers.find(({ hosts }) =>
      hosts.includes(url.hostname)
    )
    if (
      provider === undefined ||
      !url.pathname.startsWith(provider.path_prefix)
    ) {
      return "is not of a provider"
    }
    const isId = (text: string) =>
      text !== "" &&
      [...text].every((letter) => urls.embed.id_alphabet.includes(letter))
    const values = new Map<string, string>()
    let last = -1
    for (const part of url.search === ""
      ? []
      : url.search.slice(1).split("&")) {
      const [name = "", ...rest] = part.split("=")
      const text = rest.join("=")
      const place = provider.query.findIndex((known) => known.name === name)
      const known = provider.query[place]
      if (
        known === undefined ||
        place <= last ||
        !(known.value === "digits" ? /^[0-9]+$/.test(text) : isId(text))
      ) {
        return "has another query"
      }
      last = place
      values.set(name, text)
    }
    const id = url.pathname.slice(provider.path_prefix.length)
    const known =
      id === provider.list_only_id
        ? values.has("list")
        : isId(id) &&
          (provider.id_length === null || id.length === provider.id_length)
    return known ? null : "names no video or board"
  }

  // The parser reads the page of a DOCTYPE, so that a `table` ends a `p`.
  if (document.compatMode !== "CSS1Compat") {
    throw new Error("The page is in quirks mode, which the site's is not.")
  }
  const { href: ownScript } = new URL(script, document.baseURI)
  for (const { body, directive, blocked } of globalThis.sinkChain!.violations) {
    if (blocked !== ownScript) {
      findings.push({
        body,
        check: "violation",
        detail: `${directive} stopped ${cut(blocked)}`,
      })
    }
  }
  const children = [...document.body.children]
  if (children.length !== bodies.length) {
    findings.push({
      body: null,
      check: "article",
      detail: `the page has ${String(children.length)} elements for ${String(bodies.length)} bodies`,
    })
  }
  for (const [index, body] of bodies.entries()) {
    const found = (check: Check, detail: string) =>
      findings.push({ body: index, check, detail })
    const article = children[index]
    if (
      article?.localName !== "article" ||
      article.getAttribute("data-body") !== String(index)
    ) {
      found("article", "its article is not where the server put it")
      // Those that follow stand elsewhere too, because of this one.
      break
    }
    if (article.hasAttribute("data-failed")) {
      continue
    }
    const nodes = document.createNodeIterator(article)
    nodes.nextNode()
    for (let node = nodes.nextNode(); node !== null; node = nodes.nextNode()) {
      if (!(node instanceof Element)) {
        if (node.nodeType !== Node.TEXT_NODE) {
          found("comment", cut(node.textContent ?? ""))
        }
        continue
      }
      const name = node.localName
      seen[name] = (seen[name] ?? 0) + 1
      if (node.namespaceURI !== "http://www.w3.org/1999/xhtml") {
        found("namespace", `${name} of ${String(node.namespaceURI)}`)
      } else if (!lists.tags.includes(name)) {
        found("element", name)
      }
      // By their whole names: a parser gives a namespace only to attributes
      // of an element that is not HTML, which has been found already.
      for (const attribute of node.attributes) {
        if (/^on/i.test(attribute.name)) {
          found("handler", `${name}[${attribute.name}]`)
        } else if (!(lists.attributes[name] ?? []).includes(attribute.name)) {
          found("attribute", `${name}[${attribute.name}]`)
        }
      }
      const href = node.getAttribute("href")
      const link = href === null ? null : linkProblem(href)
      if (link !== null) {
        found("href", `${name}: ${cut(href!)} ${link}`)
      }
      const src = node.getAttribute("src")
      if (src !== null) {
        // Without the fragment, which no request has.
        sources.push(
          (parse(src, document.baseURI)?.href ?? src).replace(/#.*/, "")
        )
        const problem = name === "img" ? imageProblem(src) : embedProblem(src)
        if (problem !== null) {
          found("src", `${name}: ${cut(src)} ${problem}`)
        }
      }
    }
    // What the stored body says, read once by the parser of the site's step.
    // It drops the white space in front of the first element, as the site
    // then does; the server puts the body into an element, which keeps it, as
    // the parser does after a `<body>`.
    const stored = new DOMParser().parseFromString(
      leg === "server" ? `<body>${body}` : body,
      "text/html"
    ).documentElement
    if (article.textContent !== stored.textContent) {
      found(
        "text",
        `${cut(article.textContent)}, not ${cut(stored.textContent)}`
      )
    }
    const shown = outline(article)
    for (const [reader, expected] of [
      ["the browser's DOMParser", outline(stored)],
      ["the server's parser", outlines[index]],
    ]) {
      if (shown !== expected) {
        found(
          "outline",
          `${shown}, not ${String(expected)} (${String(reader)})`
        )
        break
      }
    }
    // Last, so that it counts only a body that went through every check.
    checked += 1
  }
  return { findings, sources, seen, checked }
}
