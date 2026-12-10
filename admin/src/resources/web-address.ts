/**
 * Whether an address that the server sent may be a link of the admin: one on
 * the web, as the server builds the public site's addresses
 * (`domain::public_urls`), `http:` or `https:`, and nothing that a link could
 * run, such as a `javascript:` address.
 *
 * Why it exists: an `href` runs what it is given, so a reader of an answer
 * checks every address that a screen puts into one, the post's link and the
 * page's public address alike.
 */

/**
 * Whether `value` is an address on the web.
 *
 * @param value - a member of a JSON answer.
 * @returns `true` for an absolute `http:` or `https:` address.
 */
export function isWebAddress(value: unknown): value is string {
  if (typeof value !== "string") {
    return false
  }
  // `new URL` in a `try`, not `URL.canParse`: that needs Safari 17 or
  // Chrome 120, newer than any other API the admin uses, and Vite does not
  // polyfill it.
  try {
    const { protocol } = new URL(value)
    return protocol === "http:" || protocol === "https:"
  } catch {
    return false
  }
}
