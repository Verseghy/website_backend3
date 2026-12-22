/**
 * The tabs of a resource form (parity SHR-06) in ra-core's form: the closed
 * panels' inputs are sent and checked, and a refused save leads to the input
 * that it is about. The post form's own tabs are tested in
 * `posts/PostForm.test.tsx`.
 */
import { render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  ResourceContextProvider,
  required,
} from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { TextInput } from "@/components/admin"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { FormTabs } from "./FormTabs"

const { properties, content, label } = hu.resources.posts.tabs
const { title, description } = hu.resources.posts.fields

/**
 * Mounts a form with a title on its first tab and a description on its
 * second, a wide one, both required.
 *
 * @param record - the form's initial values.
 * @param onSubmit - the form's save: what it answers are the refusals by
 *   input, as the data provider's write handlers give them.
 * @returns the save's stub.
 */
function mountForm(
  record: Readonly<Record<string, unknown>>,
  onSubmit = vi.fn()
) {
  const isRequired = required()
  render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <ResourceContextProvider value="posts">
        <Form record={record} onSubmit={onSubmit}>
          <FormTabs
            label="resources.posts.tabs.label"
            tabs={[
              {
                name: "first",
                label: "resources.posts.tabs.properties",
                content: <TextInput source="title" validate={isRequired} />,
              },
              {
                name: "second",
                label: "resources.posts.tabs.content",
                content: (
                  <TextInput source="description" validate={isRequired} />
                ),
                wide: true,
              },
            ]}
          />
          <button type="submit">{hu.ra.action.save}</button>
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/**
 * A tab.
 *
 * @param name - its label.
 * @returns the tab, with or without the mark of a refused input.
 */
const tab = (name: string) =>
  screen.getByRole("tab", { name: new RegExp(`^${name}`) })

/** An input of the open panel; a closed one's has no role. */
const input = (name: string) =>
  screen.findByRole("textbox", { name: new RegExp(`^${name}`) })

/** Presses the save button. */
const save = () =>
  userEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))

describe("FormTabs", () => {
  it("opens the first tab, and another one without saving", async () => {
    const onSubmit = mountForm({ title: "Hír", description: "Leírás" })
    expect(screen.getByRole("tablist", { name: label })).toBeInTheDocument()
    expect(tab(properties)).toHaveAttribute("aria-selected", "true")
    expect(await input(title)).toBeVisible()
    expect(screen.queryByRole("textbox", { name: description })).toBeNull()

    await userEvent.click(tab(content))
    expect(tab(content)).toHaveAttribute("aria-selected", "true")
    expect(await input(description)).toBeVisible()
    await waitFor(() => {
      expect(screen.queryByRole("textbox", { name: title })).toBeNull()
    })
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("asks for a wider form while a wide tab is open, and only then", async () => {
    mountForm({})
    const wide = () => document.querySelector("form [data-wide-tab]")
    expect(wide()).toBeNull()
    await userEvent.click(tab(content))
    expect(wide()).toContainElement(tab(content))
    await userEvent.click(tab(properties))
    expect(wide()).toBeNull()
  })

  it("moves between the tabs with the arrow keys", async () => {
    mountForm({})
    await userEvent.click(tab(properties))
    await userEvent.keyboard("{ArrowRight}{Enter}")
    expect(tab(content)).toHaveAttribute("aria-selected", "true")
    expect(tab(content)).toHaveFocus()
  })

  it("saves what was typed on every tab, whichever is open", async () => {
    const onSubmit = mountForm({})
    await userEvent.type(await input(title), "Hír")
    await userEvent.click(tab(content))
    await userEvent.type(await input(description), "Leírás")
    await save()
    await waitFor(() => {
      expect(onSubmit).toHaveBeenCalledTimes(1)
    })
    expect(onSubmit.mock.calls[0]?.[0]).toEqual({
      title: "Hír",
      description: "Leírás",
    })
  })

  it("opens the tab of a missing input, marks it and focuses the input, each time", async () => {
    const onSubmit = mountForm({ title: "Hír" })
    for (let attempt = 1; attempt <= 2; attempt += 1) {
      await userEvent.click(tab(properties))
      await save()
      await waitFor(async () => {
        expect(await input(description)).toHaveFocus()
      })
      expect(tab(content)).toHaveAccessibleName(
        `${content} ${hu.app.form.tab_has_error}`
      )
      expect(tab(properties)).toHaveAccessibleName(properties)
    }
    await userEvent.type(await input(description), "x")
    await waitFor(() => {
      expect(tab(content)).toHaveAccessibleName(content)
    })
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("opens the tab of an input that the server refused", async () => {
    mountForm(
      { title: "Hír", description: "Leírás" },
      vi.fn(async () => ({ description: hu.errors.field_required }))
    )
    await save()
    await waitFor(async () => {
      expect(await input(description)).toHaveFocus()
    })
    expect(await input(description)).toHaveAccessibleDescription(
      hu.errors.field_required
    )
  })

  it("stays on the open tab when it has a refused input itself", async () => {
    mountForm({})
    await userEvent.click(tab(content))
    await save()
    await waitFor(() => {
      expect(tab(properties)).toHaveAccessibleName(
        `${properties} ${hu.app.form.tab_has_error}`
      )
    })
    expect(tab(content)).toHaveAttribute("aria-selected", "true")
  })
})
