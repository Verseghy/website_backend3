// @vitest-environment node
/**
 * Holds the screens to `ResourceCreate` and `ResourceEdit`, and to the
 * `ListRows` of a list input. What the two pages do is tested with the first
 * forms, `labels/LabelForm.test.tsx`, and the rows with the site settings,
 * `site-settings/SiteSettingsPage.browser.test.tsx`.
 */
import { readFileSync, readdirSync } from "node:fs"
import { join, resolve } from "node:path"

import { describe, expect, it } from "vitest"

const RESOURCES = resolve(import.meta.dirname)

/** The kit's `Create` or `Edit` in an import (not `type EditProps`). */
const KIT_PAGE_IMPORT =
  /import\s*\{[^}]*(?<![\w.])(?:Create|Edit)(?!\w)[^}]*\}\s*from\s*["']@\/components\/admin(?:\/(?:create|edit))?["']/

/** The kit's rows of a list input in an import (not its props' type). */
const KIT_ROWS_IMPORT =
  /import\s*\{[^}]*(?<!\w)SimpleFormIterator(?!\w)[^}]*\}\s*from\s*["']@\/components\/admin(?:\/simple-form-iterator)?["']/

/**
 * The screens that import what a module of backend3 stands in for.
 *
 * @param pattern - the import.
 * @param standIn - the module that may import it.
 * @returns their paths below `src/resources/`.
 */
function screensWith(pattern: RegExp, standIn: string): string[] {
  const screens = readdirSync(RESOURCES, { recursive: true, encoding: "utf8" })
    .filter((file) => /(?<!\.test)\.tsx$/.test(file))
    .filter((file) => file !== standIn)
  // Guards against a broken walk.
  expect(screens).toContain(join("labels", "LabelForm.tsx"))
  return screens.filter((file) =>
    pattern.test(readFileSync(join(RESOURCES, file), "utf8"))
  )
}

describe("the resource screens", () => {
  it("use ResourceCreate and ResourceEdit, never the kit's Create or Edit", () => {
    expect(screensWith(KIT_PAGE_IMPORT, "ResourceForms.tsx")).toEqual([])
  })

  it("use ListRows, never the kit's SimpleFormIterator", () => {
    expect(screensWith(KIT_ROWS_IMPORT, "ListRows.tsx")).toEqual([])
    // The stand-in itself has the import.
    expect(screensWith(KIT_ROWS_IMPORT, "")).toEqual(["ListRows.tsx"])
  })

  it("recognises an import of the kit's pages, and nothing else", () => {
    for (const bad of [
      'import { Edit, SimpleForm } from "@/components/admin"',
      'import {\n  Create,\n} from "@/components/admin/create"',
    ]) {
      expect(KIT_PAGE_IMPORT.test(bad), bad).toBe(true)
    }
    for (const good of [
      'import { CreateButton, type EditProps } from "@/components/admin"',
      'import { Edit } from "@/resources/ResourceForms"',
    ]) {
      expect(KIT_PAGE_IMPORT.test(good), good).toBe(false)
    }
  })
})
