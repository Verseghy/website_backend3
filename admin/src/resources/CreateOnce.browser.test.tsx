/**
 * The inputs of a create form that is being saved (`CreateOnce.tsx`) under
 * the keys and the clipboard of real browsers: how a key becomes a change of
 * an input, and what becomes of the cursor, is the engine's, which jsdom does
 * not have. The answer to the save is held back
 * until the test lets it go; everything else about a create form's save is
 * tested in `CreateOnce.test.tsx`.
 */
import { act, render, screen, waitFor } from "@testing-library/react"
import {
  CoreAdminContext,
  HttpError,
  ResourceContextProvider,
  ResourceDefinitionContextProvider,
  testDataProvider,
  type DataProvider,
} from "ra-core"
import { Suspense, lazy } from "react"
import {
  Route,
  RouterProvider,
  Routes,
  createMemoryRouter,
} from "react-router-dom"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { userEvent } from "vitest/browser"

import { TextInput } from "@/components/admin"
import { SidebarProvider } from "@/components/ui/sidebar"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"

import { ResourceCreate, ResourceForm } from "./ResourceForms"

const { title, description } = hu.resources.posts.fields

/**
 * How long a test may take, in ms. Vitest gives a test in a browser 15
 * seconds, which the many keys here exceed on a loaded machine.
 */
const TIMEOUT = 60_000

/** What the held save waits for, by the test's choice. */
let answer: { letGo: () => void; refuse: (error: Error) => void }

/** The provider's `create`, whose answers are held back. */
const create = vi.fn()

/** The address of the page. */
let address: () => string

/** The page that a save leads to, which never comes: the form stays. */
const NextPage = lazy(() => new Promise<never>(() => undefined))

/**
 * Shows a create form whose two inputs hold „Sport” each, the one of several
 * lines under a line before it.
 *
 * @returns the inputs.
 */
async function showForm() {
  const page = (
    <ResourceCreate>
      <ResourceForm>
        <TextInput source="title" />
        <TextInput source="description" multiline />
      </ResourceForm>
    </ResourceCreate>
  )
  const admin = (
    <CoreAdminContext
      dataProvider={testDataProvider({
        create: create as DataProvider["create"],
      })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <SidebarProvider>
        <ResourceDefinitionContextProvider
          definitions={{
            posts: { name: "posts", hasCreate: true, hasEdit: true },
          }}
        >
          <ResourceContextProvider value="posts">
            <Suspense>
              <Routes>
                <Route path="/posts/create" element={page} />
                <Route path="*" element={<NextPage />} />
              </Routes>
            </Suspense>
          </ResourceContextProvider>
        </ResourceDefinitionContextProvider>
      </SidebarProvider>
    </CoreAdminContext>
  )
  const router = createMemoryRouter([{ path: "/*", element: admin }], {
    initialEntries: ["/posts/create"],
  })
  address = () => router.state.location.pathname
  render(<RouterProvider router={router} />)
  const inputs = {
    title: await screen.findByRole<HTMLInputElement>("textbox", {
      name: title,
    }),
    description: await screen.findByRole<HTMLTextAreaElement>("textbox", {
      name: description,
    }),
  }
  for (const input of Object.values(inputs)) {
    await userEvent.click(input)
    // Enter in the title would save the form.
    await userEvent.keyboard(
      input === inputs.title ? "Sport" : "Kedd{Enter}Sport"
    )
  }
  return inputs
}

/**
 * Saves the form as assistive technology does, which leaves the focus where
 * it is, and waits until the save is on its way.
 */
async function save() {
  act(() => {
    screen.getByRole("button", { name: hu.app.form.save_and_edit }).click()
  })
  await waitFor(() => {
    expect(create).toHaveBeenCalledTimes(1)
  })
}

/** The key that a shortcut goes with. */
const CONTROL = navigator.userAgent.includes("Mac") ? "Meta" : "Control"

/** Selects the whole of the input that has the focus. */
const SELECT_ALL = `{${CONTROL}>}a{/${CONTROL}}`

/** Keys that change a text input, each in its own way. */
const CHANGING_KEYS = [
  // Playwright's Firefox composes the „ö”, as an input method does.
  "kör",
  "{Backspace}",
  "{Delete}",
  "{Enter}",
  `{${CONTROL}>}z{/${CONTROL}}`,
  `${SELECT_ALL}x`,
  `${SELECT_ALL}{Backspace}`,
  `${SELECT_ALL}{${CONTROL}>}x{/${CONTROL}}`,
  // A copy goes to the clipboard as ever, and is not pasted at the end.
  `${SELECT_ALL}{${CONTROL}>}c{/${CONTROL}}{ArrowRight}{${CONTROL}>}v{/${CONTROL}}`,
]

/**
 * Tries to change an input in every way.
 *
 * @param input - the input, which has the focus.
 * @param before - what it shows, and goes on to show.
 */
async function expectNoChange(
  input: HTMLInputElement | HTMLTextAreaElement,
  before: string
) {
  for (const keys of CHANGING_KEYS) {
    await userEvent.keyboard(keys)
    expect([keys, input.value]).toEqual([keys, before])
    expect(document.activeElement).toBe(input)
  }
}

beforeEach(() => {
  create.mockImplementation(
    () =>
      new Promise((resolve, reject) => {
        answer = {
          letGo: () => {
            resolve({ data: { id: 7 } })
          },
          refuse: reject,
        }
      })
  )
})

afterEach(() => {
  create.mockReset()
})

describe("the inputs of a create form that is being saved", () => {
  it.each(["title", "description"] as const)(
    "keep their text and the focus, before and after the answer: %s",
    async (name) => {
      const input = (await showForm())[name]
      await userEvent.click(input)
      const before = input.value
      expect(before).toContain("Sport")
      await save()
      await expectNoChange(input, before)

      act(() => {
        answer.letGo()
      })
      await waitFor(() => {
        expect(address()).toBe("/posts/7")
      })
      await expectNoChange(input, before)
      expect(create).toHaveBeenCalledTimes(1)
    },
    TIMEOUT
  )

  it.each(["title", "description"] as const)(
    "take the keys again after a refusal, without a click: %s",
    async (name) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const input = (await showForm())[name]
      await userEvent.click(input)
      await userEvent.keyboard("{Home}{ArrowRight}")
      await save()
      await userEvent.keyboard("kap{Delete}")
      act(() => {
        answer.refuse(new HttpError("errors.forbidden", 403))
      })
      await waitFor(() => {
        expect(
          screen.getByRole("button", { name: hu.app.form.save_and_edit })
        ).toBeEnabled()
      })
      // Where the cursor was.
      await userEvent.keyboard("nap")
      expect(input.value).toContain("Snapport")
      expect(document.activeElement).toBe(input)
    },
    TIMEOUT
  )
})
