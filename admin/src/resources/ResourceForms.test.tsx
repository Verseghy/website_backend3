/**
 * The create page (`ResourceForms.tsx`) after a save, on a page that the
 * redirect does not replace. After a save that stored the record but not its
 * image, that is what the editor has in front of them until React shows the
 * edit page. The rest of the pages is tested with the first forms that need it
 * (`labels/LabelForm.test.tsx`, `authors/AuthorForm.test.tsx`).
 */
import { render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  ResourceContextProvider,
  ResourceDefinitionContextProvider,
  TestMemoryRouter,
  testDataProvider,
  useNotificationContext,
  type DataProvider,
  type NotificationPayload,
  type RedirectionSideEffect,
} from "ra-core"
import { useEffect } from "react"
import { describe, expect, it, vi } from "vitest"

import { SavedWithoutImageError } from "@/data-provider/write-handlers"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { ResourceCreate, ResourceForm } from "./ResourceForms"

/** A resource whose Hungarian names exist. */
const RESOURCE = "authors"

/**
 * Hands over the notices that the page asked for; nothing here shows them.
 *
 * @param props - `onNotices`: gets all of them at every change.
 * @returns nothing to show.
 */
function Notices({
  onNotices,
}: {
  readonly onNotices: (notices: readonly NotificationPayload[]) => void
}) {
  const { notifications } = useNotificationContext()
  useEffect(() => {
    onNotices(notifications)
  }, [notifications, onNotices])
  return null
}

/**
 * Mounts the create page of {@link RESOURCE}, with an empty form.
 *
 * @param create - the data provider's answer to the save.
 * @param redirect - the page's `redirect`, if it has one.
 * @returns the current path, a spy that gets the notices, and the button of
 *   the plain save.
 */
async function mount(
  create: DataProvider["create"],
  redirect?: RedirectionSideEffect
) {
  let pathname = ""
  const onNotices = vi.fn<(notices: readonly NotificationPayload[]) => void>()
  render(
    <TestMemoryRouter
      locationCallback={(location) => {
        pathname = location.pathname
      }}
    >
      <CoreAdminContext
        dataProvider={testDataProvider({ create })}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      >
        <Notices onNotices={onNotices} />
        <ResourceDefinitionContextProvider
          definitions={{
            [RESOURCE]: { name: RESOURCE, hasCreate: true, hasEdit: true },
          }}
        >
          <ResourceContextProvider value={RESOURCE}>
            <ResourceCreate redirect={redirect}>
              <ResourceForm>{null}</ResourceForm>
            </ResourceCreate>
          </ResourceContextProvider>
        </ResourceDefinitionContextProvider>
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  const save = await screen.findByRole("button", {
    name: hu.app.form.save_and_back,
  })
  return { path: () => pathname, onNotices, save }
}

describe("a create page whose record was saved", () => {
  it.each([
    ["to the list by default", undefined, `/${RESOURCE}`],
    ["to its own redirect", "edit", `/${RESOURCE}/7`],
    ["nowhere without one", false, "/"],
  ] as const)("leads %s", async (_where, redirect, expected) => {
    const { path, onNotices, save } = await mount(
      vi.fn().mockResolvedValue({ data: { id: 7 } }),
      redirect
    )
    await userEvent.click(save)
    await waitFor(() => {
      expect(onNotices).toHaveBeenLastCalledWith([
        expect.objectContaining({
          message: "ra.notification.created",
          type: "info",
        }),
      ])
      expect(path()).toBe(expected)
    })
  })
})

describe("a create page whose record was saved without its image", () => {
  it("says so, and cannot be saved again while the edit page is on its way", async () => {
    const create = vi
      .fn()
      .mockRejectedValue(
        new SavedWithoutImageError(7, new Error("errors.forbidden"))
      )
    const { path, onNotices, save } = await mount(create)
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    // Whether the button was ever given back after the save had locked it.
    const states: boolean[] = []
    new MutationObserver(() => {
      states.push(save.matches(":disabled"))
    }).observe(document.body, {
      attributes: true,
      childList: true,
      subtree: true,
    })
    await userEvent.click(save)
    await waitFor(() => {
      expect(path()).toBe(`/${RESOURCE}/7`)
    })
    // Nothing else says why, so it stays longer than the usual four seconds.
    expect(onNotices).toHaveBeenLastCalledWith([
      expect.objectContaining({
        message: "app.form.image.saved_without",
        type: "warning",
        notificationOptions: expect.objectContaining({
          autoHideDuration: 15_000,
        }),
      }),
    ])
    expect(
      screen.getByRole("heading", { name: "Szerző létrehozása" })
    ).toBeInTheDocument()
    // The form is still there, for the focus and the eye, and closed.
    expect(save).toBeDisabled()
    expect(states).toContain(true)
    expect(states.slice(states.indexOf(true))).not.toContain(false)
    expect(create).toHaveBeenCalledOnce()
  })

  it.each([
    [1, "0.png"],
    [
      10,
      "0.png, 1.png, 2.png, 3.png, 4.png, 5.png, 6.png, 7.png, 8.png, 9.png",
    ],
    [
      11,
      "0.png, 1.png, 2.png, 3.png, 4.png, 5.png, 6.png, 7.png, 8.png, 9.png, …",
    ],
  ])("names the missing files of a gallery: %s", async (count, names) => {
    const missing = Array.from({ length: count }, (_, index) => `${index}.png`)
    const cause = new Error("errors.forbidden")
    const { onNotices, save } = await mount(
      vi.fn().mockRejectedValue(new SavedWithoutImageError(7, cause, missing))
    )
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await userEvent.click(save)
    await waitFor(() => {
      expect(onNotices).toHaveBeenLastCalledWith([
        expect.objectContaining({
          message: "app.form.gallery.saved_without",
          notificationOptions: expect.objectContaining({
            messageArgs: { names, reason: hu.errors.forbidden },
          }),
        }),
      ])
    })
  })
})
