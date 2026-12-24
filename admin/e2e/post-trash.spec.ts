/**
 * The post trash in a real browser against backend3 (parity POS-H01, POS-H10,
 * NEW-05, SHR-15; ADR 0011 §3, §6, §8, ADR 0018 §1.2): a published post
 * deleted from the list and from its page, brought back, and deleted for good
 * together with its images; a restore that the post's trashed author is in
 * the way of, which names the author; and a writer, whom the writer lock
 * offers neither „Törlés” nor „Visszaállítás” for a published post, alone or
 * among selected rows, and no permanent delete. What every resource's trash
 * shares is tested with the labels (`label-trash.spec.ts`).
 *
 * It needs the seed account, an admin, and writes posts (`written-posts.ts`)
 * and authors (`written-authors.ts`) of its own, which it deletes for good
 * after each test.
 */
import { readFile } from "node:fs/promises"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { closeShownNotice, notices } from "./sonner-notices.ts"
import { purgeAuthors, writtenAuthorName } from "./written-authors.ts"
import { purgePosts, writtenPostTitle } from "./written-posts.ts"

/** A written post, as its last save answered it. */
interface Post {
  readonly id: number
  readonly title: string
  /** The address of its index image, which every save sends. */
  readonly index_image: string
  /** The version that its last save answered (ADR 0064). */
  readonly version: string
}

/** A file of a multipart upload, as Playwright takes it. */
interface UploadFile {
  readonly name: string
  readonly mimeType: string
  readonly buffer: Buffer
}

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/** The ids of the posts and the authors that the running test has created. */
let written: { posts: number[]; authors: number[] } = { posts: [], authors: [] }

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const { posts, authors } = written
  written = { posts: [], authors: [] }
  // The posts first: an author that a post has cannot go for good.
  await purgePosts(page, posts)
  await purgeAuthors(page, authors)
})

/**
 * Sends a request of the admin API with the page's session.
 *
 * @param page - the signed-in page.
 * @param method - the HTTP method.
 * @param path - the path below `/api/admin`.
 * @param body - the JSON body, the parts of an upload, or nothing for a
 *   step that reads no body.
 * @returns the answer's JSON, or `null` for an answer without a body.
 */
async function send(
  page: Page,
  method: "POST" | "PUT" | "DELETE",
  path: string,
  body:
    | { readonly data: object }
    | { readonly multipart: { fields: string; file: UploadFile } }
    | Record<string, never> = {}
) {
  const response = await page.request.fetch(`/api/admin${path}`, {
    method,
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    ...body,
  })
  expect(response.ok(), `${method} ${path}: ${response.status()}`).toBe(true)
  return response.status() === 204 ? null : response.json()
}

/**
 * Creates an author through the API.
 *
 * @param page - the signed-in page.
 * @returns the author's id and name.
 */
async function createAuthor(page: Page): Promise<{ id: number; name: string }> {
  const name = writtenAuthorName()
  const data = { name, description: null }
  const { id } = await send(page, "POST", "/authors", { data })
  written.authors.push(id)
  return { id, name }
}

/** The fields of a post with a title and an author. */
const fieldsOf = (
  title: string,
  author_id: number | null,
  published: boolean
) => ({
  title,
  description: null,
  date: "2026-12-01",
  label_ids: [],
  author_id,
  color: "#8E24AA",
  featured: false,
  published,
})

/**
 * Creates a draft with its index image, and publishes it if asked to.
 *
 * @param page - the signed-in page.
 * @param title - its title, of `writtenPostTitle`.
 * @param authorId - its author, which a published post needs.
 * @param published - whether to publish it.
 * @returns the post.
 */
async function createPost(
  page: Page,
  title: string,
  authorId: number | null,
  published = false
): Promise<Post> {
  const buffer = await readFile(imageFixture("gif/still.gif"))
  const file = { name: "kep.gif", mimeType: "image/gif", buffer }
  // A new post brings its index image with it (POS-H13).
  const fields = JSON.stringify(fieldsOf(title, authorId, false))
  const draft = (await send(page, "POST", "/posts", {
    multipart: { fields, file },
  })) as Post
  written.posts.push(draft.id)
  if (!published) {
    return draft
  }
  const data = {
    ...fieldsOf(title, authorId, true),
    index_image: draft.index_image,
    images: [],
    version: draft.version,
  }
  return (await send(page, "PUT", `/posts/${draft.id}`, { data })) as Post
}

/**
 * A post's row of the list on screen.
 *
 * @param page - the test's page.
 * @param title - the post's title.
 * @returns the row.
 */
const rowOf = (page: Page, title: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: title, exact: true }) })

/**
 * Opens the list of the live posts, searched for a term.
 *
 * @param page - the test's page.
 * @param q - the term: a written post's title, or the start of several.
 */
async function openList(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/posts?filter=${filter}`)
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

test("an admin deletes a published post, brings it back and deletes it for good, with its image", async ({
  page,
}) => {
  await signIn(page)
  const author = await createAuthor(page)
  const title = writtenPostTitle()
  const { id, index_image } = await createPost(page, title, author.id, true)
  const imageStatus = async () => (await page.request.get(index_image)).status()

  // From the list, and back from the trash, which keeps its image.
  const row = rowOf(page, title)
  await openList(page, title)
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${title}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText("Közzétéve")
  await expect(row.getByRole("link")).toHaveCount(0)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(page.getByText(`Visszaállítva: „${title}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  expect(await imageStatus()).toBe(200)

  // From its page, which leads back to the list, still searched.
  await row.getByRole("link", { name: title, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/posts/${id}/show$`))
  // The list's rows have „Törlés” too, until the post's page replaces them.
  await expect(page.getByRole("heading", { name: title })).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page).toHaveURL(/\/admin\/posts(\?.*)?$/)
  await expect(row).toHaveCount(0)

  // For good, with the image (POS-H10, SHR-15).
  await button(page, "Lomtár").click()
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Végleges törlés" })
    .click()
  await expect(page.getByText(`Véglegesen törölve: „${title}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
  await expect.poll(imageStatus).toBe(404)
})

test.describe("a post whose author is in the trash", () => {
  test.use({
    expectedHttpErrors: [
      [{ status: 409, path: /^\/api\/admin\/posts\/\d+\/restore$/ }],
      { scope: "test" },
    ],
  })

  test("is not restored, and the notice names the author", async ({ page }) => {
    await signIn(page)
    const author = await createAuthor(page)
    const title = writtenPostTitle()
    const { id } = await createPost(page, title, author.id)
    // Its only post is in the trash, so the author may go too.
    await send(page, "DELETE", `/posts/${id}`)
    await send(page, "DELETE", `/authors/${author.id}`)

    await openList(page, title)
    await button(page, "Lomtár").click()
    const row = rowOf(page, title)
    await row.getByRole("button", { name: "Visszaállítás" }).click()
    const notice = notices(page)
    await expect(notice).toHaveText(
      `A bejegyzés nem állítható vissza, mert a szerzője, „${author.name}”, a lomtárban van. Előbb a szerzőt állítsd vissza!`
    )
    await closeShownNotice(notice)
    await expect(row).toBeVisible()

    // Once the author is back, so is the post.
    await send(page, "POST", `/authors/${author.id}/restore`)
    await row.getByRole("button", { name: "Visszaállítás" }).click()
    await expect(page.getByText(`Visszaállítva: „${title}”.`)).toBeVisible()
    await expect(row).toHaveCount(0)
  })
})

test("a writer deletes and restores a draft, and is offered neither for a published post", async ({
  page,
}) => {
  // The E2E database has no second account (ADR 0040), so the admin UI is
  // told that this one is a writer. What the server refuses a writer is in
  // `tests/requests/admin_posts_trash.rs`.
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const writer = ["edit posts", "edit labels", "edit authors", "manage media"]
    const posts = (me.access.posts as string[]).filter(
      (action) => action !== "publish" && action !== "purge"
    )
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: ["writer"],
        permissions: writer,
        is_admin: false,
        access: { ...me.access, posts, trash: [] },
      },
    })
  })
  await signIn(page)
  const author = await createAuthor(page)
  const start = writtenPostTitle()
  const draft = `${start} piszkozat`
  const published = `${start} közzétett`
  await createPost(page, draft, null)
  const { id } = await createPost(page, published, author.id, true)

  // The writer lock (ADR 0018 §1.2): no „Törlés” on the published post, and
  // none for a selection that holds it.
  await openList(page, start)
  const publishedRow = rowOf(page, published)
  await expect(rowOf(page, draft).getByRole("button")).toHaveText(["Törlés"])
  await expect(publishedRow.getByRole("button")).toHaveCount(0)
  const toolbar = page.locator('[data-slot="card"]')
  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  await expect(toolbar.filter({ hasText: "2 elem kijelölve" })).toBeVisible()
  await expect(
    toolbar.getByRole("button", { name: "Törlés", exact: true })
  ).toHaveCount(0)
  await publishedRow.getByRole("checkbox", { name: "Sor kijelölése" }).click()
  await toolbar
    .filter({ hasText: "1 elem kijelölve" })
    .getByRole("button", { name: "Törlés", exact: true })
    .click()
  await confirmDelete(page)
  await expect(rowOf(page, draft)).toHaveCount(0)

  // In the trash, the published post has no „Visszaállítás” either.
  await send(page, "DELETE", `/posts/${id}`)
  await button(page, "Lomtár").click()
  await expect(publishedRow).toBeVisible()
  await expect(publishedRow.getByRole("button")).toHaveCount(0)
  await rowOf(page, draft)
    .getByRole("button", { name: "Visszaállítás" })
    .click()
  await expect(page.getByText(`Visszaállítva: „${draft}”.`)).toBeVisible()
  await expect(rowOf(page, draft)).toHaveCount(0)
})
