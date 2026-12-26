/**
 * The `a[href]` rule of content-v1 on the client (editor.md §3.6), for the
 * Link mark's `isAllowedUri` (editor.md §4.3 row 1b).
 *
 * The editor keeps a link only when the server would keep it, so a body the
 * editor writes is a fixed point of the sanitiser (editor.md §6, P2). The
 * rule is the server's `link_href`, `scheme_admitted` and
 * `same_origin_relative` (`src/domain/rich_text/url_rules.rs`) written again
 * on the WHATWG URL parser that the browsers and jsdom implement, the same
 * standard as the Rust `url` crate:
 *
 * - an absolute URL must use one of the policy's schemes (http, https,
 *   mailto, tel);
 * - a relative URL must stay on the page's own origin, so the
 *   scheme-relative forms `//host`, `/\host` and their tab- or
 *   newline-obfuscated spellings are refused by their shape;
 * - the value is resolved as a browser resolves it, against the page that
 *   holds it, once for a page opened with `https` and once with `http`: an
 *   `http` or `https` URL without the two slashes after its scheme is an
 *   address on a page of the same scheme, and names a host on any other;
 * - a link that resolves to a document under `/storage/` on one of
 *   backend3's own hosts (`.svg`, `.html`, `.xml`, ...) is refused, compared
 *   the way a static server maps the path to a file: percent-decoded, dot
 *   segments resolved, repeated slashes merged, lower case.
 *
 * TipTap's stock check accepts more (ftp, sms, cid, scheme-relative URLs),
 * which the server would then remove on save and report through the drift
 * canary (ADR 0013 §5).
 */
import type { UrlPolicy } from "./policy"

/**
 * The base relative URLs are resolved against. `.invalid` is reserved
 * (RFC 2606), so it stands for "the page's own origin" and can never be a
 * real host; the server uses the same base.
 */
export const SAME_ORIGIN_BASE = "https://same-origin.invalid/"

/** {@link SAME_ORIGIN_BASE} as a page that was opened with `http`. */
const HTTP_BASE = SAME_ORIGIN_BASE.replace("https:", "http:")

/** What a browser makes of an `href` on one page. */
interface Reading {
  readonly url: URL
  /** Whether it stays on the page's own origin. */
  readonly onPage: boolean
}

/**
 * Resolves an `href` as a browser does on the page `base`.
 *
 * @param href - the attribute value.
 * @param base - the page's address.
 * @returns the address, or `null` when it cannot be parsed there.
 */
function read(href: string, base: string): Reading | null {
  try {
    const url = new URL(href, base)
    return { url, onPage: url.origin === new URL(base).origin }
  } catch {
    return null
  }
}

/**
 * How many of the first two characters of a relative URL are `/` or `\`
 * (which WHATWG parsing treats as `/`), after the parser's own clean-up:
 * leading and trailing C0 controls and spaces trimmed, tabs and newlines
 * removed. One means path-absolute; two means scheme-relative. The image
 * rule (`media-src.ts`) shares it.
 *
 * @param href - a URL attribute value that has no scheme.
 */
export function leadingSlashes(href: string): number {
  let start = 0
  let end = href.length
  while (start < end && href.charCodeAt(start) <= 0x20) {
    start += 1
  }
  while (end > start && href.charCodeAt(end - 1) <= 0x20) {
    end -= 1
  }
  let count = 0
  for (const character of href.slice(start, end)) {
    if (character === "\t" || character === "\n" || character === "\r") {
      continue
    }
    if (count === 2 || (character !== "/" && character !== "\\")) {
      break
    }
    count += 1
  }
  return count
}

/**
 * Percent-decodes a URL path to text, replacing invalid UTF-8 with U+FFFD,
 * as the server's `percent_decode_str(...).decode_utf8_lossy()` does.
 * `decodeURIComponent` throws on such input instead.
 */
function decodeLossy(path: string): string {
  const encoder = new TextEncoder()
  const bytes: number[] = []
  for (let i = 0; i < path.length; i += 1) {
    const hex = path.slice(i + 1, i + 3)
    if (path[i] === "%" && /^[0-9A-Fa-f]{2}$/.test(hex)) {
      bytes.push(parseInt(hex, 16))
      i += 2
    } else {
      bytes.push(...encoder.encode(path[i]))
    }
  }
  return new TextDecoder("utf-8").decode(new Uint8Array(bytes))
}

/**
 * The file path a static server serves for a decoded, `/`-led path: `.` and
 * `..` segments resolved and empty segments merged. A trailing slash is kept,
 * because it names a directory rather than a file.
 */
function servedPath(path: string): string {
  const segments: string[] = []
  const parts = path.split("/").slice(1)
  parts.forEach((segment, index) => {
    const last = index === parts.length - 1
    if (segment === "..") {
      segments.pop()
    } else if (segment !== "." && (segment !== "" || last)) {
      segments.push(segment)
    }
    if (last && (segment === "." || segment === "..")) {
      segments.push("")
    }
  })
  return `/${segments.join("/")}`
}

/**
 * Whether the last segment of `path` ends in `.` plus one of `extensions`,
 * ignoring case. The image rule (`media-src.ts`) shares it.
 *
 * @param path - a URL path.
 * @param extensions - the extensions, lower case, without the dot.
 */
export function endsWithExtension(
  path: string,
  extensions: readonly string[]
): boolean {
  const name = path.slice(path.lastIndexOf("/") + 1).toLowerCase()
  return extensions.some((extension) => name.endsWith(`.${extension}`))
}

/**
 * Whether a URL's host is one of the own hosts; a trailing dot is ignored.
 * The image rule (`media-src.ts`) shares it.
 *
 * @param url - a parsed absolute URL.
 * @param urls - the policy's URL rules, for `own_hosts`.
 */
export function isOwnHost(url: URL, urls: UrlPolicy): boolean {
  const host = url.hostname.endsWith(".")
    ? url.hostname.slice(0, -1)
    : url.hostname
  return urls.own_hosts.includes(host)
}

/**
 * Whether a static server that is asked for `path` serves a file under
 * `/storage/` that no link may lead to.
 *
 * @param path - a path as the URL parser serialises it.
 * @param urls - the policy's URL rules: the prefix and the extensions.
 */
function isForbiddenStorageFile(path: string, urls: UrlPolicy): boolean {
  const served = servedPath(decodeLossy(path).toLowerCase())
  return (
    served.startsWith(urls.storage_path_prefix) &&
    endsWithExtension(served, urls.link.forbidden_storage_extensions)
  )
}

/**
 * Whether the server keeps `href` on a link (editor.md §3.6, `a[href]`).
 *
 * @param href - the attribute value, after HTML character references are
 *   decoded (as `getAttribute` returns it).
 * @param urls - the policy's URL rules (`policy.urls`).
 * @returns `true` when the link is kept unchanged, `false` when the server
 *   would drop the `href` (and the editor keeps the text without a link).
 */
export function isAllowedHref(href: string, urls: UrlPolicy): boolean {
  const overHttps = read(href, SAME_ORIGIN_BASE)
  const overHttp = read(href, HTTP_BASE)
  // The server parses a value that has a scheme without any page, which is
  // how a page of another scheme reads it, and drops one that does not parse
  // so (`https:#top`).
  if (overHttps === null || overHttp === null) {
    return false
  }
  // Only a value without a scheme takes the page's.
  const relative = overHttps.url.protocol !== overHttp.url.protocol
  const admitted = relative
    ? leadingSlashes(href) <= 1 && overHttps.onPage
    : urls.schemes.includes(overHttps.url.protocol.slice(0, -1))
  return (
    admitted &&
    ![overHttps, overHttp].some(
      ({ url, onPage }) =>
        (onPage || (/^https?:$/.test(url.protocol) && isOwnHost(url, urls))) &&
        isForbiddenStorageFile(url.pathname, urls)
    )
  )
}
