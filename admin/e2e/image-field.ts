/**
 * The image field of a form (`src/resources/ImageInput.tsx`) in the E2E tests,
 * and what its uploads need on the disk.
 */
import { mkdir } from "node:fs/promises"
import { fileURLToPath } from "node:url"

import type { FileChooser, Page } from "@playwright/test"

import { expect } from "./fixtures.ts"

/** The media root of `config/e2e.yaml`. */
const MEDIA_ROOT = fileURLToPath(
  new URL("../../target/media/e2e/public/", import.meta.url)
)

/**
 * Creates the media root, for a `beforeAll`. An upload fails without it, and a
 * fresh checkout, such as the CI job's, has none.
 */
export async function createMediaRoot(): Promise<void> {
  await mkdir(MEDIA_ROOT, { recursive: true })
}

/**
 * A file of the image corpus.
 *
 * @param name - its path below `tests/fixtures/images/`.
 * @returns its path on the disk.
 */
export function imageFixture(name: string): string {
  return fileURLToPath(
    new URL(`../../tests/fixtures/images/${name}`, import.meta.url)
  )
}

/**
 * The form's image field.
 *
 * @param page - the test's page.
 * @param name - the field's label.
 * @returns the field, its choose button, the saved image, and `chooseFile`,
 *   which chooses a file through the button, as an editor does.
 */
export function imageField(page: Page, name: string) {
  const field = page.getByRole("group", { name, exact: true })
  const choose = field.getByRole("button", { name: /^Kép (kiv|cser)/ })
  const shown = field.getByRole("img", { name: "A jelenlegi kép" })
  const chosen = field.getByRole("img", { name: "A kiválasztott kép" })
  const chooseFile = async (
    file: Parameters<FileChooser["setFiles"]>[0]
  ): Promise<void> => {
    const dialog = page.waitForEvent("filechooser")
    await choose.click()
    await (await dialog).setFiles(file)
    await expect(chosen).toBeVisible()
    // The preview is a `blob:` address, which the CSP allows.
    await expect(chosen).not.toHaveJSProperty("naturalWidth", 0)
  }
  return { field, choose, shown, chooseFile }
}
