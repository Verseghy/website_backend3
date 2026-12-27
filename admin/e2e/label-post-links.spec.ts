/**
 * A label's posts across its trash in a real browser against backend3
 * (parity LBL-04; ADR 0011 §3, §6): the question of the label's „Törlés”, in
 * the list and on the edit page, says how many live posts use it, and that of
 * several selected labels how many use at least one of them, each post once;
 * the posts keep the label while it is in the trash and after its restore,
 * and lose it only with its permanent delete.
 *
 * It needs the seed account, an admin, and writes labels
 * (`written-labels.ts`) and posts (`written-posts.ts`) of its own, which it
 * deletes for good after each test. Which answers the server gives to whom is
 * in `tests/requests/admin_labels_usage.rs`.
 */
import { randomUUID } from "node:crypto"
import { readFile } from "node:fs/promises"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { closeNotice } from "./sonner-notices.ts"
import { writtenLabelName } from "./written-labels.ts"
import { purgePosts, writtenPostTitle } from "./written-posts.ts"

/** The ids of the label and the posts that the running test has created. */
let written: { labels: number[]; posts: number[] } = { labels: [], posts: [] }

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const { labels, posts } = written
  written = { labels: [], posts: [] }
  await purgePosts(page, posts)
  // A write with the session cookie needs the admin's origin (ADR 0044).
  const headers = { Origin: new URL(page.url()).origin }
  for (const id of labels) {
    const label = `/api/admin/labels/${id}`
    // `404` for a label that the test itself moved or purged already.
    const deleted = await page.request.delete(label, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${label}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
})

/** A file of a multipart upload, as Playwright takes it. */
interface UploadFile {
  readonly name: string
  readonly mimeType: string
  readonly buffer: Buffer
}

/**
 * Sends a write of the admin API with the page's session.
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
  method: "POST" | "DELETE",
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
 * Creates a label through the API.
 *
 * @param page - the signed-in page.
 * @param rest - what follows Ω in the name, unique by default.
 * @returns the label's id and unique name.
 */
async function createLabel(
  page: Page,
  rest = `${randomUUID().slice(0, 8)} bejegyzések`
): Promise<{ id: number; name: string }> {
  const name = writtenLabelName(rest)
  const data = { name, color: "#8E24AA" }
  const { id } = await send(page, "POST", "/labels", { data })
  written.labels.push(id)
  return { id, name }
}

/**
 * Creates a draft with the labels and its index image (POS-H13).
 *
 * @param page - the signed-in page.
 * @param labelIds - the labels.
 * @returns the post's id.
 */
async function createPost(page: Page, ...labelIds: number[]): Promise<number> {
  const buffer = await readFile(imageFixture("gif/still.gif"))
  const file = { name: "kep.gif", mimeType: "image/gif", buffer }
  const fields = JSON.stringify({
    title: writtenPostTitle(),
    description: null,
    date: "2026-12-01",
    label_ids: labelIds,
    author_id: null,
    color: "#8E24AA",
    featured: false,
    published: false,
  })
  const { id } = await send(page, "POST", "/posts", {
    multipart: { fields, file },
  })
  written.posts.push(id)
  return id
}

/**
 * The label ids that a live post's record answers.
 *
 * @param page - the signed-in page.
 * @param id - the post.
 * @returns its labels' ids.
 */
async function labelIdsOf(page: Page, id: number): Promise<number[]> {
  const response = await page.request.get(`/api/admin/posts/${id}`)
  expect(response.ok(), `GET /posts/${id}: ${response.status()}`).toBe(true)
  return (await response.json()).label_ids
}

/**
 * What the question says of `count` live posts.
 *
 * @param count - how many there are.
 * @returns the warning.
 */
const livePosts = (count: number) =>
  `Ezt a címkét ${count} élő bejegyzés használja.`

test("the delete warns with the live posts, which keep the label until it is deleted for good", async ({
  page,
}) => {
  await signIn(page)
  const label = await createLabel(page)
  const live = await createPost(page, label.id)
  // A post in the trash keeps the label but does not count.
  const trashed = await createPost(page, label.id)
  await send(page, "DELETE", `/posts/${trashed}`)

  // The row's „Törlés” asks with the number.
  const filter = encodeURIComponent(JSON.stringify({ q: label.name }))
  await page.goto(`/admin/labels?filter=${filter}`)
  const row = page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: label.name, exact: true }) })
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog.getByRole("status")).toHaveText(livePosts(1))
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await closeNotice(page, `A lomtárba került: „${label.name}”.`)
  await expect(row).toHaveCount(0)

  // In the trash, the label stays on its post.
  expect(await labelIdsOf(page, live)).toEqual([label.id])

  // Restored, it is there as before. The post that comes back from the
  // trash counts again: the edit page's question reads the number anew.
  await send(page, "POST", `/labels/${label.id}/restore`)
  expect(await labelIdsOf(page, live)).toEqual([label.id])
  await send(page, "POST", `/posts/${trashed}/restore`)
  await page.goto(`/admin/labels/${label.id}`)
  await page.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(dialog.getByRole("status")).toHaveText(livePosts(2))
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(page).toHaveURL(/\/admin\/labels(\?.*)?$/)

  // Deleted for good, the label leaves both posts.
  await send(page, "POST", `/labels/${label.id}/purge`)
  expect(await labelIdsOf(page, live)).toEqual([])
  expect(await labelIdsOf(page, trashed)).toEqual([])
})

test("the delete of several selected labels warns with the live posts that use any of them, each once", async ({
  page,
}) => {
  await signIn(page)
  const start = randomUUID().slice(0, 8)
  const first = await createLabel(page, `${start} első`)
  const second = await createLabel(page, `${start} második`)
  // One post carries both labels, another only the second, and one in the
  // trash the first: 2 live posts, not 3.
  const both = await createPost(page, first.id, second.id)
  const one = await createPost(page, second.id)
  const trashed = await createPost(page, first.id)
  await send(page, "DELETE", `/posts/${trashed}`)

  const filter = encodeURIComponent(
    JSON.stringify({ q: writtenLabelName(start) })
  )
  await page.goto(`/admin/labels?filter=${filter}`)
  for (const { name } of [first, second]) {
    await expect(page.getByRole("cell", { name, exact: true })).toBeVisible()
  }
  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  const toolbar = page
    .locator('[data-slot="card"]')
    .filter({ hasText: "elem kijelölve" })
  await expect(toolbar).toContainText("2 elem kijelölve")
  await toolbar.getByRole("button", { name: "Törlés", exact: true }).click()
  const dialog = page.getByRole("dialog")
  await expect(
    dialog.getByRole("heading", { name: "Törlöd a kijelölt elemeket (2)?" })
  ).toBeVisible()
  await expect(dialog.getByRole("status")).toHaveText(
    "A kijelölt címkéket 2 élő bejegyzés használja."
  )
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await closeNotice(page, "2 elem a lomtárba került.")

  // In the trash, both labels stay on their posts.
  expect(await labelIdsOf(page, both)).toEqual(
    [first.id, second.id].sort((a, b) => a - b)
  )
  expect(await labelIdsOf(page, one)).toEqual([second.id])
})
