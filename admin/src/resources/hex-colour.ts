/**
 * The one form of a colour that backend3 stores: `#rrggbb`, with upper- or
 * lower-case hex digits (ADR 0009, the CHECK of every `color` column; on the
 * server `input::color` of `src/domain/input.rs`).
 *
 * Why it exists: the admin puts a stored colour into an element's style and
 * into the browser's colour picker, and reads it from untrusted JSON. Each
 * of them first asks {@link isHexColour}.
 */

/** `#` and exactly six hex digits. */
const HEX_COLOUR = /^#[0-9A-Fa-f]{6}$/

/**
 * Whether `value` is a colour that backend3 can store.
 *
 * @param value - any value, such as a member of a JSON answer or a form's
 *   field.
 * @returns `true` for a `#rrggbb` string.
 */
export function isHexColour(value: unknown): value is string {
  return typeof value === "string" && HEX_COLOUR.test(value)
}
