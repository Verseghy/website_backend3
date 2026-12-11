/**
 * The page forms in a real browser against backend3 (parity PAGE-01, PAGE-02;
 * ADR 0018 §2, ADR 0073): a page created with its slug made from the title,
 * a title edit that keeps the slug, „Megnyitás a honlapon” at the public
 * address on the edit page and on the list's row, an emptied slug of an edit
 * refused, a slug that another page has refused at its input, a slug edit
 * with the warning of a published page, the page hidden, an old version
 * brought back from the history with „Közzétéve” left as it is, and a copy
 * made from the list's row, which opens hidden with the next free slug
 * (Clone, ADR 0018 §2.4).
 *
 * It needs the seed account and the seed's pages (`seed-pages.ts`), one of
 * whose slugs it types. The pages have no trash yet, so each test's page is
 * moved out of the live pages with `psql` when the test ends
 * (`database.ts`), its copies too: it no longer takes its slug, and no list
 * shows it. Its title holds none of the terms that `pages.spec.ts` searches
 * for at the same time. A test that ends with the history open waits until it
 * shows the revision of its last save (`history.ts`).
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { expectNewestInHistory } from "./history.ts"
import { SEED_PAGES } from "./seed-pages.ts"

/** The pages' endpoint. */
const PAGES_PATH = "/api/admin/pages"

/** The public site's address in `config/e2e.yaml`. */
const PUBLIC_SITE = "http://localhost:5150"

// The refusal that the test provokes: a slug that a seeded page has.
test.use({
  expectedHttpErrors: [
    [{ status: 409, path: /^\/api\/admin\/pages\/\d+$/ }],
    { scope: "test" },
  ],
})

/**
 * The form's inputs.
 *
 * @param page - the test's page.
 * @returns the four text inputs and „Közzétéve”.
 */
function inputs(page: Page) {
  return {
    title: page.getByRole("textbox", { name: /^Cím/ }),
    slug: page.getByRole("textbox", { name: /^URL-név/ }),
    note: page.getByRole("textbox", { name: /^Belső megjegyzés/ }),
    description: page.getByRole("textbox", { name: /^SEO-leírás/ }),
    published: page.getByRole("switch", { name: "Közzétéve", exact: true }),
  }
}

/** The ids of the pages that the running test has created. */
let written: number[] = []

test.afterEach(async () => {
  const ids = written
  written = []
  for (const id of ids) {
    await updateOneRow(
      `UPDATE pages SET deleted_at = CURRENT_TIMESTAMP WHERE id = ${String(id)} AND deleted_at IS NULL`
    )
  }
})

/**
 * Presses a save button and waits for the server's answer. With the keyboard,
 * as in `post-forms.spec.ts`: the notice of a refused save lies over the
 * buttons, and stays while the mouse is on it. A created page joins
 * {@link written}.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(PAGES_PATH) &&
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
 * A unique title for a written page, and the slug that the server makes
 * from it.
 *
 * @returns the title, which ends in eight random characters, and its slug.
 */
function writtenPage(): { title: string; made: string } {
  const title = `E2E oldal ${randomUUID().slice(0, 8)}`
  return { title, made: title.toLowerCase().replaceAll(" ", "-") }
}

/**
 * Creates a published page through the API, without a slug, so that the
 * server makes it from the title, and opens its edit page. It joins
 * {@link written}.
 *
 * @param page - the test's page, signed in as the seed account.
 * @param title - the page's title.
 * @returns the page's id.
 */
async function openNewPage(page: Page, title: string): Promise<number> {
  const response = await page.request.post(PAGES_PATH, {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { title, slug: null, published: true },
  })
  expect(response.status()).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.push(id)
  await page.goto(`/admin/pages/${String(id)}`)
  await expect(inputs(page).title).toHaveValue(title)
  return id
}

/** The label of the save button that stays on the edit page. */
const GO_ON = "Mentés és szerkesztés"

/**
 * The warning under the slug input of a published page.
 *
 * @param page - the test's page.
 * @returns its locator.
 */
function slugWarning(page: Page) {
  return page.getByText(
    "Ez az oldal közzé van téve: ha megváltoztatod az URL-nevét",
    { exact: false }
  )
}

/**
 * „Megnyitás a honlapon” of a published page, a link.
 *
 * @param page - the test's page.
 * @returns its locator.
 */
function openOnSite(page: Page) {
  return page.getByRole("link", { name: "Megnyitás a honlapon", exact: true })
}

test.describe("the page forms", () => {
  test("create a page with the slug made from its title, and keep the slug on a title edit", async ({
    page,
  }) => {
    const { title: unique, made } = writtenPage()
    const { title, slug, note, description, published } = inputs(page)

    await signIn(page)
    const filter = encodeURIComponent(JSON.stringify({ q: unique }))
    await page.goto(`/admin/pages?filter=${filter}`)
    await page.getByRole("link", { name: "Új", exact: true }).click()
    await expect(
      page.getByRole("heading", { name: "Oldal létrehozása" })
    ).toBeVisible()
    await expect(published).not.toBeChecked()
    // The slug is left empty: the server makes it from the title.
    await title.fill(`  ${unique} `)
    await note.fill("E2E jegyzet")
    await description.fill("Az oldal leírása a keresőknek.")
    await published.click()
    expect(await save(page, GO_ON, "POST")).toMatchObject({
      status: 201,
      body: {
        title: unique,
        slug: made,
        internal_note: "E2E jegyzet",
        seo_description: "Az oldal leírása a keresőknek.",
        published: true,
        public_url: `${PUBLIC_SITE}/information/${made}`,
      },
    })
    await expect(page).toHaveURL(/\/admin\/pages\/\d+$/)
    await expect(slug).toHaveValue(made)
    await expect(openOnSite(page)).toHaveAttribute(
      "href",
      `${PUBLIC_SITE}/information/${made}`
    )
    await expect(openOnSite(page)).toHaveAttribute("target", "_blank")

    // A new title keeps the slug (PAGE-01).
    await title.fill(`${unique} új`)
    await expect(slugWarning(page)).toBeHidden()
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { title: `${unique} új`, slug: made },
    })

    // The page's row in the list opens it on the public site too (PAGE-01).
    await page.goto(`/admin/pages?filter=${filter}`)
    await expect(
      page
        .getByRole("row")
        .filter({ hasText: made })
        .getByRole("link", { name: "Megnyitás a honlapon", exact: true })
    ).toHaveAttribute("href", `${PUBLIC_SITE}/information/${made}`)
  })

  test("refuse a slug that another page has, and move a published page after the warning", async ({
    page,
  }) => {
    const { title: unique, made } = writtenPage()
    const { slug } = inputs(page)
    await signIn(page)
    await openNewPage(page, unique)

    // An edit states its slug (ADR 0018 §2.3): an emptied one is refused at
    // its input, before any request.
    await slug.fill("")
    await page.getByRole("button", { name: GO_ON, exact: true }).press("Enter")
    await expect(slug).toHaveAccessibleDescription(/ Kötelező$/)

    // A slug that a seeded page has is refused at its input.
    const [, taken] = SEED_PAGES[0] ?? []
    await slug.fill(String(taken))
    await expect(slugWarning(page)).toBeVisible()
    expect(await save(page, GO_ON, "PUT")).toMatchObject({ status: 409 })
    await expect(slug).toHaveAccessibleDescription(
      new RegExp(`Már van „${String(taken)}” URL-nevű oldal\\.`)
    )

    // A free slug moves the published page, after the warning.
    await slug.fill(`${made}-uj`)
    await expect(slugWarning(page)).toBeVisible()
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { slug: `${made}-uj` },
    })
    await expect(slugWarning(page)).toBeHidden()
    await expect(openOnSite(page)).toHaveAttribute(
      "href",
      `${PUBLIC_SITE}/information/${made}-uj`
    )
  })

  test("hide a page, and bring its first version back with „Közzétéve” as it is", async ({
    page,
  }) => {
    const { title: unique } = writtenPage()
    const { title, published } = inputs(page)
    await signIn(page)
    await openNewPage(page, unique)

    // A hidden page is not on the public site.
    await title.fill(`${unique} rejtve`)
    await published.click()
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { title: `${unique} rejtve`, published: false },
    })
    await expect(openOnSite(page)).toBeHidden()
    await expect(
      page.getByRole("button", { name: "Megnyitás a honlapon", exact: true })
    ).toBeDisabled()

    // The first version comes back but for „Közzétéve” (ADR 0073): it was
    // published, and the page stays hidden.
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await page
      .getByRole("button", {
        name: "Visszaállítás erre a változatra: 1. változat",
      })
      .click()
    await expect(title).toHaveValue(unique)
    await expect(published).not.toBeChecked()
    await expect(
      page.getByText(
        "Ez a mező a betöltött változatban másként állt, de a mostani értéke maradt: Közzétéve."
      )
    ).toBeVisible()
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { title: unique, published: false },
    })
    await expect(
      page
        .getByRole("table", { name: "Tevékenységnapló", exact: true })
        .locator("tbody tr")
        .first()
    ).toContainText("Visszaállítás egy korábbi változatra")
    // The revert wrote revision 3, which the panel reads last.
    await expectNewestInHistory(page, 3)
  })
})

test.describe("the copy of a page", () => {
  test("copy a page from its row, and open the hidden copy with the next free slug", async ({
    page,
  }) => {
    const { title: unique, made } = writtenPage()
    const { title, slug, published } = inputs(page)
    await signIn(page)
    const source = await openNewPage(page, unique)

    const filter = encodeURIComponent(JSON.stringify({ q: unique }))
    await page.goto(`/admin/pages?filter=${filter}`)
    const answer = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname ===
          `${PAGES_PATH}/${String(source)}/clone` &&
        response.request().method() === "POST"
    )
    await page
      .getByRole("row")
      .filter({ hasText: made })
      .getByRole("button", { name: "Másolat készítése", exact: true })
      .click()
    const response = await answer
    const copy = (await response.json()) as { id: number }
    expect(response.status()).toBe(201)
    written.push(copy.id)
    expect(copy).toMatchObject({
      title: unique,
      slug: `${made}-1`,
      published: false,
      public_url: `${PUBLIC_SITE}/information/${made}-1`,
    })

    // The admin opens the copy at once: hidden, with the source's values.
    await expect(page).toHaveURL(new RegExp(`/admin/pages/${String(copy.id)}$`))
    await expect(
      page.getByText(
        `Elkészült a másolat „${made}-1” URL-névvel. Rejtett, amíg be nem kapcsolod a „Közzétéve” kapcsolót.`
      )
    ).toBeVisible()
    await expect(title).toHaveValue(unique)
    await expect(slug).toHaveValue(`${made}-1`)
    await expect(published).not.toBeChecked()
    // Its history starts with its own creation.
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await expect(
      page
        .getByRole("table", { name: "Tevékenységnapló", exact: true })
        .locator("tbody tr")
    ).toHaveCount(1)

    // The list shows both pages: the source as it was, and the hidden copy.
    await page.goto(`/admin/pages?filter=${filter}`)
    await expect(
      page.getByRole("row").filter({ hasText: `${made}-1` })
    ).toContainText("Rejtett")
    await expect(page.getByRole("row").filter({ hasText: unique })).toHaveCount(
      2
    )
  })
})
