/**
 * The post forms in a real browser against backend3 (parity POS-F01, POS-F02,
 * POS-H04, POS-H13, POS-H14, POS-H16; SHR-06 to SHR-08, SHR-11, SHR-18,
 * NEW-06): the tabs, a draft created with the server's today, whatever the
 * browser's clock says, edited from the list and brought back from the history,
 * a draft saved together with its labels and author, whose labels alone change
 * and come back, the required index image, which is refused, replaced and
 * brought back, the server's refusals at their inputs in Hungarian, and a post
 * that is published, featured and unpublished, and that a writer sees read only
 * (ADR 0018 §1.2).
 *
 * It needs the seed account, labels and authors. Posts have no trash yet, so
 * the drafts that a run writes stay in the local E2E database; their titles
 * hold none of the terms that `posts.spec.ts` searches for. The list is only
 * opened searched for such a title: the seeded posts have an image that only
 * `posts.spec.ts` writes, and the console guard fails on a missing one.
 */
import { randomUUID } from "node:crypto"
import { readFile } from "node:fs/promises"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageField, imageFixture } from "./image-field.ts"

/** The address of a stored GIF, at a random name (ADR 0015 §6). */
const INDEX_IMAGE = /^\/storage\/posts_images\/index\/[0-9a-f]{32}\.gif$/

/** The posts' endpoint. */
const POSTS_PATH = "/api/admin/posts"

test.use({
  // The refusals that the tests provoke: of a create, and of an edit.
  expectedHttpErrors: [
    [{ status: 422, path: /^\/api\/admin\/posts(\/\d+)?$/ }],
    { scope: "test" },
  ],
})

/**
 * The inputs of the „Tulajdonságok” tab.
 *
 * @param page - the test's page.
 * @returns their text fields.
 */
function inputs(page: Page) {
  return {
    title: page.getByRole("textbox", { name: /^Cím/ }),
    description: page.getByRole("textbox", { name: /^Rövid leírás/ }),
    date: page.getByRole("textbox", { name: /^Dátum/ }),
    // Exact: the colour picker beside it is „Szín kiválasztása”.
    color: page.getByRole("textbox", { name: "Szín", exact: true }),
  }
}

/** The buttons of the two pickers: the field's label and what they say. */
const ADD_LABEL = "Címkék Hozzáadás"
const CHOOSE_AUTHOR = "Szerző Kiválasztás"

/**
 * Searches a picker's popup for a seeded record and chooses it with the
 * keyboard. The popup is closed afterwards.
 *
 * @param page - the test's page.
 * @param button - the name of the picker's button.
 * @param name - the record's name, which no other record's holds.
 */
async function pick(
  page: Page,
  button: typeof ADD_LABEL | typeof CHOOSE_AUTHOR,
  name: string
): Promise<void> {
  await page.getByRole("button", { name: button, exact: true }).click()
  const search = page.getByRole("combobox", { name: "Keresés név szerint" })
  await search.fill(name)
  await expect(page.getByRole("option")).toHaveText([name])
  await search.press("Enter")
  await expect(
    page.getByRole("button", { name: `„${name}” levétele`, exact: true })
  ).toBeVisible()
  // The author's popup closes by itself. Whether it is open is not asked: it
  // is still visible while it fades out.
  if (button === ADD_LABEL) {
    await search.press("Escape")
  }
  await expect(search).toBeHidden()
}

/** A small image. A GIF: the debug build needs seconds to optimise a PNG. */
const GIF = imageFixture("gif/still.gif")

test.beforeAll(createMediaRoot)

/**
 * Opens the „Képek” tab.
 *
 * @param page - the test's page.
 * @returns the index image's field.
 */
async function openImages(page: Page) {
  await page.getByRole("tab", { name: "Képek", exact: true }).click()
  return imageField(page, "Indexkép")
}

/**
 * Today in Budapest, by this machine's clock, which the local backend3 reads
 * too.
 *
 * @returns the day as the date input shows it.
 */
function todayInBudapest(): string {
  return new Date().toLocaleDateString("hu-HU", {
    timeZone: "Europe/Budapest",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  })
}

/**
 * Presses a save button and waits for the server's answer. With the keyboard:
 * the notice of a refused save lies over the buttons of this long form for a
 * few seconds.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(POSTS_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: button, exact: true }).press("Enter")
  const response = await answer
  return { status: response.status(), body: (await response.json()) as unknown }
}

/**
 * Opens the history of a post with two revisions and loads the first one into
 * the form.
 *
 * @param page - the test's page.
 * @returns the newest row of the activity log.
 */
async function openFirstRevision(page: Page) {
  await page.getByRole("button", { name: "Előzmények", exact: true }).click()
  const entry = page
    .getByRole("table", { name: "Tevékenységnapló", exact: true })
    .locator("tbody tr")
    .first()
  // Loaded before the next save: react-query does not ask again after a save
  // that ends while the first answer is still under way.
  await expect(entry).toContainText("2. változat")
  await page
    .getByRole("button", {
      name: "Visszaállítás erre a változatra: 1. változat",
    })
    .click()
  return entry
}

test.describe("the post forms", () => {
  test("create a draft with today's date, edit it and bring it back from the history", async ({
    page,
  }) => {
    const unique = `E2E piszkozat ${randomUUID().slice(0, 8)}`
    const text = "Első sor\nMásodik sor"
    const { title, description, date, color } = inputs(page)

    await signIn(page)
    // A PC with a wrong clock: today is the server's (ADR 0018 §1.3).
    await page.clock.setFixedTime("2020-02-03T12:00:00Z")
    const filter = encodeURIComponent(JSON.stringify({ q: unique }))
    await page.goto(`/admin/posts?filter=${filter}`)
    // Read on both sides of the form's opening: midnight may pass between.
    const before = todayInBudapest()
    await page.getByRole("link", { name: "Új", exact: true }).click()
    await expect(
      page.getByRole("heading", { name: "Bejegyzés létrehozása" })
    ).toBeVisible()
    await expect(page.getByRole("tab")).toHaveText([
      "Tulajdonságok",
      "Tartalom",
      "Képek",
      "Közzététel",
    ])
    await expect(date).toHaveValue(/^\d{4}\. \d{2}\. \d{2}\.$/)
    const today = await date.inputValue()
    expect([before, todayInBudapest()]).toContain(today)
    const todayIso = today.slice(0, -1).replaceAll(". ", "-")
    await description.fill(text)
    await color.fill("#1e88e5")
    await (await openImages(page)).chooseFile(GIF)

    // A save from another tab without a title leads back to it.
    await page.getByRole("tab", { name: "Tartalom", exact: true }).click()
    await expect(title).toBeHidden()
    await page
      .getByRole("button", { name: "Mentés és vissza", exact: true })
      .click()
    await expect(title).toBeFocused()
    await title.fill(`  ${unique} `)
    expect(await save(page, "Mentés és vissza", "POST")).toMatchObject({
      status: 201,
      body: {
        title: unique,
        description: text,
        date: todayIso,
        published: false,
      },
    })

    // The list is still searched for the new draft.
    await expect(page).toHaveURL(/\/admin\/posts(\?.*)?$/)
    const rows = page.locator("tbody tr")
    await expect(rows).toHaveCount(1)
    await expect(rows).toContainText(today)
    const thumbnail = rows.getByRole("img", { name: /bejegyzés képe$/ })
    await expect(thumbnail).toHaveAttribute("src", INDEX_IMAGE)
    await expect(thumbnail).not.toHaveJSProperty("naturalWidth", 0)
    await rows.getByRole("link", { name: "Szerkesztés", exact: true }).click()
    await expect(page).toHaveURL(/\/admin\/posts\/\d+$/)
    await expect(description).toHaveValue(text)

    await description.fill("")
    await date.fill("2031. 8. 20.")
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { title: unique, description: null, date: "2031-08-20" },
    })

    const entry = await openFirstRevision(page)
    await expect(description).toHaveValue(text)
    await expect(date).toHaveValue(today)
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { title: unique, description: text, date: todayIso },
    })
    await expect(entry).toContainText("Visszaállítás egy korábbi változatra")
    await page.reload()
    await expect(description).toHaveValue(text)
  })

  test("save the labels and the author with the post, and the labels alone", async ({
    page,
  }) => {
    const { title, color } = inputs(page)
    const labels = page
      .getByRole("list", { name: "Címkék", exact: true })
      .getByRole("listitem")
    await signIn(page)
    await page.goto("/admin/posts/create")
    await title.fill(`E2E piszkozat ${randomUUID().slice(0, 8)}`)
    await color.fill("#1e88e5")
    await pick(page, ADD_LABEL, "zsák")
    await pick(page, ADD_LABEL, "cukor")
    await pick(page, CHOOSE_AUTHOR, "Őz szakkör")
    await expect(labels).toHaveText(["cukor", "zsák"])
    await (await openImages(page)).chooseFile(GIF)
    await page.getByRole("tab", { name: "Tulajdonságok", exact: true }).click()
    const both = [expect.any(Number), expect.any(Number)]
    expect(await save(page, "Mentés és szerkesztés", "POST")).toMatchObject({
      status: 201,
      body: { label_ids: both, author_name: "Őz szakkör" },
    })
    await expect(page).toHaveURL(/\/admin\/posts\/\d+$/)

    // Only a label changes, and the history has the save (POS-H16).
    await page
      .getByRole("button", { name: "„zsák” levétele", exact: true })
      .click()
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { label_ids: [expect.any(Number)], author_name: "Őz szakkör" },
    })
    await expect(labels).toHaveText(["cukor"])

    const entry = await openFirstRevision(page)
    await expect(labels).toHaveText(["cukor", "zsák"])
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { label_ids: both, author_name: "Őz szakkör" },
    })
    await expect(entry).toContainText("Visszaállítás egy korábbi változatra")
  })

  test("require an index image, which can be replaced and brought back", async ({
    page,
  }) => {
    const { title, color } = inputs(page)
    const goOn = "Mentés és szerkesztés"
    await signIn(page)
    await page.goto("/admin/posts/create")
    await title.fill(`E2E piszkozat ${randomUUID().slice(0, 8)}`)
    await color.fill("#1e88e5")

    // Without one the form leads to its tab, and sends nothing.
    const { field, choose, shown, chooseFile } = imageField(page, "Indexkép")
    await page.getByRole("button", { name: goOn, exact: true }).press("Enter")
    await expect(choose).toBeFocused()
    await expect(choose).toHaveAccessibleDescription(/ Kötelező$/)
    // Only the server reads the content, which is not what the name says. It
    // saves no post then, and the form stays as it is.
    await chooseFile({
      name: "kep.png",
      mimeType: "image/png",
      buffer: await readFile(GIF),
    })
    expect((await save(page, goOn, "POST")).status).toBe(422)
    await expect(choose).toHaveAccessibleDescription(
      /A fájl kiterjesztése \(\.png\)/
    )
    await expect(page).toHaveURL(/\/admin\/posts\/create$/)
    await chooseFile(GIF)
    expect(await save(page, goOn, "POST")).toMatchObject({
      status: 201,
      body: { index_image: expect.stringMatching(INDEX_IMAGE) },
    })
    await expect(page).toHaveURL(/\/admin\/posts\/\d+$/)

    await openImages(page)
    await expect(shown).toHaveAttribute("src", INDEX_IMAGE)
    await expect(shown).not.toHaveJSProperty("naturalWidth", 0)
    const first = (await shown.getAttribute("src")) ?? ""
    await expect(
      field.getByRole("button", { name: "Kép eltávolítása" })
    ).toHaveCount(0)
    await chooseFile(GIF)
    expect(await save(page, goOn, "POST")).toMatchObject({
      status: 200,
      body: { index_image: expect.stringMatching(INDEX_IMAGE) },
    })
    await expect(shown).toHaveAttribute("src", INDEX_IMAGE)
    await expect(shown).not.toHaveAttribute("src", first)

    // The first file is still there for a revert.
    await openFirstRevision(page)
    await expect(shown).toHaveAttribute("src", first)
    expect(await save(page, goOn, "PUT")).toMatchObject({
      status: 200,
      body: { index_image: first },
    })
    await page.reload()
    await openImages(page)
    await expect(shown).toHaveAttribute("src", first)
    await expect(shown).not.toHaveJSProperty("naturalWidth", 0)
  })

  test("publish, feature and unpublish a post, which a writer cannot change", async ({
    page,
  }) => {
    const { title, color } = inputs(page)
    const tab = page.getByRole("tab", { name: "Közzététel", exact: true })
    const published = page.getByRole("switch", { name: "Közzétéve" })
    const featured = page.getByRole("switch", { name: "Kiemelt" })
    await signIn(page)
    await page.goto("/admin/posts/create")
    await title.fill(`E2E piszkozat ${randomUUID().slice(0, 8)}`)
    await color.fill("#1e88e5")
    await pick(page, CHOOSE_AUTHOR, "Őz szakkör")
    await (await openImages(page)).chooseFile(GIF)
    const created = await save(page, "Mentés és szerkesztés", "POST")
    expect(created).toMatchObject({
      status: 201,
      body: { published: false, featured: false },
    })
    const { id } = created.body as { readonly id: number }
    await expect(page).toHaveURL(`/admin/posts/${id}`)

    await tab.click()
    await published.click()
    await featured.click()
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { published: true, featured: true },
    })
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    const entry = page
      .getByRole("table", { name: "Tevékenységnapló", exact: true })
      .locator("tbody tr")
      .first()
    await expect(entry).toContainText("Közzététel")

    // The seed creates one account (ADR 0040 §2), so the test plays a writer
    // by what /auth/me answers. The server's own answers to a writer are
    // tested in `tests/requests/admin_posts_write.rs`.
    const me = "**/api/admin/auth/me"
    await page.route(me, async (route) => {
      const response = await route.fetch()
      const json = {
        ...((await response.json()) as object),
        roles: ["writer"],
        is_admin: false,
        permissions: ["edit posts"],
        access: { posts: ["list", "show", "create", "edit", "history"] },
      }
      await route.fulfill({ response, json })
    })
    await page.reload()
    await expect(
      page.getByText(
        "Közzétett bejegyzést csak a »Bejegyzések közzététele« jogosultsággal lehet módosítani."
      )
    ).toBeVisible()
    await expect(title).toBeDisabled()
    await expect(page.getByRole("button", { name: /^Mentés/ })).toHaveCount(0)
    await tab.click()
    for (const input of [published, featured]) {
      await expect(input).toBeChecked()
      await expect(input).toBeDisabled()
    }

    // Back to a draft, so that the local database keeps no such post.
    await page.unroute(me)
    await page.reload()
    await expect(title).toBeEnabled()
    await tab.click()
    await published.click()
    await featured.click()
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { published: false, featured: false },
    })
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await expect(entry).toContainText("Közzététel visszavonása")
  })

  test("show the server's refusals at their inputs and keep the form", async ({
    page,
  }) => {
    const { title, description, date, color } = inputs(page)
    await signIn(page)
    await page.goto("/admin/posts/create")

    // Every input wrong: the server names the first one only.
    await title.fill("a".repeat(256))
    await description.fill("b".repeat(1025))
    await date.fill("2226. 10. 24.")
    await color.fill("kék")
    await (await openImages(page)).chooseFile(GIF)
    const refused = async () => {
      expect((await save(page, "Mentés és vissza", "POST")).status).toBe(422)
    }
    await refused()
    await expect(title).toHaveAccessibleDescription(
      "Legfeljebb 255 karakter lehet."
    )
    await title.fill("E2E piszkozat")
    await refused()
    await expect(description).toHaveAccessibleDescription(
      /Legfeljebb 1024 karakter lehet\.$/
    )
    await description.fill("")
    await refused()
    await expect(date).toHaveAccessibleDescription(
      /Ezt a napot nem lehet menteni\. Adj meg egy 1984 és \d{4} közötti napot!$/
    )
    await date.fill("2026. 10. 24.")
    await refused()
    await expect(color).toHaveAccessibleDescription(
      /A színt #rrggbb formában kell megadni, például #1E88E5\.$/
    )
    await expect(page).toHaveURL(/\/admin\/posts\/create$/)
    await expect(title).toHaveValue("E2E piszkozat")
  })
})
