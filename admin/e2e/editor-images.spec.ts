/**
 * The images that the body editor uploads, in a real browser against
 * backend3 (parity POS-C01, POS-C05, FILE-02; editor.md §5.4, §10.1; ADR 0013
 * §4, ADR 0015 §5): an image chosen with the „Kép” button in a post and one
 * dropped from the disk into a page go into the record's folder of the media
 * library, and the body that names them is stored as the editor sent it; a
 * file that is no image is refused before it is sent, and one that only the
 * server can judge leaves its reason in the text and nothing in the body;
 * an image file that is pasted is not inserted and not sent; and before the
 * first save, when a record has no folder yet, there is nothing to upload
 * with (ADR 0015, "What must be true in code and tests").
 *
 * It needs the seed account. The post and the page are created through the
 * API and deleted for good after the test. That leaves the uploaded files
 * (ADR 0011 §6), so each test removes its record's folder from the E2E
 * server's media root, as `media.spec.ts` does with its own.
 */
import { rm } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Locator, Page, Response } from "@playwright/test"

import { openBody } from "./body-editor.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { noticeWith } from "./sonner-notices.ts"
import { createHiddenPage, purgePages } from "./written-pages.ts"
import { createDraft, purgePosts } from "./written-posts.ts"

/** The E2E server's `uploads/`, below `settings.media.root`. */
const UPLOADS = fileURLToPath(
  new URL("../../target/media/e2e/public/uploads/", import.meta.url)
)

/** What the editor and the server say about a file that is no image. */
const NOT_AN_IMAGE = "Csak JPEG, PNG, GIF vagy WebP kép tölthető fel."

/** The records that the running test has created. */
let written: { resource: "posts" | "pages"; id: number }[] = []

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const records = written
  written = []
  for (const { resource, id } of records) {
    await (resource === "posts" ? purgePosts : purgePages)(page, [id])
    await rm(path.join(UPLOADS, resource, String(id)), {
      recursive: true,
      force: true,
    })
  }
})

/**
 * Chooses a file in the dialog of the „Kép” button.
 *
 * @param page - the test's page.
 * @param file - what the browser's file dialog gives.
 * @returns the dialog.
 */
async function chooseImage(
  page: Page,
  file: string | { name: string; mimeType: string; buffer: Buffer }
): Promise<Locator> {
  const dialog = page.getByRole("dialog", { name: "Kép beszúrása" })
  if (!(await dialog.isVisible())) {
    await page.getByRole("button", { name: "Kép", exact: true }).click()
  }
  const chooser = page.waitForEvent("filechooser")
  await dialog.getByRole("button", { name: "Kép kiválasztása" }).click()
  await (await chooser).setFiles(file)
  return dialog
}

/**
 * Hands a file to the editing surface as a drop or a paste does.
 *
 * @param body - the editing surface.
 * @param type - the event.
 * @param name - the file's name.
 */
async function handOver(
  body: Locator,
  type: "drop" | "paste",
  name: string
): Promise<void> {
  await body.evaluate(
    (element, { type, name }) => {
      const data = new DataTransfer()
      // A 1 × 1 px GIF.
      const bytes = Uint8Array.from(
        atob("R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"),
        (char) => char.charCodeAt(0)
      )
      data.items.add(new File([bytes], name, { type: "image/gif" }))
      const init = { bubbles: true, cancelable: true }
      // At the end of the text, so that the image goes behind its paragraph.
      const text = element.querySelector("p:not(:has(img))") ?? element
      const { right, bottom } = text.getBoundingClientRect()
      element.dispatchEvent(
        type === "paste"
          ? new ClipboardEvent("paste", { ...init, clipboardData: data })
          : new DragEvent("drop", {
              ...init,
              dataTransfer: data,
              clientX: right - 2,
              clientY: bottom - 2,
            })
      )
    },
    { type, name }
  )
}

/**
 * Gives an image of the text the alternative text without which no save takes
 * it.
 *
 * @param page - the test's page.
 * @param image - the image.
 * @param alt - its alternative text.
 */
async function describeImage(
  page: Page,
  image: Locator,
  alt: string
): Promise<void> {
  await image
    .getByRole("button", { name: "Alternatív szöveg", exact: true })
    .click()
  const dialog = page.getByRole("dialog", {
    name: "A kép alternatív szövege",
  })
  await dialog.getByRole("textbox", { name: "Alternatív szöveg" }).fill(alt)
  await dialog.getByRole("button", { name: "Mentés", exact: true }).click()
  await expect(dialog).toBeHidden()
}

/** Whether a response answers an image upload of the editor. */
const isUpload = (response: Response) =>
  new URL(response.url()).pathname.endsWith("/editor-images")

/**
 * Saves the form with „Mentés és szerkesztés”.
 *
 * @param page - the test's page.
 * @param resource - the record's path below the admin API.
 * @returns the body that the save sent, which the server stored as it was.
 */
async function savedBody(page: Page, resource: string): Promise<unknown> {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === `/api/admin/${resource}` &&
      response.request().method() === "PUT"
  )
  await page
    .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
    .click()
  const response = await answer
  expect(response.status()).toBe(200)
  // A drift from what the editor sent would answer `normalized`.
  expect(await response.json()).not.toHaveProperty("normalized")
  const { content } = response.request().postDataJSON() as { content?: unknown }
  const served = await page.request.get(`/api/admin/${resource}/content`)
  expect(await served.json()).toEqual({ content })
  return content
}

/** The stored image of an address, `width` px wide. */
const image = (src: string, alt: string, width: number, height: number) =>
  `<p><img src="${src}" alt="${alt}" width="${width}" height="${height}" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: ${width}px"></p>`

/**
 * Opens the body of a new draft and types a paragraph.
 *
 * @param page - the test's page.
 * @returns the draft's id, the editing surface, and the statuses of the image
 *   uploads that the server has answered since.
 */
async function writeDraft(page: Page) {
  await signIn(page)
  const id = await createDraft(page)
  written.push({ resource: "posts", id })
  const uploads: number[] = []
  page.on("response", (response) => {
    if (isUpload(response)) {
      uploads.push(response.status())
    }
  })
  await page.goto(`/admin/posts/${id}`)
  const body = await openBody(page)
  await body.click()
  await page.keyboard.type("Az udvar:")
  return { id, body, uploads }
}

test("an image chosen with the button is stored with the post and in the media library", async ({
  page,
}) => {
  const { id, body, uploads } = await writeDraft(page)
  // A phone's portrait photo: stored 67 × 41 px, and turned by its
  // orientation, which the browser follows.
  const dialog = await chooseImage(page, imageFixture("jpeg/camera.jpg"))
  await expect(dialog).toBeHidden()
  const shown = body.locator("img")
  const src = `/storage/uploads/posts/${id}/camera.jpg`
  await expect(shown).toHaveAttribute("src", src)
  await expect(shown).toHaveJSProperty("naturalHeight", 67)
  expect(uploads).toEqual([201])

  await describeImage(page, body, "Az iskola udvara")
  expect(await savedBody(page, `posts/${id}`)).toBe(
    `<p>Az udvar:</p>${image(src, "Az iskola udvara", 41, 67)}`
  )

  // The media library has the file under the post's folder, and knows the
  // post that shows it.
  const folder = `uploads/posts/${id}`
  const listed = await page.request.get(`/api/admin/media?path=${folder}`)
  const { data } = (await listed.json()) as { data: { name: string }[] }
  expect(data.map(({ name }) => name)).toEqual(["camera.jpg"])
  const named = await page.request.get(
    `/api/admin/media/references?path=${folder}/camera.jpg`
  )
  expect(await named.json()).toMatchObject({
    data: [{ resource: "posts", id }],
  })
})

test.describe("a file that is not taken", () => {
  test.use({
    expectedHttpErrors: [
      [{ status: 422, path: /^\/api\/admin\/posts\/\d+\/editor-images$/ }],
      { scope: "test" },
    ],
  })

  test("says why, and leaves nothing in the post", async ({ page }) => {
    const { id, body, uploads } = await writeDraft(page)
    // Refused in the dialog, by the type and by the first bytes.
    const svg = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"/>')
    for (const [name, mimeType] of [
      ["rajz.svg", "image/svg+xml"],
      ["rajz.png", "image/png"],
    ]) {
      const dialog = await chooseImage(page, { name, mimeType, buffer: svg })
      await expect(dialog.getByRole("alert")).toHaveText(NOT_AN_IMAGE)
    }
    expect(uploads).toEqual([])

    // A PNG cut off after its header, which only the server finds out. Its
    // reason stands in the text until its button takes it away.
    const cut = Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJ",
      "base64"
    )
    await chooseImage(page, {
      name: "rajz.png",
      mimeType: "image/png",
      buffer: cut,
    })
    await expect(body.getByRole("alert")).toContainText("sérült")
    await body.getByRole("button", { name: "Eltávolítás" }).click()
    await expect(body.getByRole("alert")).toHaveCount(0)
    expect(uploads).toEqual([422])

    // An image file on the clipboard, such as a screenshot, stays out.
    await handOver(body, "paste", "képernyőkép.gif")
    await expect(
      noticeWith(page, "A más programból vagy weboldalról beillesztett képek")
    ).toBeVisible()
    expect(await savedBody(page, `posts/${id}`)).toBe("<p>Az udvar:</p>")
    expect(uploads).toEqual([422])
    const listed = await page.request.get(
      `/api/admin/media?path=uploads/posts/${id}`
    )
    // Not even the folder.
    expect(listed.status()).toBe(404)
  })
})

test("an image dropped from the disk into a page goes into its folder", async ({
  page,
}) => {
  await signIn(page)
  const id = await createHiddenPage(page, "E2E oldalkép")
  written.push({ resource: "pages", id })
  await page.goto(`/admin/pages/${id}`)
  const body = await openBody(page)
  await body.click()
  await page.keyboard.type("Az udvar:")

  // The same name twice: the second gets a number.
  const address = (name: string) => `/storage/uploads/pages/${id}/${name}`
  const first = address("%C5%91szi%20k%C3%A9p.gif")
  const second = address("%C5%91szi%20k%C3%A9p%20%281%29.gif")
  for (const src of [first, second]) {
    const answer = page.waitForResponse(isUpload)
    await handOver(body, "drop", "őszi kép.gif")
    expect((await answer).status()).toBe(201)
    await expect(body.locator(`img[src="${src}"]`)).toHaveJSProperty(
      "naturalWidth",
      1
    )
  }
  // Both were dropped at the end of the text, so the second stands first.
  const images = body.locator("p").filter({ has: page.locator("img") })
  await expect(images).toHaveCount(2)
  await describeImage(page, images.first(), "Ősz")
  await describeImage(page, images.last(), "Tél")
  expect(await savedBody(page, `pages/${id}`)).toBe(
    `<p>Az udvar:</p>${image(second, "Ősz", 1, 1)}${image(first, "Tél", 1, 1)}`
  )

  // The page shows them after a reload.
  await page.reload()
  const reloaded = await openBody(page)
  await expect(reloaded.locator("img")).toHaveCount(2)
  await expect(reloaded.locator("img").first()).toHaveJSProperty(
    "naturalWidth",
    1
  )
})

test("a post or a page that was never saved has nothing to upload an image with", async ({
  page,
}) => {
  await signIn(page)
  for (const resource of ["posts", "pages"]) {
    await page.goto(`/admin/${resource}/create`)
    await page.getByRole("tab", { name: "Tartalom", exact: true }).click()
    // The text of the create page, which has no editor to drop a file into.
    await expect(
      page.getByText("A tartalmat az első mentés után lehet megírni")
    ).toBeVisible()
    await expect(
      page.getByRole("textbox", { name: "Tartalom", exact: true })
    ).toHaveCount(0)
    await expect(
      page.getByRole("button", { name: "Kép", exact: true })
    ).toHaveCount(0)
  }
})
