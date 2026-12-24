/**
 * The media library in the body editor, in a real browser against backend3
 * (parity POS-C04, FILE-02; editor.md §5.4; ADR 0015 §5): the link form's
 * „Választás a médiatárból” links a PDF, worked from the keyboard alone, and
 * the „Kép” button's „Médiatár” tab inserts an image without another upload.
 * Both files have names that an address must encode, so the test also shows
 * that the server stores the addresses as the editor sent them and that they
 * open the right files.
 *
 * Files that are renamed afterwards keep their old addresses in the body,
 * since release 1 rewrites no link (ADR 0015 §5): the rename names the post
 * first, and the editor then picks the renamed file for the same link.
 *
 * It needs the seed account. The posts are deleted for good after the tests,
 * and so is each test's own folder below the E2E server's `uploads/`.
 */
import { randomUUID } from "node:crypto"
import { copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Page } from "@playwright/test"

import {
  describeImage,
  openBody,
  savedBody,
  storedImage,
} from "./body-editor.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { createDraft, purgePosts } from "./written-posts.ts"

/** The E2E server's `uploads/`, below `settings.media.root`. */
const UPLOADS = fileURLToPath(
  new URL("../../target/media/e2e/public/uploads/", import.meta.url)
)

/** The library's files, with names of which an address encodes a part. */
const PDF = "Meghívó #1 (50%+).pdf"
const IMAGE = "őszi kép #2.jpg"

/** The test's folder, whose name no other test or run uses. */
let folder: string

/** The addresses of its two files, as the server spells them. */
let pdf: string
let image: string

/** The ids of the posts that the running test has written. */
let written: number[] = []

test.beforeAll(createMediaRoot)

test.beforeEach(async () => {
  folder = `könyvtár-${randomUUID()}`
  await mkdir(path.join(UPLOADS, folder), { recursive: true })
  await writeFile(path.join(UPLOADS, folder, PDF), "invented")
  await copyFile(
    imageFixture("jpeg/camera.jpg"),
    path.join(UPLOADS, folder, IMAGE)
  )
  const base = `/storage/uploads/${encodeURIComponent(folder)}`
  pdf = `${base}/Megh%C3%ADv%C3%B3%20%231%20%2850%25%2B%29.pdf`
  image = `${base}/%C5%91szi%20k%C3%A9p%20%232.jpg`
})

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgePosts(page, ids)
  await rm(path.join(UPLOADS, folder), { recursive: true })
})

/** A link as the editor stores it. */
const link = (href: string, text: string) =>
  `<a href="${href}" target="_blank" rel="noopener noreferrer">${text}</a>`

/**
 * The parts of the link form and of the library that it opens.
 *
 * @param page - the test's page.
 * @returns the form's controls and the library's dialog.
 */
function linkForm(page: Page) {
  const form = page.getByRole("dialog", { name: "Hivatkozás", exact: true })
  const named = { name: "Választás a médiatárból", exact: true }
  return {
    form,
    address: form.getByRole("textbox", { name: "Cím", exact: true }),
    browse: form.getByRole("button", named),
    set: form.getByRole("button", { name: "Hivatkozás beállítása" }),
    library: page.getByRole("dialog", named),
  }
}

/**
 * Opens the body of a new draft.
 *
 * @param page - the test's page.
 * @returns the draft's id and the editing surface.
 */
async function openDraft(page: Page) {
  await signIn(page)
  const id = await createDraft(page)
  written.push(id)
  await page.goto(`/admin/posts/${id}`)
  return { id, body: await openBody(page) }
}

test("a PDF is linked from the keyboard, and an image of the library is inserted without an upload", async ({
  page,
}) => {
  // Every step waits for a dialog, a folder or a save: close to the 30-second
  // default on a slow machine.
  test.slow()
  const { id, body } = await openDraft(page)
  const uploads: string[] = []
  page.on("request", (request) => {
    if (request.url().endsWith("/editor-images")) {
      uploads.push(request.url())
    }
  })
  await body.click()
  await page.keyboard.type("Itt a meghívó")

  // The link, from the keyboard alone.
  await page.keyboard.press("Control+Shift+ArrowLeft")
  await page
    .getByRole("button", { name: "Hivatkozás", exact: true })
    .press("Enter")
  const { form, address, browse, set, library } = linkForm(page)
  await expect(address).toBeFocused()
  await page.keyboard.press("Tab")
  await expect(browse).toBeFocused()
  await page.keyboard.press("Enter")
  await expect(library).toBeVisible()
  await expect(library.locator(":focus")).toHaveCount(1)
  // Escape closes the library alone.
  await page.keyboard.press("Escape")
  await expect(library).toBeHidden()
  await expect(form).toBeVisible()
  await expect(browse).toBeFocused()

  await page.keyboard.press("Enter")
  await library.getByRole("button", { name: folder }).press("Enter")
  const file = library.getByRole("button", { name: PDF })
  await expect(file).toBeVisible()
  // The folder's button is gone, and Base UI puts the focus into the dialog
  // once more in the next frame: sooner than anybody picks a file, but not
  // sooner than this test.
  await page.evaluate(() => new Promise(requestAnimationFrame))
  await file.press("Enter")
  // Without a pause: the focus is back before the library has faded out.
  await page.keyboard.press("Tab")
  await expect(set).toBeFocused()
  await expect(address).toHaveValue(pdf)
  await page.keyboard.press("Enter")
  await expect(form).toBeHidden()

  // The image, at its natural size and after the text.
  await body.press("End")
  await page.getByRole("button", { name: "Kép", exact: true }).click()
  const dialog = page.getByRole("dialog", { name: "Kép beszúrása" })
  await dialog.getByRole("tab", { name: "Médiatár" }).click()
  await dialog.getByRole("button", { name: folder }).click()
  await dialog.getByRole("button", { name: IMAGE }).click()
  await expect(dialog).toBeHidden()
  await expect(body.locator("img")).toHaveJSProperty("naturalHeight", 67)
  await describeImage(page, body, "Az iskola udvara")
  expect(await savedBody(page, `posts/${id}`)).toBe(
    `<p>Itt a ${link(pdf, "meghívó")}</p>${storedImage(image, "Az iskola udvara", 41, 67)}`
  )
  expect(uploads).toEqual([])
  for (const [src, file] of [
    [pdf, PDF],
    [image, IMAGE],
  ]) {
    const opened = await page.request.get(src)
    expect(opened.status(), src).toBe(200)
    expect(await opened.body()).toEqual(
      await readFile(path.join(UPLOADS, folder, file))
    )
  }
})

test("a renamed file keeps its old address in the body until it is picked again", async ({
  page,
}) => {
  // Four page loads, two saves and a rename: close to the 30-second default on
  // a slow machine.
  test.slow()
  const { id, body } = await openDraft(page)
  const { form, address, browse, set, library } = linkForm(page)
  /** Links the selection, or the link at the cursor, to a file. */
  const linkTo = async (name: string) => {
    await browse.click()
    await library.getByRole("button", { name: folder }).click()
    await library.getByRole("button", { name }).click()
    await set.click()
    await expect(form).toBeHidden()
  }
  const linkButton = page.getByRole("button", {
    name: "Hivatkozás",
    exact: true,
  })
  await body.click()
  await linkButton.click()
  await linkTo(PDF)
  // Nothing was selected, so the link has the file's name.
  const before = `<p>${link(pdf, PDF)}</p>`
  expect(await savedBody(page, `posts/${id}`)).toBe(before)

  // The rename says how many places name the file, and leaves the post alone.
  await page.goto(`/admin/media?path=uploads/${encodeURIComponent(folder)}`)
  await page.getByRole("button", { name: `Átnevezés: ${PDF}` }).click()
  const rename = page.getByRole("dialog")
  await expect(rename).toContainText("Ez a fájl 1 helyen szerepel.")
  await rename
    .getByRole("textbox", { name: "Az új név" })
    .fill("Meghívó 2026.pdf")
  await rename.getByRole("button", { name: "Átnevezés így is" }).click()
  await expect(page.getByText("Az átnevezés megtörtént.")).toBeVisible()
  const stored = await page.request.get(`/api/admin/posts/${id}/content`)
  expect(await stored.json()).toEqual({ content: before })

  await page.goto(`/admin/posts/${id}`)
  await openBody(page)
  await body.getByText(PDF).click()
  await linkButton.click()
  await expect(address).toHaveValue(pdf)
  await linkTo("Meghívó 2026.pdf")
  const renamed = `/storage/uploads/${encodeURIComponent(folder)}/Megh%C3%ADv%C3%B3%202026.pdf`
  expect(await savedBody(page, `posts/${id}`)).toBe(
    `<p>${link(renamed, PDF)}</p>`
  )
})
