/**
 * The „Információk menü” in a real browser against backend3 (parity
 * MENU-01 to MENU-03; ADR 0018 §3): the tree with its details pane. A
 * menücsoport created from the header's button shows „Üres menücsoport”
 * until its own button adds a page link to a hidden seed page, flagged
 * „Rejtett oldal”, and an external link after it, each last in it; the
 * menücsoport collapses and expands. A node opens its edit form beside the
 * tree, which a reload keeps; an edit turns the item into another kind
 * without moving it, the tree shows its new name, and a link of the wrong
 * form is refused at its input. The create form's parent picker shows the
 * tree, with the items of a menücsoport disabled. The selected item moves
 * among the items of its menücsoport with „Fel” and „Le” from the keyboard,
 * and out of its menücsoport with „Kijjebb” and back into it with
 * „Beljebb”, the focus staying on the buttons, and a reload shows the
 * places that the server keeps. With the mouse, an item is dragged by its
 * handle into another menücsoport and down in its own, each shown with its
 * badges before the server answers and kept after a reload; a drop that would
 * make a third level is marked as not allowed and asks nothing, as does a
 * drag that Escape ends; and where the main pointer is a finger, the tree has
 * the buttons and no handle. The open item's form names the menücsoport that
 * the item has been dragged into, or the old one again when the server refuses
 * the move, and what is typed in it is then saved. How a drag meets the tree's other cases is
 * tested in three engines in
 * `src/components/tree/TreeDrag.browser.test.tsx`.
 *
 * It needs the seed account and the seed's pages (`seed-pages.ts`), one of
 * which, a hidden one, it links. Each test's items are deleted for good
 * when the test ends (`written-menu-items.ts`): no tree shows them, and they
 * take no place in the menu. Every name ends in random characters, so the
 * tests that run beside each other find only their own items in the one
 * tree they share. The moves' tests end with a reload of an item's form,
 * and waits until the form has read the item, so that no read of it comes
 * after the cleanup.
 */
import { randomUUID } from "node:crypto"

import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { expectNewestInHistory } from "./history.ts"
import { SEED_PAGES } from "./seed-pages.ts"
import { purgeMenuItems } from "./written-menu-items.ts"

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

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgeMenuItems(page, ids)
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
 * as in `post-forms.spec.ts`. A created item joins {@link written}.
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
 * The list of a node's children, which its disclosure button controls. The
 * list's id follows the node's record, not its place in the tree, so the id
 * read here still names this list when the tree is read again without the
 * items of a test that ran beside this one and has ended.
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
 * Waits until a save has led back to the tree alone, without a form beside it.
 * The address changes before the saved form goes, and the button of the
 * same menücsoport opens the address of that form again.
 *
 * @param page - the test's page.
 */
async function expectTreeAlone(page: Page) {
  await expect(page).toHaveURL(new RegExp(`${TREE}$`))
  await expect(
    page.getByText(
      "Válassz egy menüpontot a szerkesztéshez, vagy hozz létre újat!"
    )
  ).toBeVisible()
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
 * The create form's parent picker.
 *
 * @param page - the test's page.
 * @returns its radio group.
 */
function parentPicker(page: Page): Locator {
  return page.getByRole("radiogroup", { name: "Menücsoport", exact: true })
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
  // The menücsoport is already chosen in the parent picker.
  await expect(
    parentPicker(page).getByRole("radio", { name: group, exact: true })
  ).toBeChecked()
}

/**
 * Presses Enter on the focused move button and waits for the move's answer,
 * which is the whole tree.
 *
 * @param page - the test's page, with a move button focused.
 * @returns the request's body.
 */
async function pressMove(page: Page): Promise<unknown> {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.endsWith("/move") &&
      response.request().method() === "POST"
  )
  await page.keyboard.press("Enter")
  const response = await answer
  expect(response.status()).toBe(200)
  const tree = (await response.json()) as { data: unknown[] }
  expect(tree.data.length).toBeGreaterThanOrEqual(3)
  return response.request().postDataJSON() as unknown
}

/** Where on a node's row the pointer goes: near its edges, or its middle. */
const PARTS = { upper: 0.1, middle: 0.5, lower: 0.9 } as const

/**
 * A node's own row, without its children's: its handle, link and buttons.
 *
 * @param page - the test's page.
 * @param name - the node's name.
 * @returns its locator.
 */
function rowOf(page: Page, name: string): Locator {
  return treeOf(page)
    .locator("[data-tree-row]")
    .filter({ has: page.getByRole("link", { name, exact: true }) })
}

/**
 * The mark of the place that a drop would name, on a node's row.
 *
 * @param page - the test's page, during a drag.
 * @param name - the node's name.
 * @param zone - whether the place is before, after or inside the node.
 * @returns its locator, which matches nothing without the mark.
 */
function markOn(
  page: Page,
  name: string,
  zone: "before" | "after" | "inside"
): Locator {
  return rowOf(page, name).locator(`[data-drop-mark="${zone}"]`)
}

/**
 * Moves the mouse, with a button held or not, over a node's row.
 *
 * @param page - the test's page.
 * @param name - the node's name.
 * @param part - which part of the row.
 */
async function pointAt(page: Page, name: string, part: keyof typeof PARTS) {
  const box = await rowOf(page, name).boundingBox()
  expect(box, `the row of ${name}`).not.toBeNull()
  const { x, y, width, height } = box ?? { x: 0, y: 0, width: 0, height: 0 }
  // Twice on the same spot: during a drag, Playwright's Chromium answers the
  // move onto another element with `dragenter` alone, and sends `dragover`,
  // which a real mouse repeats even at rest, with the next move.
  const point = [x + width / 2, y + height * PARTS[part]] as const
  expect(point[1], `the row of ${name} is in the window`).toBeLessThan(
    page.viewportSize()?.height ?? 0
  )
  await page.mouse.move(...point)
  await page.mouse.move(...point)
}

/**
 * Presses the mouse on a node's handle and moves it a little, which starts
 * the browser's own drag, and waits until the tree shows the node as held.
 *
 * @param page - the test's page.
 * @param name - the node's name.
 */
async function grab(page: Page, name: string) {
  const row = rowOf(page, name)
  await row.locator('[draggable="true"]').hover()
  await page.mouse.down()
  await pointAt(page, name, "middle")
  await expect(row).toHaveClass(/opacity-50/)
}

/**
 * Holds the moves' requests back until the test lets them go, so that what
 * the tree shows meanwhile is its own.
 *
 * @param page - the test's page.
 * @returns the bodies of the moves asked so far, and `letGo`, which sends
 *   them on, with every later one.
 */
async function holdMoves(page: Page) {
  const asked: unknown[] = []
  let letGo!: () => void
  const gate = new Promise<void>((resolve) => {
    letGo = resolve
  })
  await page.route(`**${MENU_ITEMS_PATH}/*/move`, async (route) => {
    asked.push(route.request().postDataJSON())
    await gate
    await route.continue()
  })
  return { asked, letGo }
}

/**
 * The menücsoport that the edit form of the open item names.
 *
 * @param page - the test's page, with the form open.
 * @returns its locator.
 */
function shownParent(page: Page): Locator {
  return page
    .locator("dl")
    .filter({ has: page.getByText("Menücsoport", { exact: true }) })
    .getByRole("definition")
    .first()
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

/**
 * Creates an internal link through the API, as the forms above do through
 * the screen, for a test about something else than the create. It joins
 * {@link written}.
 *
 * @param page - the signed-in page, on an admin address.
 * @param name - the item's name.
 * @param parentId - its menücsoport's id, or `null` for the top level.
 * @returns the item's id.
 */
async function createItem(
  page: Page,
  name: string,
  parentId: number | null
): Promise<number> {
  const response = await page.request.post(MENU_ITEMS_PATH, {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: {
      name,
      kind: "internal_link",
      page_id: null,
      link: "/rolunk",
      parent_id: parentId,
    },
  })
  expect(response.status(), `create ${name}`).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.push(id)
  return id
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
    await expectTreeAlone(page)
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
    await expectTreeAlone(page)

    // An external link goes last into the same menücsoport. The picker
    // offers no item of a menücsoport as a parent: the menu has two levels.
    await openChildCreate(page, group)
    await expect(
      parentPicker(page).getByRole("radio", { name: pageItem, exact: true })
    ).toBeDisabled()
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
    const { id } = created.body as { id: number }

    // Back on the tree alone; the item's node opens its form beside it.
    await expectTreeAlone(page)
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
    await expect(parentPicker(page)).toHaveCount(0)

    // To a page link: the link goes, the page comes, the place stays: the
    // top level. Its number there is not compared: the tests that run beside
    // this one add items to the top level and delete theirs, which closes
    // their gaps. That an edit keeps the number is
    // `tests/requests/admin_menu_items_write.rs`'s.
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
  test("move the selected item up and down among its siblings with the keyboard, and keep the order after a reload", async ({
    page,
  }) => {
    const group = writtenName("E2E sorrend")
    const [first, second, third] = ["első", "második", "harmadik"].map(
      (what) => `${group} ${what}`
    )
    await signIn(page)
    await page.goto(TREE)
    const groupId = await createItem(page, group, null)
    const ids = new Map<string, number>()
    for (const name of [first, second, third]) {
      ids.set(name, await createItem(page, name, groupId))
    }

    // The third item, selected: only it offers „Fel” and „Le”.
    await page.goto(`${TREE}/${String(ids.get(third))}`)
    const { list } = await childrenOf(page, group)
    await expect(list.getByRole("link")).toHaveText([first, second, third])
    const up = node(page, third).getByRole("button", {
      name: "Fel",
      exact: true,
    })
    const down = node(page, third).getByRole("button", {
      name: "Le",
      exact: true,
    })
    await expect(down).toBeDisabled()
    await expect(
      treeOf(page).getByRole("button", { name: "Fel", exact: true })
    ).toHaveCount(1)

    const pressEnter = () => pressMove(page)

    // The keyboard reaches „Fel” from the selected node's link: it is the
    // next stop of the tab order („Le” is disabled at the end of the list).
    const link = node(page, third).getByRole("link", {
      name: third,
      exact: true,
    })
    await link.focus()
    await page.keyboard.press("Tab")
    await expect(up).toBeFocused()

    // „Fel” twice, from the keyboard: the focus stays on the button.
    expect(await pressEnter()).toEqual({ parentId: groupId, index: 1 })
    await expect(list.getByRole("link")).toHaveText([first, third, second])
    await expect(up).toBeFocused()
    expect(await pressEnter()).toEqual({ parentId: groupId, index: 0 })
    await expect(list.getByRole("link")).toHaveText([third, first, second])
    // At the top „Fel” has nowhere to go, so the focus moves to „Le”.
    await expect(up).toBeDisabled()
    await expect(down).toBeFocused()
    await expect(
      page.getByRole("status").filter({ hasText: `„${third}”` })
    ).toHaveText(`„${third}” új helye: 1. a(z) 3 közül.`)

    // „Le” once: React moves the node's DOM, and the focus comes back.
    expect(await pressEnter()).toEqual({ parentId: groupId, index: 1 })
    await expect(list.getByRole("link")).toHaveText([first, third, second])
    await expect(down).toBeFocused()

    // The server keeps the order: a reload reads it.
    await page.reload()
    await expect(
      (await childrenOf(page, group)).list.getByRole("link")
    ).toHaveText([first, third, second])
    // The reload also reads the selected item for its form beside the tree.
    // The test ends only once that read has been answered: `afterEach` deletes
    // the item for good, and a read sent after that answers `404`
    // (`admin/CLAUDE.md`, "The admin gate").
    await expect(
      page.getByRole("heading", { name: `Menüpont szerkesztése: ${third}` })
    ).toBeVisible()
  })

  test("move the selected item out of its menücsoport with „Kijjebb” and back into it with „Beljebb” from the keyboard, and keep its place after a reload", async ({
    page,
  }) => {
    const group = writtenName("E2E szint")
    const [first, second] = [`${group} első`, `${group} második`]
    await signIn(page)
    await page.goto(TREE)
    const groupId = await createItem(page, group, null)
    await createItem(page, first, groupId)
    const secondId = await createItem(page, second, groupId)

    await page.goto(`${TREE}/${String(secondId)}`)
    const { list } = await childrenOf(page, group)
    await expect(list.getByRole("link")).toHaveText([first, second])
    /**
     * A move button of the selected item, wherever the tree shows it.
     *
     * @param name - the button's label.
     * @returns its locator.
     */
    const button = (name: string) =>
      node(page, second).getByRole("button", { name, exact: true })
    // Under the item above it would be a third level.
    await expect(button("Beljebb")).toBeDisabled()
    await expect(button("Kijjebb")).toBeEnabled()

    // „Kijjebb”: onto the top level, right after the menücsoport.
    await button("Kijjebb").focus()
    expect(await pressMove(page)).toMatchObject({ parentId: null })
    await expect(list.getByRole("link")).toHaveText([first])
    await expect(
      treeOf(page).getByRole("link", { name: second, exact: true })
    ).toHaveAttribute("aria-current", "page")
    // The node was mounted anew on the top level, where it has no
    // menücsoport to leave: the focus is on its first enabled button.
    await expect(button("Kijjebb")).toBeDisabled()
    await expect(button("Fel")).toBeFocused()
    await expect(
      page.getByRole("status").filter({ hasText: `„${second}”` })
    ).toHaveText(
      new RegExp(
        `^„${second}” új helye: a felső szinten \\d+\\. a\\(z\\) \\d+ közül\\.$`
      )
    )

    // „Beljebb”: last into the menücsoport above it, its old one.
    await expect(button("Beljebb")).toBeEnabled()
    await button("Beljebb").focus()
    expect(await pressMove(page)).toEqual({ parentId: groupId, index: 1 })
    await expect(list.getByRole("link")).toHaveText([first, second])
    await expect(button("Beljebb")).toBeDisabled()
    await expect(button("Fel")).toBeFocused()
    await expect(
      page.getByRole("status").filter({ hasText: `„${second}”` })
    ).toHaveText(`„${second}” új helye: „${group}” alatt 2. a(z) 2 közül.`)

    // The server keeps the place: a reload reads it, and the form waits for
    // its read of the item before the test ends (`afterEach`).
    await page.reload()
    await expect(
      (await childrenOf(page, group)).list.getByRole("link")
    ).toHaveText([first, second])
    await expect(
      page.getByRole("heading", { name: `Menüpont szerkesztése: ${second}` })
    ).toBeVisible()
  })
})

test.describe("the „Információk menü” under the mouse", () => {
  // Room for the whole tree, with the items of the tests that run beside
  // these: the mouse of a test cannot point below the window, where a real
  // drag would scroll the page.
  test.use({ viewport: { width: 1280, height: 2400 } })

  test("drag an item into an empty menücsoport and down in its own, shown with the badges before the server answers, and keep both after a reload", async ({
    page,
  }) => {
    const [from, to] = [writtenName("E2E honnan"), writtenName("E2E hová")]
    const only = `${from} egyetlen`
    const [first, second, third] = ["első", "második", "harmadik"].map(
      (what) => `${to} ${what}`
    )
    await signIn(page)
    await page.goto(TREE)
    const fromId = await createItem(page, from, null)
    const toId = await createItem(page, to, null)
    await createItem(page, only, fromId)
    await page.goto(TREE)
    await expect(rowOf(page, to)).toContainText("Üres menücsoport")
    await expect(rowOf(page, from)).not.toContainText("Üres menücsoport")

    // Into the empty menücsoport: its first item, and the other's last one.
    const { asked, letGo } = await holdMoves(page)
    await grab(page, only)
    await pointAt(page, to, "middle")
    await expect(markOn(page, to, "inside")).toHaveAttribute(
      "data-drop-refused",
      "false"
    )
    expect(asked).toEqual([])
    await page.mouse.up()
    // At once, while the server's answer is held back.
    await expect(rowOf(page, from)).toContainText("Üres menücsoport")
    await expect(rowOf(page, to)).not.toContainText("Üres menücsoport")
    const { list } = await childrenOf(page, to)
    await expect(list.getByRole("link")).toHaveText([only])
    await expect.poll(() => asked).toEqual([{ parentId: toId, index: 0 }])
    const status = page.getByRole("status").filter({ hasText: `„${only}”` })
    await expect(status).toHaveCount(0)
    letGo()
    await expect(status).toHaveText(
      `„${only}” új helye: „${to}” alatt 1. a(z) 1 közül.`
    )

    // Down in one list: counted without the item itself.
    for (const name of [first, second, third]) {
      await createItem(page, name, toId)
    }
    await page.reload()
    await expect(list.getByRole("link")).toHaveText([
      only,
      first,
      second,
      third,
    ])
    await grab(page, first)
    await pointAt(page, third, "upper")
    await expect(markOn(page, third, "before")).toBeVisible()
    await page.mouse.up()
    const reordered = [only, second, first, third]
    await expect(list.getByRole("link")).toHaveText(reordered)
    await expect(
      page.getByRole("status").filter({ hasText: `„${first}”` })
    ).toHaveText(`„${first}” új helye: 3. a(z) 4 közül.`)
    expect(asked).toEqual([
      { parentId: toId, index: 0 },
      { parentId: toId, index: 2 },
    ])

    // The server keeps both.
    await page.reload()
    await expect(
      (await childrenOf(page, to)).list.getByRole("link")
    ).toHaveText(reordered)
    await expect(rowOf(page, from)).toContainText("Üres menücsoport")
  })

  test("refuse a drop that would make a third level, and end a drag with Escape, without a request", async ({
    page,
  }) => {
    const [group, other] = [writtenName("E2E teli"), writtenName("E2E másik")]
    const [item, otherItem] = [`${group} elem`, `${other} elem`]
    await signIn(page)
    await page.goto(TREE)
    const groupId = await createItem(page, group, null)
    const otherId = await createItem(page, other, null)
    await createItem(page, item, groupId)
    await createItem(page, otherItem, otherId)
    await page.goto(TREE)
    const { asked, letGo } = await holdMoves(page)
    letGo()

    // A menücsoport with an item, into another and beside its item.
    await grab(page, group)
    for (const [target, part, zone] of [
      [other, "middle", "inside"],
      [otherItem, "upper", "before"],
    ] as const) {
      await pointAt(page, target, part)
      await expect(markOn(page, target, zone)).toHaveAttribute(
        "data-drop-refused",
        "true"
      )
    }
    await page.mouse.up()
    await expect(rowOf(page, group)).not.toHaveClass(/opacity-50/)
    await expect(treeOf(page).locator("[data-drop-mark]")).toHaveCount(0)

    // An allowed place, but Escape before the mouse is let go.
    await grab(page, item)
    await pointAt(page, other, "middle")
    await expect(markOn(page, other, "inside")).toHaveAttribute(
      "data-drop-refused",
      "false"
    )
    await page.keyboard.press("Escape")
    await expect(rowOf(page, item)).not.toHaveClass(/opacity-50/)
    await expect(treeOf(page).locator("[data-drop-mark]")).toHaveCount(0)
    await page.mouse.up()

    // The third drag is the only one that asks, so the two before it, whose
    // requests would have come first, asked nothing.
    await grab(page, item)
    await pointAt(page, otherItem, "lower")
    await expect(markOn(page, otherItem, "after")).toBeVisible()
    await page.mouse.up()
    await expect(
      page.getByRole("status").filter({ hasText: `„${item}”` })
    ).toHaveText(`„${item}” új helye: „${other}” alatt 2. a(z) 2 közül.`)
    expect(asked).toEqual([{ parentId: otherId, index: 1 }])
  })
})

test.describe("the open item's form beside a move", () => {
  // As above: room for the whole tree under the mouse.
  test.use({
    viewport: { width: 1280, height: 2400 },
    // The move that the second test lets the server refuse.
    expectedHttpErrors: [
      [{ status: 422, path: /^\/api\/admin\/menu-items\/\d+\/move$/ }],
      { scope: "test" },
    ],
  })

  test("name the new menücsoport at once, keep what is typed, and save it on the version that the form was filled with", async ({
    page,
  }) => {
    const [from, to] = [writtenName("E2E régi"), writtenName("E2E új")]
    const [item, neighbour] = [`${from} elem`, `${from} szomszéd`]
    const { name } = inputs(page)
    await signIn(page)
    await page.goto(TREE)
    const fromId = await createItem(page, from, null)
    const toId = await createItem(page, to, null)
    const itemId = await createItem(page, item, fromId)
    await createItem(page, neighbour, fromId)
    await page.goto(`${TREE}/${String(itemId)}`)
    await expect(shownParent(page)).toHaveText(from)
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    const newestEntry = page
      .getByRole("table", { name: "Tevékenységnapló", exact: true })
      .locator("tbody tr")
      .first()
    await expect(newestEntry).toContainText("1. változat")
    const typed = `${item} átírva`
    await name.fill(typed)

    // Another item takes its place in the list: nothing changes in the form.
    await grab(page, neighbour)
    await pointAt(page, item, "upper")
    await expect(markOn(page, item, "before")).toBeVisible()
    await page.mouse.up()
    await expect(
      page.getByRole("status").filter({ hasText: `„${neighbour}”` })
    ).toHaveText(`„${neighbour}” új helye: 1. a(z) 2 közül.`)
    await expect(shownParent(page)).toHaveText(from)
    await expect(name).toHaveValue(typed)

    // The open item itself: its form follows before the server answers.
    const { asked, letGo } = await holdMoves(page)
    await grab(page, item)
    await pointAt(page, to, "middle")
    await page.mouse.up()
    await expect(shownParent(page)).toHaveText(to)
    await expect.poll(() => asked).toEqual([{ parentId: toId, index: 0 }])
    // The editor types on while the answer is on its way.
    await name.press("End")
    await page.keyboard.type(" közben")
    letGo()
    await expect(
      page.getByRole("status").filter({ hasText: `„${item}”` })
    ).toHaveText(`„${item}” új helye: „${to}” alatt 1. a(z) 1 közül.`)
    await expect(shownParent(page)).toHaveText(to)
    await expect(name).toHaveValue(`${typed} közben`)
    await expect(name).toBeFocused()
    // The history's newest entry is the move's.
    await expect(newestEntry).toContainText(`Áthelyezve: ${from} → ${to}`)

    // The moves left the item's version alone, so the save is not refused.
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { id: itemId, name: `${typed} közben`, parent_id: toId },
    })
    await expect(
      node(page, to).getByRole("link", {
        name: `${typed} közben`.slice(0, 20),
      })
    ).toBeVisible()
    await expect(shownParent(page)).toHaveText(to)
    await expectNewestInHistory(page, 2)
  })

  test("name the old place again after a refused move, and keep what is typed", async ({
    page,
  }) => {
    const [group, item] = [writtenName("E2E törölt"), writtenName("E2E marad")]
    const { name } = inputs(page)
    await signIn(page)
    await page.goto(TREE)
    const groupId = await createItem(page, group, null)
    const itemId = await createItem(page, item, null)
    await page.goto(`${TREE}/${String(itemId)}`)
    await expect(shownParent(page)).toHaveText("Felső szint")
    await expect(rowOf(page, group)).toBeVisible()
    await name.fill(`${item} átírva`)

    // Another person deletes the menücsoport, which this tree still shows.
    const deleted = await page.request.delete(
      `${MENU_ITEMS_PATH}/${String(groupId)}`,
      { headers: { Origin: new URL(page.url()).origin } }
    )
    expect(deleted.status()).toBe(200)
    const { asked, letGo } = await holdMoves(page)
    await grab(page, item)
    await pointAt(page, group, "middle")
    await page.mouse.up()
    await expect(shownParent(page)).toHaveText(group)
    await expect.poll(() => asked).toEqual([{ parentId: groupId, index: 0 }])
    letGo()
    await expect(shownParent(page)).toHaveText("Felső szint")
    await expect(rowOf(page, group)).toHaveCount(0)
    await expect(name).toHaveValue(`${item} átírva`)
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { id: itemId, name: `${item} átírva`, parent_id: null },
    })
    await expect(
      treeOf(page).getByRole("link", { name: `${item} átírva`, exact: true })
    ).toBeVisible()
  })
})

test.describe("the „Információk menü” where the main pointer is a finger", () => {
  test.use({ hasTouch: true, isMobile: true })

  test("has the move buttons, and no handle to drag", async ({ page }) => {
    const group = writtenName("E2E érintés")
    const [first, second] = [`${group} első`, `${group} második`]
    await signIn(page)
    await page.goto(TREE)
    const groupId = await createItem(page, group, null)
    await createItem(page, first, groupId)
    const secondId = await createItem(page, second, groupId)
    await page.goto(`${TREE}/${String(secondId)}`)
    const row = rowOf(page, second)
    const up = row.getByRole("button", { name: "Fel", exact: true })
    await expect(up).toBeEnabled()
    await expect(row.locator('[draggable="true"]')).toBeHidden()
    await up.tap()
    await expect(
      (await childrenOf(page, group)).list.getByRole("link")
    ).toHaveText([second, first])
    // The form's read of the item, and the move's answer, before the cleanup.
    await expect(
      page.getByRole("heading", { name: `Menüpont szerkesztése: ${second}` })
    ).toBeVisible()
    await expect(
      page.getByRole("status").filter({ hasText: `„${second}”` })
    ).toHaveText(`„${second}” új helye: 1. a(z) 2 közül.`)
  })
})
