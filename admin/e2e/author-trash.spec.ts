/**
 * The author trash in a real browser against backend3 (parity AUT-04, NEW-05,
 * SHR-15; ADR 0011 §3, §6, §8): an author deleted from its edit page and from
 * the list, brought back, and deleted for good together with its image; one
 * that a post has, which is refused by name, alone and among others, whose
 * delete is undone; and an editor, who is offered no permanent delete. What every resource's trash
 * shares is tested with the labels (`label-trash.spec.ts`).
 *
 * It needs the seed account, an admin, and writes authors of its own
 * (`written-authors.ts`) and a draft (`written-posts.ts`), which it deletes for
 * good after each test, the draft first; its title holds none of the terms
 * that `posts.spec.ts` searches for.
 */
import { readFile } from "node:fs/promises"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { purgeAuthors, writtenAuthorName } from "./written-authors.ts"
import { purgePosts } from "./written-posts.ts"

/** A written author. */
interface Author {
  readonly id: number
  readonly name: string
  /** The version that its create answered, which its next save states (ADR 0064). */
  readonly version: string
}

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/** The ids of the authors that the running test has created. */
let written: number[] = []

/** What the test needs of a written draft. */
interface Draft {
  readonly id: number
  /** The address of its index image, which every save sends. */
  readonly index_image: string
  /** The version that its create answered, which its next save states (ADR 0064). */
  readonly version: string
}

/** The ids of the drafts that the running test has created. */
let writtenPosts: number[] = []

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const [ids, posts] = [written, writtenPosts]
  written = []
  writtenPosts = []
  // The drafts first: an author that a post has cannot go for good.
  await purgePosts(page, posts)
  await purgeAuthors(page, ids)
})

/**
 * Sends a write of the admin API with the page's session.
 *
 * @param page - the signed-in page.
 * @param method - the HTTP method.
 * @param path - the path below `/api/admin`.
 * @param body - the JSON body, or the parts of an upload.
 * @returns the answer's JSON.
 */
async function write(
  page: Page,
  method: "POST" | "PUT",
  path: string,
  body:
    | { readonly data: object }
    | { readonly multipart: { fields?: string; file: UploadFile } }
) {
  const response = await page.request.fetch(`/api/admin${path}`, {
    method,
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    ...body,
  })
  expect(response.ok(), `${method} ${path}: ${response.status()}`).toBe(true)
  return response.json()
}

/** A file of a multipart upload, as Playwright takes it. */
interface UploadFile {
  readonly name: string
  readonly mimeType: string
  readonly buffer: Buffer
}

/**
 * A small image to upload.
 *
 * @returns the file.
 */
async function gif(): Promise<UploadFile> {
  const buffer = await readFile(imageFixture("gif/still.gif"))
  return { name: "kep.gif", mimeType: "image/gif", buffer }
}

/**
 * Creates an author through the API.
 *
 * @param page - the signed-in page.
 * @param name - its name, of `writtenAuthorName`.
 * @returns the author.
 */
async function createAuthor(page: Page, name: string): Promise<Author> {
  const data = { name, description: null }
  const { id, version } = await write(page, "POST", "/authors", { data })
  written.push(id)
  return { id, name, version }
}

/**
 * Saves the draft that a test has written without its author.
 *
 * @param page - the signed-in page.
 * @param draft - the draft.
 */
async function takeAuthorOff(
  page: Page,
  { id, index_image, version }: Draft
): Promise<void> {
  await write(page, "PUT", `/posts/${id}`, {
    data: {
      ...draftOf("E2E lomtárteszt", null),
      index_image,
      images: [],
      version,
    },
  })
}

/** The fields of a draft with a title and an author. */
const draftOf = (title: string, author_id: number | null) => ({
  title,
  description: null,
  date: "2026-12-01",
  label_ids: [],
  author_id,
  color: "#8E24AA",
  featured: false,
  published: false,
})

/**
 * An author's row of the list on screen.
 *
 * @param page - the test's page.
 * @param name - the author's name.
 * @returns the row.
 */
const rowOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name, exact: true }) })

/**
 * Opens the list of the live authors, searched for a term.
 *
 * @param page - the test's page.
 * @param q - the term: a written author's name, or the start of several.
 */
async function openList(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/authors?filter=${filter}`)
}

/**
 * Answers the open question of „Törlés” with yes.
 *
 * @param page - the test's page.
 */
async function confirmDelete(page: Page): Promise<void> {
  const dialog = page.getByRole("dialog")
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(dialog).toHaveCount(0)
}

test("an admin deletes an author, brings it back twice and deletes it for good, with its image", async ({
  page,
}) => {
  await signIn(page)
  const { id, name, version } = await createAuthor(page, writtenAuthorName())
  // An upload states the version that it is based on first (ADR 0064).
  const { image } = await write(page, "POST", `/authors/${id}/image`, {
    multipart: { fields: JSON.stringify({ version }), file: await gif() },
  })
  const imageStatus = async () => (await page.request.get(image)).status()

  // From the edit page, and back with the notice's „Visszavonás”. The delete
  // leads to the list, which is still searched, as it was before.
  const row = rowOf(page, name)
  await openList(page, name)
  await row.getByRole("cell", { name, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/authors/${id}$`))
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${name}”.`)).toBeVisible()
  await button(page, "Visszavonás").click()
  await expect(page.getByText(`Visszaállítva: „${name}”.`)).toBeVisible()

  // From the list, and back from the trash, which keeps the image.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row.getByRole("img")).toHaveAttribute("src", image)
  expect(await imageStatus()).toBe(200)

  // For good.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await button(page, "Lomtár").click()
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Végleges törlés" })
    .click()
  await expect(page.getByText(`Véglegesen törölve: „${name}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
  await expect.poll(imageStatus).toBe(404)
})

test.describe("an author with a post", () => {
  test.use({
    expectedHttpErrors: [
      [{ status: 409, path: /^\/api\/admin\/authors\/\d+$/ }],
      { scope: "test" },
    ],
  })

  test("is refused with the post's title, alone and among others", async ({
    page,
  }) => {
    await signIn(page)
    const start = writtenAuthorName()
    const busy = await createAuthor(page, `${start} a`)
    const free = await createAuthor(page, `${start} b`)
    const title = `E2E lomtárteszt ${start.slice(-8)}`
    // A new post brings its index image with it (POS-H13).
    const fields = JSON.stringify(draftOf(title, busy.id))
    const draft = (await write(page, "POST", "/posts", {
      multipart: { fields, file: await gif() },
    })) as Draft
    writtenPosts.push(draft.id)
    const reason = `A szerző nem törölhető, mert 1 bejegyzésnél szerepel. Előbb adj meg ott másik szerzőt! Bejegyzések: „${title}”`

    await openList(page, start)
    await rowOf(page, busy.name)
      .getByRole("button", { name: "Törlés", exact: true })
      .click()
    await confirmDelete(page)
    const notice = page.locator("[data-sonner-toast]")
    await expect(notice).toHaveText(reason)
    await notice.getByRole("button", { name: "Bezárás" }).click()
    await expect(notice).toHaveCount(0)

    await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
    await page
      .locator('[data-slot="card"]')
      .filter({ hasText: "2 elem kijelölve" })
      .getByRole("button", { name: "Törlés", exact: true })
      .click()
    await confirmDelete(page)
    await expect(notice.getByRole("listitem")).toHaveText([
      `Szerző: ${busy.name} – ${reason}`,
    ])
    await expect(rowOf(page, free.name)).toHaveCount(0)
    await expect(rowOf(page, busy.name)).toBeVisible()
    // „Visszavonás” brings back the one that moved.
    await notice.getByRole("button", { name: "Visszavonás" }).click()
    await expect(page.getByText(`Visszaállítva: „${free.name}”.`)).toBeVisible()
    await expect(rowOf(page, free.name)).toBeVisible()

    // Once the post has no author, it goes.
    await takeAuthorOff(page, draft)
    await openList(page, start)
    await rowOf(page, busy.name)
      .getByRole("button", { name: "Törlés", exact: true })
      .click()
    await confirmDelete(page)
    await expect(rowOf(page, busy.name)).toHaveCount(0)
  })
})

test("an editor deletes and restores an author, and is offered no permanent delete", async ({
  page,
}) => {
  // The E2E database has no second account (ADR 0040), so the admin UI is
  // told that this one is a writer. What the server refuses a writer is in
  // `tests/requests/admin_authors_trash.rs`.
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const authors = (me.access.authors as string[]).filter(
      (action) => action !== "purge"
    )
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: ["writer"],
        is_admin: false,
        access: { ...me.access, authors, trash: [] },
      },
    })
  })
  await signIn(page)
  const { name } = await createAuthor(page, writtenAuthorName())
  const row = rowOf(page, name)
  await openList(page, name)
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await button(page, "Lomtár").click()
  await expect(row.getByRole("button")).toHaveText(["Visszaállítás"])
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toBeVisible()
})
