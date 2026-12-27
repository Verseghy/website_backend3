/**
 * The trash and the history of every record type in the admin (parity NEW-05,
 * NEW-06; ADR 0011 §8): that no type is missing them, whatever its own tests
 * show.
 *
 * Which types have a trash and which have revisions is not written here: it is
 * what the server's access table offers an account, as
 * `tests/fixtures/authz_cases.json` has it, whose every line the Rust test
 * `tests/domain/authz_cases.rs` compares with that table. The Rust suite
 * `tests/requests/safety_net.rs` holds the same table to the routes, the
 * revisions and the schema, so a type that is added there without its screens
 * fails here.
 *
 * How the trash and the panel work is tested once, on the labels
 * (`trash/trash.test.tsx`, `history/HistoryPanel.test.tsx`).
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { describe, expect, it } from "vitest"

import type { AccessAction } from "@/bindings/AccessAction"
import { TRASH_PARAM } from "@/data-provider/list-contract"
import { hu } from "@/i18n/hu"
import { sampleRecords } from "@/test/sample-records"
import {
  mountWholeAdmin,
  registeredScreens,
  type StubRevision,
} from "@/test/whole-admin"

/** Records whose texts are the names of their members. */
const RECORDS = sampleRecords((member) => member)

/** The Hungarian names of each resource and of its fields. */
const TEXTS: Readonly<
  Record<string, { readonly name: string; readonly fields?: object }>
> = hu.resources

/** Every action of an account that holds each permission and no role. */
const WITHOUT_THE_ROLE: readonly AccessAction[] = [
  "list",
  "show",
  "create",
  "edit",
  "delete",
  "publish",
  "restore",
  "history",
]

/** The edit pages that are not at `/<resource>/<id>`. */
const EDIT_PAGES: Readonly<Record<string, string>> = {
  // One record, whose form is the resource's first page.
  site_settings: "/site_settings",
}

/**
 * The actions that the server offers an account at most, by resource: what
 * the accounts of the access cases get together.
 *
 * @returns the actions of each resource.
 */
function serverActions(): ReadonlyMap<string, ReadonlySet<string>> {
  const path = resolve(
    import.meta.dirname,
    "../../../tests/fixtures/authz_cases.json"
  )
  const file = JSON.parse(readFileSync(path, "utf8")) as {
    readonly cases: readonly {
      readonly resource: string
      readonly access: readonly string[]
    }[]
  }
  const actions = new Map<string, Set<string>>()
  for (const { resource, access } of file.cases) {
    const known = actions.get(resource) ?? new Set()
    access.forEach((action) => known.add(action))
    actions.set(resource, known)
  }
  return actions
}

/**
 * The resources that the server offers `action` on.
 *
 * @param action - the action.
 * @returns their names, sorted.
 */
function resourcesWith(action: AccessAction): readonly string[] {
  return [...serverActions()]
    .filter(([, actions]) => actions.has(action))
    .map(([name]) => name)
    .sort()
}

/** The global trash, a resource whose own rows are records of the others. */
const GLOBAL_TRASH = "trash"

/** The types with a trash. */
const WITH_A_TRASH = resourcesWith("restore").filter(
  (name) => name !== GLOBAL_TRASH
)

/** The types with revisions. */
const WITH_REVISIONS = resourcesWith("history")

/**
 * The rows of a list: the live record, or the one in the trash when the list
 * asks for the trash.
 *
 * @param record - the sample.
 * @param query - the list's query.
 * @returns the row.
 */
function liveOrTrashed(
  record: object,
  query: URLSearchParams
): readonly object[] {
  const isTrash = query.get(TRASH_PARAM) === "true"
  return [isTrash ? { ...record, deleted: RECORDS.trash.deleted } : record]
}

/**
 * Opens the trash of a type from its list, as an editor does: „Lomtár” is the
 * list's filter, or leads to the trash's own page.
 *
 * @param name - the resource.
 * @param actions - the account's actions; the admin's by default.
 * @returns the page's main part, once the trash is on it.
 */
async function openTrash(
  name: string,
  actions?: readonly AccessAction[]
): Promise<HTMLElement> {
  const options = { rows: liveOrTrashed, ...(actions && { actions }) }
  mountWholeAdmin(`/${name}`, RECORDS, options)
  // The sidebar has the global trash under the same name.
  const main = await screen.findByRole("main")
  const trash = await waitFor(() => {
    const named = { name: hu.trash.name }
    const [found] = [
      ...within(main).queryAllByRole("button", named),
      ...within(main).queryAllByRole("link", named),
    ]
    expect(found, `„${hu.trash.name}” on the list of ${name}`).toBeDefined()
    return found!
  })
  await userEvent.click(trash)
  await within(main).findByRole("button", { name: hu.trash.restore.action })
  return main
}

/**
 * A revision whose first field has another value in each.
 *
 * @param revision_no - its number.
 * @param field - the field.
 * @returns the revision.
 */
function revision(revision_no: number, field: string): StubRevision {
  return {
    revision_no,
    created_at: "2026-12-01T08:00:00Z",
    reason: revision_no === 1 ? "create" : "update",
    actor: { kind: "system" },
    fields: [{ name: field, value: `érték ${revision_no}`, purged_ids: [] }],
  }
}

describe("the trash of every type (NEW-05)", () => {
  it("belongs to the types that the access cases give `restore` and `purge`", () => {
    // Guards against a file that is read wrong.
    expect(WITH_A_TRASH).toContain("labels")
    expect(WITH_A_TRASH).toContain("media")
    expect(resourcesWith("purge")).toEqual(resourcesWith("restore"))
  })

  it.each(WITH_A_TRASH)(
    "%s: its list leads to the trash, which restores and, for an admin, deletes for good",
    async (name) => {
      const main = await openTrash(name)
      expect(
        within(main).getByRole("button", { name: hu.trash.purge.action })
      ).toBeVisible()
      for (const column of [hu.trash.deleted_at, hu.trash.deleted_by]) {
        expect(
          within(main).getByRole("columnheader", { name: column })
        ).toBeVisible()
      }
    }
  )

  it.each(WITH_A_TRASH)(
    "%s: an account without the admin role is not offered the permanent delete",
    async (name) => {
      const main = await openTrash(name, WITHOUT_THE_ROLE)
      expect(
        within(main).queryByRole("button", { name: hu.trash.purge.action })
      ).toBeNull()
    }
  )

  it("is in the global trash, each type under its own name", async () => {
    mountWholeAdmin(`/${GLOBAL_TRASH}`, RECORDS, {
      rows: (record) =>
        WITH_A_TRASH.map((resource) => ({ ...record, resource })),
    })
    const main = await screen.findByRole("main")
    for (const name of [hu.trash.restore.action, hu.trash.purge.action]) {
      await waitFor(() => {
        const buttons = within(main).getAllByRole("button", { name })
        expect(buttons).toHaveLength(WITH_A_TRASH.length)
      })
    }
    for (const resource of WITH_A_TRASH) {
      const [one = resource] = TEXTS[resource].name.split(" |||| ")
      expect(within(main).getAllByText(one), resource).not.toEqual([])
    }
  })
})

describe("the history of every type (NEW-06)", () => {
  it.each(WITH_REVISIONS)(
    "%s: its edit page compares two revisions and offers to load an earlier one",
    async (name) => {
      const [field = ""] = Object.keys(TEXTS[name].fields ?? {})
      mountWholeAdmin(EDIT_PAGES[name] ?? `/${name}/1`, RECORDS, {
        revisions: [revision(2, field), revision(1, field)],
      })
      await userEvent.click(
        await screen.findByRole("button", { name: hu.history.title })
      )
      const comparison = await screen.findByRole("region", {
        name: hu.history.compare.title,
      })
      for (const value of ["érték 1", "érték 2"]) {
        expect(within(comparison).getByText(value)).toBeVisible()
      }
      expect(
        within(comparison).getByText(hu.history.compare.changed)
      ).toBeVisible()
      expect(
        screen.getByRole("button", {
          name: hu.history.revert.action_for.replace("%{number}", "1"),
        })
      ).toBeEnabled()
    }
  )

  it("is on every edit page that the admin registers", async () => {
    const pages = (await registeredScreens(RECORDS))
      .filter(({ hasEdit }) => hasEdit)
      .map(({ name }) => name)
    expect(pages).toContain("labels")
    expect(
      [...pages].sort(),
      "An edit page without `history` in the server's access table, or the reverse"
    ).toEqual(WITH_REVISIONS)
  })
})
