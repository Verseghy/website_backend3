/**
 * Which fields of the admin's forms the server requires, for the tests of the
 * required marker (parity SHR-07): the lines of
 * `tests/fixtures/form_fields.json` and how each field is labelled.
 *
 * The file is the one source for both sides. The Rust test
 * `tests/requests/admin_form_rules.rs` sends every field empty to the server
 * and proves each line; `src/resources/form-fields.test.tsx` and
 * `e2e/form-conventions.spec.ts` compare the forms with the same lines.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import { hu, type MessageTree } from "../i18n/hu.ts"
import { lookupMessage } from "../i18n/messages.ts"

/** One form of the admin in one state. */
export interface FormLine {
  /** The resource, as ra-core names it; `account` for „Fiókom”. */
  readonly resource: string
  /** Which of its forms. */
  readonly form: "create" | "edit"
  /** The state, for a form whose required fields depend on a value. */
  readonly state?: string
  /** The fields with the marker. */
  readonly required: readonly string[]
  /** The fields without it. */
  readonly optional: readonly string[]
  /** The switches, which have none either. */
  readonly switches: readonly string[]
}

/** The labels that are no `resources.<resource>.fields.<field>`. */
const OWN_LABELS: Readonly<Record<string, string>> = {
  "posts.label_ids": "resources.posts.fields.labels",
  "posts.author_id": "resources.posts.fields.author_name",
  "posts.published": "enums.post_state.published",
  "pages.published": "enums.page_state.published",
  "diaktoll_issues.published": "resources.diaktoll_issues.state.published",
  "canteen_days.dish_ids.0": "resources.canteen_days.slots.first",
  "canteen_days.dish_ids.1": "resources.canteen_days.slots.second",
  "canteen_days.dish_ids.2": "resources.canteen_days.slots.third",
  "site_settings.phones.0.number": "resources.site_settings.phone.number",
  "site_settings.phones.0.label": "resources.site_settings.phone.label",
  "account.name": "auth.account.name",
  "account.email": "auth.account.email",
  "account.current_password": "auth.change_password.current",
}

/**
 * The fields of a form's request that the form does not show, by the form's
 * name.
 */
const NOT_SHOWN: Readonly<Record<string, readonly string[]>> = {
  // The page asks for the password only once another address is typed.
  "account edit (stored_email)": ["current_password"],
}

/**
 * The fields that a create page shows beside those of the request: the page
 * sends them, with requests of their own, once the record is stored.
 */
const SENT_LATER: Readonly<Record<string, readonly string[]>> = {
  "authors create": ["image"],
  "colleagues create": ["image"],
  "posts create (draft)": ["images"],
  "posts create (published)": ["images"],
}

/**
 * Reads the lines of `tests/fixtures/form_fields.json`.
 *
 * @returns every form, in the file's order.
 */
export function formLines(): readonly FormLine[] {
  const path = resolve(
    import.meta.dirname,
    "../../../tests/fixtures/form_fields.json"
  )
  const file = JSON.parse(readFileSync(path, "utf8")) as {
    readonly forms: readonly FormLine[]
  }
  return file.forms
}

/**
 * A form in the name of a test and in a message.
 *
 * @param line - the form.
 * @returns for example „posts create (published)”.
 */
export function formName({ resource, form, state }: FormLine): string {
  return state === undefined
    ? `${resource} ${form}`
    : `${resource} ${form} (${state})`
}

/**
 * The Hungarian label of a field.
 *
 * @param line - the form.
 * @param field - the field, as the line names it.
 * @returns the label's text, without a marker.
 * @throws {Error} when `hu.ts` has none: a field with a label of its own
 *   belongs into `OWN_LABELS`.
 */
export function fieldLabel(
  { resource, form }: FormLine,
  field: string
): string {
  const name = `${resource}.${field}`
  const key =
    resource === "media"
      ? `media.${form === "create" ? "new_folder" : "rename"}.${field}`
      : (OWN_LABELS[name] ?? `resources.${resource}.fields.${field}`)
  const label = lookupMessage(hu as MessageTree, key)
  if (label === undefined) {
    throw new Error(`${name}: hu.ts has no ${key}; see OWN_LABELS`)
  }
  return label
}

/** What a form shows, as {@link markerProblems} reads it from the page. */
export interface ShownLabels {
  /** The labels with a marker, without it. */
  readonly marked: readonly string[]
  /** The labels without one. */
  readonly plain: readonly string[]
}

/**
 * Reads the labels of the fields inside `root`. It runs in the browser too
 * (`e2e/form-conventions.spec.ts`), so it uses nothing from outside itself.
 *
 * A marker is what ra-core's `FieldTitle` and `RequiredLabel` write: an
 * element that screen readers do not read, with an asterisk, in the label or
 * right after it. A closed tab's fields count too: they are in the page, and
 * a save sends them. The options of a radio group and the inputs that only
 * show a value, such as a post's link, are no fields.
 *
 * @param root - the form.
 * @returns the labels.
 */
export function shownLabels(root: Element): ShownLabels {
  const marked: string[] = []
  const plain: string[] = []
  const isMarker = (node: Element | null) =>
    node?.getAttribute("aria-hidden") === "true" &&
    node.textContent.trim() === "*"
  const labelled = new Set<Element>(
    [
      ...root.querySelectorAll<HTMLLabelElement>(
        'label[data-slot="form-label"], label[data-slot="label"]'
      ),
    ].filter(
      (label) =>
        label.closest('[role="radiogroup"]') === null &&
        !(label.control instanceof HTMLInputElement && label.control.readOnly)
    )
  )
  // A group of inputs is named by an element of its own.
  for (const group of root.querySelectorAll(
    '[role="group"][aria-labelledby]'
  )) {
    const id = group.getAttribute("aria-labelledby") ?? ""
    const heading = root.querySelector(`[id="${id}"]`)
    if (heading !== null) {
      labelled.add(heading)
    }
  }
  for (const label of labelled) {
    const inside = [...label.querySelectorAll('[aria-hidden="true"]')].find(
      isMarker
    )
    const text = label.textContent.replace(/\s\*$/, "").trim()
    if (inside !== undefined || isMarker(label.nextElementSibling)) {
      marked.push(text)
    } else {
      plain.push(text)
    }
  }
  return { marked, plain }
}

/**
 * Compares what a form shows with its line.
 *
 * @param line - the form.
 * @param shown - its labels.
 * @returns one sentence per difference, each with the resource, the field and
 *   the rule; none when every required field has the marker and no other has.
 */
export function markerProblems(
  line: FormLine,
  { marked, plain }: ShownLabels
): string[] {
  const name = formName(line)
  const notShown = NOT_SHOWN[name] ?? []
  const problems: string[] = []
  const known = new Set<string>()
  for (const field of line.required) {
    const label = fieldLabel(line, field)
    known.add(label)
    if (!marked.includes(label)) {
      problems.push(
        plain.includes(label)
          ? `${name}, ${field}: SHR-07, the server requires it, but „${label}” has no marker`
          : `${name}, ${field}: SHR-07, the form shows no „${label}”`
      )
    }
  }
  for (const field of [
    ...line.optional.filter((one) => !notShown.includes(one)),
    ...line.switches,
    ...(SENT_LATER[name] ?? []),
  ]) {
    const label = fieldLabel(line, field)
    known.add(label)
    if (marked.includes(label)) {
      problems.push(
        `${name}, ${field}: SHR-07, the server does not require it, but „${label}” has the marker`
      )
    } else if (!plain.includes(label)) {
      problems.push(`${name}, ${field}: SHR-07, the form shows no „${label}”`)
    }
  }
  for (const label of [...marked, ...plain]) {
    if (!known.has(label)) {
      problems.push(
        `${name}: „${label}” is no field of tests/fixtures/form_fields.json`
      )
    }
  }
  return problems
}
