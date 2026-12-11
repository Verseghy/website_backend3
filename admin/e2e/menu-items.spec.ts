/**
 * The „Információk menü” in a real browser against backend3 (parity
 * MENU-01 to MENU-03; ADR 0018 §3): the tree with its details pane. A
 * menücsoport created from the header's button shows „Üres menücsoport”
 * until its own button adds a page link to a hidden seed page, flagged
 * „Rejtett oldal”, and an external link after it, each last in it; the
 * menücsoport collapses and expands. A node opens its edit form beside the
 * tree, which a reload keeps; an edit turns the item into another kind
 * without moving it, the tree shows its new name, and a link of the wrong
 * form is refused at its input.
 *
 * It needs the seed account and the seed's pages (`seed-pages.ts`), one of
 * which, a hidden one, it links. The menu has no trash yet, so each test's
 * items are moved out of the live ones with `psql` when the test ends
 * (`database.ts`): no tree shows them, and they take no place in the menu.
 * Every name ends in random characters, so the tests that run beside each
 * other find only their own items in the one tree they share.
 */
import { randomUUID } from "node:crypto"

import type { Locator, Page } from "@playwright/test"

import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_PAGES } from "./seed-pages.ts"

/** The menu items' endpoint. */
const MENU_ITEMS_PATH = "/api/admin/menu-items"

/** The admin's path of the menu's tree. */
const TREE = "/admin/menu_items"

/** The label of the save button that stays on the edit form. */
const GO_ON = "Mentés és szerkesztés"

/** The label of the save button that goes back to the tree alone. */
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
 * The tree's landmark.
 *
 * @param page - the test's page.
 * @returns its locator.
 */
function treeOf(page: Page): Locator {
  return page.getByRole("navigation", { name: "Menüpontok", exact: true })
}

/**
 * The list item of a node, with its children's list when it has any.
 *
 * @param page - the test's page.
 * @param name - the node's name.
 * @returns its locator.
 */
function node(page: Page, name: string): Locator {
  return treeOf(page)
    .getByRole("listitem")
    .filter({ has: page.getByRole("link", { name, exact: true }) })
    .last()
}

/**
 * The list of a node's children, which its disclosure button controls.
 *
 * @param page - the test's page.
 * @param name - the node's name.
 * @returns the button and the list.
 */
async function childrenOf(page: Page, name: string) {
  const toggle = treeOf(page).getByRole("button", {
    name: `„${name}” alatti elemek megjelenítése vagy elrejtése`,
    exact: true,
  })
  const id = await toggle.getAttribute("aria-controls")
  return { toggle, list: page.locator(`[id="${String(id)}"]`) }
}

/**
 * Opens the create form for the top level with the header's button.
 *
 * @param page - the test's page, signed in.
 */
async function openTopLevelCreate(page: Page) {
  await page.goto(TREE)
  await page
    .getByRole("link", { name: "Új felső szintű menüpont", exact: true })
    .click()
  await expect(
    page.getByRole("heading", { name: "Menüpont létrehozása" })
  ).toBeVisible()
}

/**
 * Opens the create form for a menücsoport with its button in the tree.
 *
 * @param page - the test's page, on the tree.
 * @param group - the menücsoport's name.
 */
async function openChildCreate(page: Page, group: string) {
  await treeOf(page)
    .getByRole("link", { name: `Új menüpont ide: ${group}`, exact: true })
    .click()
  await expect(
    page.getByRole("heading", { name: "Menüpont létrehozása" })
  ).toBeVisible()
  // The menücsoport is already chosen, so its picker offers to replace it.
  await expect(
    page.getByRole("button", { name: "Menücsoport Csere", exact: true })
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
  test("create a menücsoport from the header, a page link and an external link in it from its button, and see them nested", async ({
    page,
  }) => {
    const group = writtenName("E2E menücsoport")
    const pageItem = `${group} oldal`
    const external = `${group} partner`
    const { name, link, internalLink, externalLink } = inputs(page)
    await signIn(page)

    // A top-level internal link, which is an empty menücsoport so far.
    await openTopLevelCreate(page)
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
    await expect(page).toHaveURL(new RegExp(`${TREE}$`))
    await expect(node(page, group)).toContainText("/rolunk")
    await expect(node(page, group)).toContainText("Üres menücsoport")

    // A page link to a hidden page, from the menücsoport's button: the
    // first item there.
    await openChildCreate(page, group)
    await name.fill(pageItem)
    await pick(page, "Oldal", HIDDEN_PAGE)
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
    await openChildCreate(page, group)
    await name.fill(external)
    await externalLink.click()
    await link.fill("https://example.org/partner")
    expect(await save(page, BACK, "POST")).toMatchObject({
      status: 201,
      body: { kind: "external_link", parent_id: groupId, position: 1 },
    })

    // The tree holds the two in the menücsoport, in the menu's order; the
    // hidden page is flagged, and the menücsoport is no longer empty.
    await expect(page).toHaveURL(new RegExp(`${TREE}$`))
    const { toggle, list } = await childrenOf(page, group)
    await expect(toggle).toHaveAttribute("aria-expanded", "true")
    await expect(list.getByRole("link")).toHaveText([pageItem, external])
    await expect(
      list.getByRole("listitem").filter({ hasText: pageItem })
    ).toContainText(`${HIDDEN_PAGE}`)
    await expect(
      list.getByRole("listitem").filter({ hasText: pageItem })
    ).toContainText("Rejtett oldal")
    await expect(
      list.getByRole("listitem").filter({ hasText: external })
    ).toContainText("https://example.org/partner")
    await expect(node(page, group)).not.toContainText("Üres menücsoport")
    // Two levels: an item in a menücsoport offers no new item.
    await expect(
      treeOf(page).getByRole("link", { name: `Új menüpont ide: ${pageItem}` })
    ).toHaveCount(0)

    // The menücsoport collapses and expands.
    await toggle.click()
    await expect(toggle).toHaveAttribute("aria-expanded", "false")
    await expect(list).toBeHidden()
    await toggle.click()
    await expect(list.getByRole("link")).toHaveText([pageItem, external])
  })

  test("select an item to edit it beside the tree, turn it into another kind without moving it, and refuse a link of another form", async ({
    page,
  }) => {
    const item = writtenName("E2E menüpont")
    const { name, link, pageLink, internalLink } = inputs(page)
    await signIn(page)

    await openTopLevelCreate(page)
    await name.fill(item)
    await internalLink.click()
    // No slash: not a path of the site (ADR 0018 §3.2).
    await link.fill("hirek")
    expect(await save(page, GO_ON, "POST")).toMatchObject({ status: 422 })
    await expect(link).toHaveAccessibleDescription(
      /A belső link perjellel \(\/\) kezdődik/
    )
    await link.fill("/hirek")
    const created = await save(page, BACK, "POST")
    expect(created).toMatchObject({ status: 201 })
    const { id, position } = created.body as { id: number; position: number }

    // Back on the tree alone; the item's node opens its form beside it.
    await expect(page).toHaveURL(new RegExp(`${TREE}$`))
    await expect(
      page.getByText(
        "Válassz egy menüpontot a szerkesztéshez, vagy hozz létre újat!"
      )
    ).toBeVisible()
    const itemLink = treeOf(page).getByRole("link", { name: item, exact: true })
    await itemLink.click()
    await expect(page).toHaveURL(new RegExp(`${TREE}/${String(id)}$`))
    const heading = page.getByRole("heading", {
      name: `Menüpont szerkesztése: ${item}`,
    })
    await expect(heading).toBeVisible()
    await expect(itemLink).toHaveAttribute("aria-current", "page")
    // The address holds the selection.
    await page.reload()
    await expect(heading).toBeVisible()
    await expect(itemLink).toHaveAttribute("aria-current", "page")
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
    // The tree shows the new name and where it leads, still selected.
    const renamed = treeOf(page).getByRole("link", {
      name: `${item} oldal`,
      exact: true,
    })
    await expect(renamed).toHaveAttribute("aria-current", "page")
    await expect(node(page, `${item} oldal`)).toContainText(String(published))
  })
})
