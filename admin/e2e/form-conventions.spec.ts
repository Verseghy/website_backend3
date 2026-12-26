/**
 * The form and list conventions that every resource shares, in a real browser
 * against backend3 (parity SHR-05, SHR-07).
 *
 * - **The required marker**: every create page, „Oldalbeállítások”, „Fiókom”
 *   and the „Új mappa” dialog have it on exactly the fields that
 *   `tests/fixtures/form_fields.json` says that the server requires. The Rust
 *   test `tests/requests/admin_form_rules.rs` proves those lines, and
 *   `src/resources/form-fields.test.tsx` compares the edit pages with them,
 *   which need a stored record in each state, too.
 * - **A list's cell**: a long text is cut to 40 characters, with the whole of
 *   it in the tooltip and on the edit page. `src/resources/list-cells.test.tsx`
 *   looks at every list; here two that this spec writes a record into stand
 *   for them.
 *
 * It needs the seed account, and deletes what it writes for good.
 */
import type { Locator, Page } from "@playwright/test"

import { truncateText } from "../src/resources/truncate-text.ts"
import {
  fieldLabel,
  formLines,
  formName,
  markerProblems,
  shownLabels,
  type FormLine,
} from "../src/test/form-fields.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { purgeAuthors, writtenAuthorName } from "./written-authors.ts"
import { purgeDishes, writtenDishName } from "./written-dishes.ts"

/** The forms that open without a stored record of their own. */
const FORMS = formLines().filter(
  ({ resource, form }) =>
    form === "create" || resource === "site_settings" || resource === "account"
)

/** The rest of a text that no list shows whole; a dish's name has 64. */
const LONG = " szöveg, amely nem fér el a cellában"

/**
 * Opens a form in its line's state.
 *
 * @param page - the test's page, signed in.
 * @param line - the form.
 * @returns the form, which holds the line's first required field.
 */
async function openForm(page: Page, line: FormLine): Promise<Locator> {
  const { resource, form, state } = line
  const isPage = form === "create" && resource !== "media"
  await page.goto(`/admin/${resource}${isPage ? "/create" : ""}`)
  if (resource === "media") {
    await page.getByRole("button", { name: "Új mappa", exact: true }).click()
  } else if (resource === "site_settings") {
    // A phone number's two inputs, which a list without one does not show.
    await page.getByRole("button", { name: "Hozzáadás", exact: true }).click()
  } else if (resource === "account" && state === "new_email") {
    await page
      .getByRole("textbox", { name: "E-mail-cím" })
      .fill("uj@example.test")
  } else if (state === "published") {
    await page.getByRole("tab", { name: "Közzététel" }).click()
    await page.getByRole("switch", { name: "Közzétéve" }).click()
  } else if (resource === "menu_items") {
    const kinds: Readonly<Record<string, string>> = {
      page_link: "Oldal",
      internal_link: "Belső link",
      external_link: "Külső link",
    }
    await page
      .getByRole("radio", { name: kinds[state ?? ""], exact: true })
      .click()
  }
  // Not the exact text: the marker is part of the label.
  return page
    .locator("form")
    .filter({ hasText: fieldLabel(line, line.required[0] ?? "") })
}

/**
 * Creates a record through the admin API, as its form does.
 *
 * @param page - the test's page, on a page of the admin.
 * @param path - the resource's path below `/api/admin`.
 * @param data - the request.
 * @returns the record's id.
 */
async function create(
  page: Page,
  path: string,
  data: Readonly<Record<string, string>>
): Promise<number> {
  const response = await page.request.post(`/api/admin/${path}`, {
    data,
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
  })
  expect(response.status()).toBe(201)
  return ((await response.json()) as { readonly id: number }).id
}

/**
 * Checks that the list which `search` narrows to one record shows each long
 * text cut, with the whole of it in the tooltip.
 *
 * @param page - the test's page.
 * @param resource - the resource.
 * @param search - the search that finds the record.
 * @param texts - the whole texts.
 */
async function expectCutCells(
  page: Page,
  resource: string,
  search: string,
  texts: readonly string[]
): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q: search }))
  await page.goto(`/admin/${resource}?filter=${filter}`)
  await expect(page.locator("tbody tr")).toHaveCount(1)
  for (const text of texts) {
    const cut = truncateText(text)
    expect(cut).not.toBe(text)
    await expect(
      page.locator("tbody").getByText(cut, { exact: true })
    ).toHaveAttribute("title", text)
  }
}

test.describe("the shared form conventions", () => {
  test("mark exactly the fields that the server requires, on every form", async ({
    page,
  }) => {
    await signIn(page)
    for (const line of FORMS) {
      await test.step(formName(line), async () => {
        const form = await openForm(page, line)
        await expect
          .poll(async () =>
            markerProblems(line, await form.evaluate(shownLabels))
          )
          .toEqual([])
      })
    }
  })

  test.describe("a long text", () => {
    const authors: number[] = []
    const dishes: number[] = []

    test.afterEach(async ({ page }) => {
      await purgeAuthors(page, authors.splice(0))
      await purgeDishes(page, dishes.splice(0))
    })

    test("is cut in the list's cell and whole in its tooltip and on the edit page", async ({
      page,
    }) => {
      await signIn(page)
      const author = {
        short: writtenAuthorName(),
        description: `Leírás:${LONG}`,
      }
      const name = `${author.short}${LONG}`
      const id = await create(page, "authors", {
        name,
        description: author.description,
      })
      authors.push(id)
      await expectCutCells(page, "authors", author.short, [
        name,
        author.description,
      ])
      await page.goto(`/admin/authors/${String(id)}`)
      await expect(page.getByRole("textbox", { name: "Név" })).toHaveValue(name)
      await expect(
        page.getByRole("textbox", { name: "Rövid leírás" })
      ).toHaveValue(author.description)

      const dish = writtenDishName()
      dishes.push(
        await create(page, "dishes", { name: `${dish}${LONG}`, course: "soup" })
      )
      await expectCutCells(page, "dishes", dish, [`${dish}${LONG}`])
    })
  })
})
