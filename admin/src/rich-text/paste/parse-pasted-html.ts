/**
 * Step 3 of the paste filter (editor.md §5.2): the parse, and the names that
 * would make the parsed document lie about itself.
 *
 * A browser answers `form.children` with the form's control or image of that
 * name or id (`<input name="children">`), and `document.body` with the image,
 * form, embed, iframe or object of that name: both interfaces are
 * `[LegacyOverrideBuiltIns]` in the HTML standard, so the named element hides
 * the property, methods included. The steps of the filter read such
 * properties everywhere, and one shadowed property made them throw or lose
 * text. So every `name` and `id` that hides a property is dropped here, right
 * after the parse, and the steps can read the DOM as they like.
 *
 * Other names and ids stay, because step 6 matches the `#id` selectors of the
 * pasted `<style>` rules.
 */

/**
 * The elements whose `name` or `id` a form or a document exposes: the form's
 * listed elements and `img`, and the document's `embed`, `form`, `iframe`,
 * `img` and `object`. A form-associated custom element would be one too, but
 * a `DOMParser` document has no registry that could define it.
 */
const EXPOSED = [
  "button",
  "embed",
  "fieldset",
  "form",
  "iframe",
  "img",
  "input",
  "object",
  "output",
  "select",
  "textarea",
] as const

/** The attributes that name an element. */
const NAMING = ["id", "name"] as const

/**
 * Parses pasted HTML or embed code into an inert document in which no
 * element's `name` or `id` shadows a DOM property.
 *
 * @param html - the clipboard's HTML, or embed code pasted as text.
 * @param parser - the parser; its documents have no browsing context, so
 *   nothing in them loads or runs.
 * @returns the document.
 */
export function parsePastedHtml(html: string, parser: DOMParser): Document {
  const document = parser.parseFromString(html, "text/html")
  // Until the names are gone, a method of the parsed document or of a form in
  // it may be shadowed itself (`<img name="getElementsByTagName">`), so every
  // method is taken from an empty document. Its properties are also the ones
  // that a name can hide. No selector finds the elements, because jsdom's
  // selector engine reads a property of the searched document (`compatMode`).
  const plain = parser.parseFromString("", "text/html")
  const form = plain.createElement("form")
  for (const tag of EXPOSED) {
    for (const element of plain.getElementsByTagName.call(document, tag)) {
      for (const attribute of NAMING) {
        const value = form.getAttribute.call(element, attribute)
        if (value !== null && (value in form || value in plain)) {
          form.removeAttribute.call(element, attribute)
        }
      }
    }
  }
  return document
}
