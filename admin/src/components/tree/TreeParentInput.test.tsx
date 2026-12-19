/**
 * The parent picker of the generic tree (`./TreeParentInput.tsx`, ADR 0018
 * §3.4, "Parent picker") in an ra-core form, over an invented resource,
 * `probes`, whose `getTree` the test answers: the whole tree as radio
 * buttons with the top level first, the nodes that the depth cap rules out
 * disabled with the reason in their tooltip, the form's value both ways, a
 * value that names no node, the label and the help text, and the tree's
 * read while it is on its way and when it failed. The menu's form is tested
 * in `src/resources/menu-items/MenuItemForm.test.tsx`, the rule itself in
 * `./tree-moves.test.ts`.
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  ResourceContextProvider,
  testDataProvider,
} from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import type { TreeRecord } from "./tree-model"
import { TreeParentInput } from "./TreeParentInput"

/** The probe resource; no screen of backend3 registers it. */
const RESOURCE = "probes"

/** A probe record: a tree record with a name. */
interface Probe extends TreeRecord {
  readonly id: number
  readonly name: string
}

/**
 * A probe.
 *
 * @param id - its id.
 * @param parent_id - its parent's id, or `null`.
 * @param position - its place among its siblings.
 * @param name - its name.
 * @returns the probe.
 */
const probe = (
  id: number,
  parent_id: number | null,
  position: number,
  name: string
): Probe => ({ id, parent_id, position, name })

/** A with A1 (which has A1a) and A2 under it, then B on the top level. */
const PROBES: readonly Probe[] = [
  probe(4, null, 1, "B"),
  probe(1, null, 0, "A"),
  probe(3, 1, 1, "A2"),
  probe(2, 1, 0, "A1"),
  probe(5, 2, 0, "A1a"),
]

/** The menu's texts, which `hu.ts` has; the picker only passes them on. */
const LABEL = hu.resources.menu_items.fields.parent_id
const TOP = hu.resources.menu_items.top_level
const HELP = hu.resources.menu_items.help.parent_id
const FAILED = hu.resources.menu_items.tree.failed

/** Options of {@link mountPicker}. */
interface MountOptions {
  /** The form's parent, `null` for the top level. */
  readonly parent?: unknown
  /** The cap; none by default. */
  readonly maxDepth?: number
  /** What the tree's read does: answer these records, wait, or fail. */
  readonly tree?: readonly Probe[] | "pending" | "failed"
}

/**
 * Mounts the picker in a form with a save button, over a provider whose
 * `getTree` answers as the options say.
 *
 * @param options - see {@link MountOptions}.
 * @returns the form's submit handler.
 */
function mountPicker({
  parent = null,
  maxDepth,
  tree = PROBES,
}: MountOptions = {}) {
  const onSubmit = vi.fn()
  const getTree = vi.fn(async () => {
    if (tree === "pending") {
      return new Promise<never>(() => undefined)
    }
    if (tree === "failed") {
      throw new Error("the tree could not be read")
    }
    return { data: [...tree] }
  })
  render(
    <CoreAdminContext
      dataProvider={testDataProvider({ getTree })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <ResourceContextProvider value={RESOURCE}>
        <Form record={{ parent_id: parent }} onSubmit={onSubmit}>
          <TreeParentInput<Probe>
            source="parent_id"
            resource={RESOURCE}
            maxDepth={maxDepth}
            nodeName={(record) => record.name}
            label="resources.menu_items.fields.parent_id"
            topLevel="resources.menu_items.top_level"
            failed="resources.menu_items.tree.failed"
            helperText="resources.menu_items.help.parent_id"
          />
          <button type="submit">{hu.ra.action.save}</button>
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/**
 * The picker, once it shows the tree.
 *
 * @returns its radio group.
 */
const picker = () => screen.findByRole("radiogroup", { name: LABEL })

/**
 * The radio button of a node, or of the top level.
 *
 * @param group - the picker.
 * @param name - the button's label.
 * @returns the button.
 */
const option = (group: HTMLElement, name: string) =>
  within(group).getByRole("radio", { name })

/**
 * The parent that the form saves.
 *
 * @param onSubmit - the form's submit handler.
 * @returns the saved `parent_id`.
 */
async function saved(onSubmit: ReturnType<typeof mountPicker>) {
  await userEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))
  await waitFor(() => {
    expect(onSubmit).toHaveBeenCalledTimes(1)
  })
  return (onSubmit.mock.calls[0]?.[0] as Record<string, unknown>).parent_id
}

describe("TreeParentInput", () => {
  it("shows the top level first and then the whole tree, each list in its order, with its label and help text", async () => {
    mountPicker()
    const group = await picker()
    expect(
      within(group)
        .getAllByRole("radio")
        .map((radio) => radio.getAttribute("aria-labelledby") ?? "")
        .map((id) => document.getElementById(id)?.textContent)
    ).toEqual([TOP, "A", "A1", "A1a", "A2", "B"])
    // Each node's children are nested under it.
    const a = option(group, "A").closest("li")
    expect(a).not.toBeNull()
    expect(
      within(a as HTMLElement).getByRole("radio", { name: "A1a" })
    ).toBeInTheDocument()
    expect(group).toHaveAccessibleDescription(HELP)
    // Without a cap every node may take a record.
    for (const radio of within(group).getAllByRole("radio")) {
      expect(radio).not.toHaveAttribute("aria-disabled", "true")
    }
  })

  it.each([
    [1, ["A", "A1", "A1a", "A2", "B"]],
    [2, ["A1", "A1a", "A2"]],
    [3, ["A1a"]],
  ] as const)(
    "under a cap of %s disables %j, with the reason in their tooltip",
    async (maxDepth, disabled) => {
      mountPicker({ maxDepth })
      const group = await picker()
      for (const name of ["A", "A1", "A1a", "A2", "B"]) {
        const radio = option(group, name)
        const refused = (disabled as readonly string[]).includes(name)
        expect(radio.getAttribute("aria-disabled") === "true").toBe(refused)
        expect(radio.closest("[title]")?.getAttribute("title")).toBe(
          refused ? hu.tree.parent_over_cap : undefined
        )
      }
      expect(option(group, TOP)).not.toHaveAttribute("aria-disabled", "true")
    }
  )

  it("shows the form's parent chosen, and saves the one that is clicked", async () => {
    const onSubmit = mountPicker({ parent: 2, maxDepth: 3 })
    const group = await picker()
    expect(option(group, "A1")).toBeChecked()
    expect(option(group, TOP)).not.toBeChecked()
    await userEvent.click(option(group, "B"))
    expect(option(group, "B")).toBeChecked()
    expect(await saved(onSubmit)).toBe(4)
  })

  it("saves `null` for the top level", async () => {
    const onSubmit = mountPicker({ parent: 1 })
    const group = await picker()
    await userEvent.click(option(group, TOP))
    expect(option(group, TOP)).toBeChecked()
    expect(await saved(onSubmit)).toBeNull()
  })

  it("leaves a disabled node unchosen when it is clicked", async () => {
    const onSubmit = mountPicker({ maxDepth: 2 })
    const group = await picker()
    await userEvent.click(option(group, "A2"))
    expect(option(group, "A2")).not.toBeChecked()
    expect(option(group, TOP)).toBeChecked()
    expect(await saved(onSubmit)).toBeNull()
  })

  it("chooses nothing for a parent that is not in the tree, and keeps it for the server to refuse", async () => {
    const onSubmit = mountPicker({ parent: 99 })
    const group = await picker()
    for (const radio of within(group).getAllByRole("radio")) {
      expect(radio).not.toBeChecked()
    }
    expect(await saved(onSubmit)).toBe(99)
  })

  it("shows its label and a placeholder while the tree is read", async () => {
    mountPicker({ tree: "pending" })
    expect(screen.getByText(LABEL)).toBeInTheDocument()
    expect(screen.queryByRole("radiogroup")).toBeNull()
  })

  it("says so when the tree could not be read", async () => {
    // ra-core logs the rejected call outside production.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    mountPicker({ tree: "failed" })
    expect(await screen.findByRole("alert")).toHaveTextContent(FAILED)
    expect(screen.queryByRole("radiogroup")).toBeNull()
  })
})
