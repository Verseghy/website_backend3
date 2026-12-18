/**
 * The access gate around every save button of `SaveToolbar` (ADR 0007 §7),
 * and the one button of a form edited in place, on a `ResourceForm` of its
 * own. In the whole admin the page's own access check refuses such an
 * account before the form renders; what the buttons do is tested there,
 * with the first forms (`labels/LabelForm.test.tsx`), and in place with the
 * site settings (`site-settings/SiteSettingsPage.test.tsx`).
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen } from "@testing-library/react"
import {
  CoreAdminContext,
  RecordContextProvider,
  ResourceContextProvider,
  ResourceDefinitionContextProvider,
  TestMemoryRouter,
  testDataProvider,
  type RaRecord,
} from "ra-core"
import { describe, expect, it } from "vitest"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { accessChecksAnswered } from "@/test/access-checks"

import { ResourceForm } from "./ResourceForms"

/** The probe resource; no screen of backend3 registers it. */
const RESOURCE = "probes"

/** What ra-core asks `canAccess`. */
interface Question {
  readonly action: string
  readonly record?: Partial<RaRecord>
}

const { save_and_back, save_and_edit, save_and_new } = hu.app.form

/**
 * Renders an empty form for `record` and waits for the access answers.
 *
 * @param record - the record of an edit form; none for a create form.
 * @param allows - the account's answer to each question.
 * @param inPlace - whether the form is edited in place (`ResourceForm`'s
 *   `inPlace`).
 * @returns the names of the buttons on screen, in order.
 */
async function buttons(
  record: RaRecord | undefined,
  allows: (question: Question) => boolean,
  inPlace = false
): Promise<(string | null)[]> {
  const queryClient = new QueryClient()
  render(
    <TestMemoryRouter>
      <CoreAdminContext
        authProvider={{
          login: async () => undefined,
          logout: async () => undefined,
          checkAuth: async () => undefined,
          checkError: async () => undefined,
          canAccess: async (question: Question) => allows(question),
        }}
        dataProvider={testDataProvider()}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
      >
        <ResourceDefinitionContextProvider
          definitions={{
            [RESOURCE]: { name: RESOURCE, hasCreate: true, hasEdit: true },
          }}
        >
          <ResourceContextProvider value={RESOURCE}>
            <RecordContextProvider value={record}>
              <ResourceForm inPlace={inPlace}>{null}</ResourceForm>
            </RecordContextProvider>
          </ResourceContextProvider>
        </ResourceDefinitionContextProvider>
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  // Twice: the buttons that lead to another page ask once the first gate
  // has opened.
  await accessChecksAnswered(queryClient)
  await accessChecksAnswered(queryClient)
  return screen.queryAllByRole("button").map((button) => button.textContent)
}

describe("the save buttons", () => {
  const cancel = hu.ra.action.cancel
  const all = [cancel, save_and_new, save_and_edit, save_and_back]

  /** May do everything but edit record 8. */
  const notRecord8 = ({ action, record }: Question) =>
    !(action === "edit" && record?.id === 8)

  it("are gone from the form of a record that the account may not edit", async () => {
    expect(await buttons({ id: 8 }, notRecord8)).toEqual([cancel])
  })

  it("are there for another record of the same account", async () => {
    expect(await buttons({ id: 7 }, notRecord8)).toEqual(all)
  })

  it("are gone from the create form of an account that may not create", async () => {
    expect(
      await buttons(undefined, ({ action }) => action !== "create")
    ).toEqual([cancel])
  })

  it("are there on the create form of an account that may", async () => {
    expect(await buttons(undefined, () => true)).toEqual(all)
  })
})

describe("the save button of a form edited in place", () => {
  it("is „Mentés” alone, without a way to another page", async () => {
    expect(await buttons({ id: 1 }, () => true, true)).toEqual([
      hu.ra.action.save,
    ])
  })

  it("is gone for an account that may not edit the record", async () => {
    expect(
      await buttons({ id: 1 }, ({ action }) => action !== "edit", true)
    ).toEqual([])
  })
})
