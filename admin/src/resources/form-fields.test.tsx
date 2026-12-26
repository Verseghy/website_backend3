/**
 * The required marker on every form of the admin (parity SHR-07): every field
 * that the server requires has it, and no other field has.
 *
 * What the server requires is not written here: it is
 * `tests/fixtures/form_fields.json`, whose every line the Rust test
 * `tests/requests/admin_form_rules.rs` proves by sending the field empty. This
 * test opens each form of that file in the whole admin and compares its
 * labels. A create or edit page that is registered without a line fails too.
 *
 * What a press on „Mentés” does with an empty field is each form's own test;
 * `e2e/form-conventions.spec.ts` looks at the same markers in a browser.
 */
import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { describe, expect, it } from "vitest"

import { hu } from "@/i18n/hu"
import {
  fieldLabel,
  formLines,
  formName,
  markerProblems,
  shownLabels,
  type FormLine,
} from "@/test/form-fields"
import { sampleRecords } from "@/test/sample-records"
import {
  mountWholeAdmin,
  registeredScreens,
  type StubRecords,
} from "@/test/whole-admin"

/** Records whose texts are short: the name of their member. */
const RECORDS = sampleRecords((member) => member)

/**
 * The records with those of `line`'s state, for an edit form that opens in
 * it.
 *
 * @param line - the form.
 * @returns the records.
 */
function recordsOf({ resource, state }: FormLine): StubRecords {
  if (resource === "posts" && state === "published") {
    return { ...RECORDS, posts: { ...RECORDS.posts, published: true } }
  }
  if (resource === "menu_items" && state !== undefined) {
    const target =
      state === "page_link"
        ? { page_id: 1, page_title: "Oldal", link: null }
        : { page_id: null, page_title: null, link: "/proba" }
    return {
      ...RECORDS,
      menu_items: { ...RECORDS.menu_items, kind: state, ...target },
    }
  }
  return RECORDS
}

/**
 * The page of a form.
 *
 * @param line - the form.
 * @returns the path below the admin's basename.
 */
function pageOf({ resource, form }: FormLine): string {
  switch (resource) {
    case "account":
      return "/account"
    // One record, which its list page edits, and one folder on the page.
    case "site_settings":
    case "media":
      return `/${resource}`
    default:
      return form === "create" ? `/${resource}/create` : `/${resource}/1`
  }
}

/**
 * Takes the steps that bring an open form into its line's state, or that open
 * the dialog of the media library.
 *
 * @param line - the form.
 */
async function reachState({ resource, form, state }: FormLine): Promise<void> {
  if (resource === "media") {
    const name = form === "create" ? hu.media.new_folder.open : /^Átnevezés/
    await userEvent.click(await screen.findByRole("button", { name }))
  } else if (resource === "account" && state === "new_email") {
    const email = await screen.findByRole("textbox", {
      name: hu.auth.account.email,
    })
    await userEvent.type(email, "x")
  } else if (form === "create" && state === "published") {
    await userEvent.click(
      await screen.findByRole("switch", {
        name: hu.enums.post_state.published,
        hidden: true,
      })
    )
  } else if (form === "create" && resource === "menu_items") {
    const kind = state as keyof typeof hu.enums.menu_item_kind
    await userEvent.click(
      await screen.findByRole("radio", { name: hu.enums.menu_item_kind[kind] })
    )
  }
}

/**
 * The form that holds the line's first required field.
 *
 * @param line - the form.
 * @returns the element.
 */
async function openForm(line: FormLine): Promise<HTMLElement> {
  const label = fieldLabel(line, line.required[0] ?? "")
  return waitFor(() => {
    const forms = [...document.querySelectorAll<HTMLElement>("form")].filter(
      (form) => within(form).queryAllByText(label).length > 0
    )
    expect(forms, `the ${formName(line)} form`).toHaveLength(1)
    return forms[0]!
  })
}

describe("the required marker (SHR-07)", () => {
  it.each(formLines().map((line) => [formName(line), line] as const))(
    "%s: is on every field that the server requires and on no other",
    async (_name, line) => {
      const { unanswered } = mountWholeAdmin(pageOf(line), recordsOf(line))
      await reachState(line)
      const form = await openForm(line)
      await waitFor(() => {
        expect(markerProblems(line, shownLabels(form))).toEqual([])
      })
      expect(unanswered).toEqual([])
    }
  )

  it("has a line for every create and edit page that the admin registers", async () => {
    const lines = formLines().map(({ resource, form }) => `${resource} ${form}`)
    const pages = (await registeredScreens(RECORDS)).flatMap(
      ({ name, hasCreate, hasEdit }) => [
        ...(hasCreate ? [`${name} create`] : []),
        ...(hasEdit ? [`${name} edit`] : []),
      ]
    )
    // Guards against a probe that reads nothing.
    expect(pages).toContain("labels create")
    expect(
      pages.filter((page) => !lines.includes(page)),
      "Register these forms in tests/fixtures/form_fields.json"
    ).toEqual([])
  })
})

describe("the comparison itself", () => {
  const LINE: FormLine = {
    resource: "labels",
    form: "create",
    required: ["name"],
    optional: ["color"],
    switches: [],
  }

  it("names the form, the field and the rule of each difference", () => {
    const { name, color } = hu.resources.labels.fields
    expect(markerProblems(LINE, { marked: [name], plain: [color] })).toEqual([])
    expect(markerProblems(LINE, { marked: [color], plain: [name] })).toEqual([
      `labels create, name: SHR-07, the server requires it, but „${name}” has no marker`,
      `labels create, color: SHR-07, the server does not require it, but „${color}” has the marker`,
    ])
    expect(markerProblems(LINE, { marked: [name], plain: ["Új"] })).toEqual([
      `labels create, color: SHR-07, the form shows no „${color}”`,
      "labels create: „Új” is no field of tests/fixtures/form_fields.json",
    ])
  })

  it("reads a marker inside a label, beside it and on a group's heading", () => {
    const root = document.createElement("form")
    root.innerHTML = `
      <label data-slot="form-label"><span>Név<span aria-hidden="true">\u2009*</span></span></label>
      <div><label data-slot="label">Mappa</label><span aria-hidden="true"> *</span></div>
      <div role="group" aria-labelledby="h"><span id="h">Ételek<span aria-hidden="true"> *</span></span></div>
      <label data-slot="form-label"><span>Leírás</span></label>`
    expect(shownLabels(root)).toEqual({
      marked: ["Név", "Mappa", "Ételek"],
      plain: ["Leírás"],
    })
  })
})
