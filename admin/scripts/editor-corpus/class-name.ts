/** A name that a class in code has, and no sentence. */
const CLASS_NAME = /^[A-Za-z_$][\w$]{0,63}$/

/**
 * What a report may say of something that was thrown: the name of its class,
 * or its `code` when it is one of Node.js's own errors. Never its message, its
 * `name` or its stack, which the thrower writes and which can quote a body.
 *
 * @param thrown - anything that was thrown.
 * @returns the name, or `unknown`.
 */
export function className(thrown: unknown): string {
  if (typeof thrown !== "object" || thrown === null) {
    return "unknown"
  }
  const { code } = thrown as { code?: unknown }
  if (typeof code === "string" && /^ERR_[A-Z_]{1,60}$/.test(code)) {
    return code
  }
  // The class's own name, not a member that an object could carry.
  const name: unknown = Object.getPrototypeOf(thrown)?.constructor?.name
  return typeof name === "string" && CLASS_NAME.test(name) ? name : "unknown"
}
