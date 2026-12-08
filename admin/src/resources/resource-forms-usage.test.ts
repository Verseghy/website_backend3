// @vitest-environment node
/**
 * Holds the screens to `ResourceCreate` and `ResourceEdit`. What the two
 * pages do is tested with the first forms, `labels/LabelForm.test.tsx`.
 */
import { readFileSync, readdirSync } from "node:fs"
import { join, resolve } from "node:path"

import { describe, expect, it } from "vitest"

const RESOURCES = resolve(import.meta.dirname)

/** The kit's `Create` or `Edit` in an import (not `type EditProps`). */
const KIT_PAGE_IMPORT =
  /import\s*\{[^}]*(?<![\w.])(?:Create|Edit)(?!\w)[^}]*\}\s*from\s*["']@\/components\/admin(?:\/(?:create|edit))?["']/

describe("the resource screens", () => {
  it("use ResourceCreate and ResourceEdit, never the kit's Create or Edit", () => {
    const screens = readdirSync(RESOURCES, {
      recursive: true,
      encoding: "utf8",
    })
      .filter((file) => /(?<!\.test)\.tsx$/.test(file))
      .filter((file) => file !== "ResourceForms.tsx")
    // Guards against a broken walk.
    expect(screens).toContain(join("labels", "LabelForm.tsx"))
    expect(
      screens.filter((file) =>
        KIT_PAGE_IMPORT.test(readFileSync(join(RESOURCES, file), "utf8"))
      )
    ).toEqual([])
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
