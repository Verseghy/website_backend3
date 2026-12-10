/**
 * The „Információk menü” in a real browser against backend3 (parity
 * MENU-01, MENU-02; ADR 0018 §3): a menücsoport created at the top level, a
 * page link to a hidden seed page created last in it and flagged in the
 * list, an external link after it, an edit that turns an item into another
 * kind without moving it, and a link of the wrong form refused at its input.
 *
 * It needs the seed account and the seed's pages (`seed-pages.ts`), one of
 * which, a hidden one, it links. The menu has no trash yet, so each test's
 * items are moved out of the live ones with `psql` when the test ends
 * (`database.ts`): no list shows them, and they take no place in the menu.
 * Every name ends in random characters, so the tests that run beside each
 * other find only their own items.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_PAGES } from "./seed-pages.ts"

/** The menu items' endpoint. */
const MENU_ITEMS_PATH = "/api/admin/menu-items"

/** The admin's path of the menu item list. */
const LIST = "/admin/menu_items"

/** The label of the save button that stays on the edit page. */
const GO_ON = "Mentés és szerkesztés"

/** The label of the save button that goes back to the list. */
const BACK = "Mentés és vissza"

/** The seed's hidden page, which a menu item may link (ADR 0018 §3.2). */
const HIDDEN_PAGE = String(
  SEED_PAGES.find(([, , , published]) => !published)?.[0]
)

// The refusal that the test provokes: an internal link of another form.
test.use({
  expectedHttpErrors: [
    [{ status: 422, path: MENU_ITEMS_PATH }],
    { scope: "test" },
  ],
})

/** The ids of the items that the running test has created. */
let written: number[] = []

test.afterEach(async () => {
  const ids = written
  written = []
  for (const id of ids) {
    await updateOneRow(
      `UPDATE menu_items SET deleted_at = CURRENT_TIMESTAMP WHERE id = ${String(id)} AND deleted_at IS NULL`
    )
  }
})

/**
 * The form's inputs.
 *
 * @param page - the test's page.
 * @returns the name and link inputs and the kinds' radio buttons.
 */
function inputs(page: Page) {
  return {
    name: page.getByRole("textbox", { name: /^Név/ }),
    link: page.getByRole("textbox", { name: /^Link/ }),
    pageLink: page.getByRole("radio", { name: "Oldal", exact: true }),
    internalLink: page.getByRole("radio", { name: "Belső link", exact: true }),
    externalLink: page.getByRole("radio", { name: "Külső link", exact: true }),
  }
}

/**
 * Presses a save button and waits for the server's answer. With the keyboard,
 * as in `page-forms.spec.ts`: the notice of a refused save lies over the
 * buttons. A created item joins {@link written}.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(MENU_ITEMS_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: button, exact: true }).press("Enter")
  const response = await answer
  const body = (await response.json()) as unknown
  if (response.status() === 201) {
    written.push((body as { id: number }).id)
  }
  return { status: response.status(), body }
}

/**
 * Searches a picker's popup for a record that only it matches, chooses it
 * with the keyboard, and waits until the popup has gone, as
 * `post-forms.spec.ts` does.
 *
 * @param page - the test's page.
 * @param label - the field's label, which also names the picker's popup.
 * @param name - the record's name, which no other offered record's holds.
 */
async function pick(page: Page, label: string, name: string) {
  await page
    .getByRole("button", { name: `${label} Kiválasztás`, exact: true })
    .click()
  const popup = page.getByRole("dialog", { name: label, exact: true })
  const search = popup.getByRole("combobox", { name: "Keresés név szerint" })
  await search.fill(name)
  // The search's answer first. The list before it may offer the same one
  // record, but the picker takes no Enter while its list is busy, and a
  // click on a list that is being replaced may land beside the option.
  await expect(popup.getByRole("listbox")).toHaveAttribute("aria-busy", "false")
  await expect(popup.getByRole("option")).toHaveText([name])
  await search.press("Enter")
  // The popup closes by itself, and stays visible while it fades out: the
  // next picker's popup would meet it there.
  await expect(search).toBeHidden()
}

/**
 * Opens the create form from the list.
 *
 * @param page - the test's page, signed in.
 */
async function openCreate(page: Page) {
  await page.goto(LIST)
  await page.getByRole("link", { name: "Új", exact: true }).click()
  await expect(
    page.getByRole("heading", { name: "Menüpont létrehozása" })
  ).toBeVisible()
}

/**
 * A unique name for a written item.
 *
 * @param what - the start of the name.
 * @returns the name, which ends in eight random characters.
 */
function writtenName(what: string): string {
  return `${what} ${randomUUID().slice(0, 8)}`
}

test.describe("the „Információk menü”", () => {
  test("create a menücsoport, a page link last in it, and an external link after it", async ({
    page,
  }) => {
    const group = writtenName("E2E menücsoport")
    const pageItem = `${group} oldal`
    const external = `${group} partner`
    const { name, link, internalLink, externalLink } = inputs(page)
    await signIn(page)

    // A top-level internal link.
    await openCreate(page)
    await name.fill(group)
    await internalLink.click()
    await link.fill(" /rolunk ")
    const created = await save(page, BACK, "POST")
    expect(created).toMatchObject({
      status: 201,
      body: {
        name: group,
        kind: "internal_link",
        page_id: null,
        link: "/rolunk",
        parent_id: null,
        parent_name: null,
      },
    })
    const groupId = (created.body as { id: number }).id
    await expect(page).toHaveURL(new RegExp(`${LIST}$`))

    // A page link to a hidden page, into the new menücsoport: the first
    // item there.
    await openCreate(page)
    await name.fill(pageItem)
    await pick(page, "Oldal", HIDDEN_PAGE)
    await pick(page, "Menücsoport", group)
    expect(await save(page, BACK, "POST")).toMatchObject({
      status: 201,
      body: {
        name: pageItem,
        kind: "page_link",
        page_title: HIDDEN_PAGE,
        page_hidden: true,
        link: null,
        parent_id: groupId,
        parent_name: group,
        position: 0,
      },
    })

    // An external link goes last into the same menücsoport.
    await openCreate(page)
    await name.fill(external)
    await externalLink.click()
    await link.fill("https://example.org/partner")
    await pick(page, "Menücsoport", group)
    expect(await save(page, BACK, "POST")).toMatchObject({
      status: 201,
      body: { kind: "external_link", parent_id: groupId, position: 1 },
    })

    // The list finds the three by the menücsoport's name, and flags the
    // hidden page.
    await page.goto(LIST)
    await page.getByRole("textbox", { name: "Keresés" }).fill(group)
    const rows = page.getByRole("row").filter({ hasText: group })
    await expect(rows).toHaveCount(3)
    await expect(rows.filter({ hasText: pageItem })).toContainText(
      `${HIDDEN_PAGE}Rejtett oldal`
    )
    await expect(rows.filter({ hasText: external })).toContainText(
      "https://example.org/partner"
    )
    // „Felső szint” leaves the two inside the menücsoport out.
    await page.getByRole("button", { name: "Felső szint", exact: true }).click()
    await expect(rows).toHaveCount(1)
  })

  test("turn an item into another kind without moving it, and refuse a link of another form", async ({
    page,
  }) => {
    const item = writtenName("E2E menüpont")
    const { name, link, pageLink, internalLink } = inputs(page)
    await signIn(page)

    await openCreate(page)
    await name.fill(item)
    await internalLink.click()
    // No slash: not a path of the site (ADR 0018 §3.2).
    await link.fill("hirek")
    expect(await save(page, GO_ON, "POST")).toMatchObject({ status: 422 })
    await expect(link).toHaveAccessibleDescription(
      /A belső link perjellel \(\/\) kezdődik/
    )
    await link.fill("/hirek")
    const created = await save(page, GO_ON, "POST")
    expect(created).toMatchObject({ status: 201 })
    const { id, position } = created.body as { id: number; position: number }
    await expect(page).toHaveURL(new RegExp(`${LIST}/${String(id)}$`))
    await expect(
      page.getByRole("heading", { name: `Menüpont szerkesztése: ${item}` })
    ).toBeVisible()
    // The menücsoport is shown, not chosen: an edit never moves an item.
    await expect(page.getByText("Felső szint", { exact: true })).toBeVisible()
    await expect(
      page.getByRole("button", { name: /^Menücsoport / })
    ).toHaveCount(0)

    // To a page link: the link goes, the page comes, the place stays.
    await name.fill(`${item} oldal`)
    await pageLink.click()
    // A published page whose title no other seed title holds, so that the
    // search offers it alone („Őszi próbaoldal” is in „Őszi próbaoldal?”).
    const [published] =
      SEED_PAGES.find(
        ([title, , , isPublished]) =>
          isPublished &&
          SEED_PAGES.every(
            ([other]) => other === title || !other.includes(title)
          )
      ) ?? []
    await pick(page, "Oldal", String(published))
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: {
        id,
        name: `${item} oldal`,
        kind: "page_link",
        page_title: published,
        page_hidden: false,
        link: null,
        parent_id: null,
        position,
      },
    })
  })
})
