/**
 * The inputs of a form whose save leads away (`SaveOnce.tsx`), on a create
 * page and on an edit page, the body editor among them, under the keys, the
 * clipboard and an input method of real browsers: how a key becomes a change
 * of an input or of an editable text, and what becomes of the cursor, is the
 * engine's, which jsdom does not have. The answer to the save is held back
 * until the test lets it go; everything else about such a save is tested in
 * `SaveOnce.test.tsx`, `SaveOnce.edit.test.tsx` and `SaveOnce.body.test.tsx`.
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
import { cdp, page, server, userEvent } from "vitest/browser"

import { TextInput } from "@/components/admin"
import { SidebarProvider } from "@/components/ui/sidebar"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"

import { RecordContent, type RecordBodyTexts } from "./RecordBody"
import { ResourceCreate, ResourceEdit, ResourceForm } from "./ResourceForms"

const { title, description, content } = hu.resources.posts.fields

/** The button whose save leads away on either page, as Enter's does. */
const SAVE = hu.app.form.save_and_back

const BODY_TEXTS: RecordBodyTexts = {
  label: "resources.posts.fields.content",
  helperText: "resources.posts.help.content",
  afterCreate: "resources.posts.content.after_create",
  loading: "resources.posts.content.loading",
  unreadable: "resources.posts.content.unreadable",
  retry: "resources.posts.content.retry",
}

/** The pages, each with its address. */
const PAGES = { create: "/posts/create", edit: "/posts/7" } as const

/** Which input of which page: only an edit page has the body editor. */
const INPUTS = [
  ["create", "title"],
  ["create", "description"],
  ["edit", "title"],
  ["edit", "description"],
  ["edit", "content"],
] as const

type PageName = keyof typeof PAGES
type InputName = (typeof INPUTS)[number][1]

/**
 * How long a test may take, in ms. Vitest gives a test in a browser 15
 * seconds, which the many keys here exceed on a loaded machine.
 */
const TIMEOUT = 60_000

/** What the held save waits for, by the test's choice. */
let answer: { letGo: () => void; refuse: (error: Error) => void }

/** The provider's `create` and `update`, whose answers are held back. */
const write = vi.fn()

/** The address of the page. */
let address: () => string

/** The page that a save leads to, which never comes: the form stays. */
const NextPage = lazy(() => new Promise<never>(() => undefined))

/**
 * What an input shows.
 *
 * @param input - a text input, or the body editor's text.
 */
const shown = (input: HTMLElement) =>
  input instanceof HTMLInputElement || input instanceof HTMLTextAreaElement
    ? input.value
    : input.innerHTML

/**
 * Shows a page whose inputs were empty, types „Sport” into one of them, under
 * a line before it where the input has lines, and leaves the cursor there.
 *
 * @param pageName - the page.
 * @param name - the input.
 * @returns the input.
 */
async function showForm(
  pageName: PageName,
  name: InputName
): Promise<HTMLElement> {
  const inputs = (
    <ResourceForm>
      <TextInput source="title" />
      <TextInput source="description" multiline />
      {pageName === "edit" && (
        <RecordContent resource="posts" publicPage="post" texts={BODY_TEXTS} />
      )}
    </ResourceForm>
  )
  const dataProvider = {
    ...testDataProvider({
      getOne: (() =>
        Promise.resolve({
          data: { id: 7, title: "", description: "", version: "1" },
        })) as unknown as DataProvider["getOne"],
      create: write as DataProvider["create"],
      update: write as DataProvider["update"],
    }),
    getContent: () => Promise.resolve({ data: { content: "" } }),
    uploadEditorImage: () => new Promise<never>(() => undefined),
  }
  const admin = (
    <CoreAdminContext
      dataProvider={dataProvider}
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
                <Route
                  path={PAGES.create}
                  element={<ResourceCreate>{inputs}</ResourceCreate>}
                />
                <Route
                  path={PAGES.edit}
                  element={<ResourceEdit id={7}>{inputs}</ResourceEdit>}
                />
                <Route path="*" element={<NextPage />} />
              </Routes>
            </Suspense>
          </ResourceContextProvider>
        </ResourceDefinitionContextProvider>
      </SidebarProvider>
    </CoreAdminContext>
  )
  const router = createMemoryRouter([{ path: "/*", element: admin }], {
    initialEntries: [PAGES[pageName]],
  })
  address = () => router.state.location.pathname
  render(<RouterProvider router={router} />)
  const locator = page.getByRole("textbox", {
    name: { title, description, content }[name],
    // Three buttons of the body's toolbar have the title's name in theirs.
    exact: true,
  })
  await userEvent.click(locator)
  const input = locator.element() as HTMLElement
  // Enter in the title would save the form.
  await userEvent.keyboard(name === "title" ? "Sport" : "Kedd{Enter}Sport")
  expect(shown(input)).toContain("Sport")
  return input
}

/**
 * Saves the form as assistive technology does, which leaves the focus where
 * it is, and waits until the save is on its way.
 */
async function save() {
  act(() => {
    screen.getByRole("button", { name: SAVE }).click()
  })
  await waitFor(() => {
    expect(write).toHaveBeenCalledTimes(1)
  })
}

/** The key that a shortcut goes with. */
const CONTROL = navigator.userAgent.includes("Mac") ? "Meta" : "Control"

/** Selects the whole text of the input that has the focus. */
const SELECT_ALL = `{${CONTROL}>}a{/${CONTROL}}`

/** Keys that change a text, each in its own way. */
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
 * Composes an „ő” as an input method does, which no event can hold up: the
 * browser writes it, and an input can only put its text back. Through
 * Chromium's own protocol; Playwright's Firefox composes the „ö” above.
 */
async function compose() {
  const session = cdp() as unknown as {
    readonly send: (method: string, params: object) => Promise<unknown>
  }
  await session.send("Input.imeSetComposition", {
    text: "ő",
    selectionStart: 1,
    selectionEnd: 1,
  })
  await session.send("Input.insertText", { text: "ő" })
}

/**
 * Tries to change an input in every way.
 *
 * @param input - the input, which has the focus.
 * @param before - what it shows, and goes on to show.
 */
async function expectNoChange(input: HTMLElement, before: string) {
  for (const keys of CHANGING_KEYS) {
    await userEvent.keyboard(keys)
    expect([keys, shown(input)]).toEqual([keys, before])
    expect(document.activeElement).toBe(input)
  }
  if (server.browser === "chromium") {
    await compose()
    await waitFor(() => {
      expect(["composed", shown(input)]).toEqual(["composed", before])
    })
    expect(document.activeElement).toBe(input)
  }
}

beforeEach(() => {
  write.mockImplementation(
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
  write.mockReset()
})

describe("the inputs of a form whose save leads away", () => {
  it.each(INPUTS)(
    "keep their text and the focus, before and after the answer: %s, %s",
    async (pageName, name) => {
      const input = await showForm(pageName, name)
      const before = shown(input)
      await save()
      await expectNoChange(input, before)

      act(() => {
        answer.letGo()
      })
      await waitFor(() => {
        expect(address()).toBe("/posts")
      })
      await expectNoChange(input, before)
      expect(write).toHaveBeenCalledTimes(1)
    },
    TIMEOUT
  )

  it.each(INPUTS)(
    "take the keys again after a refusal, without a click: %s, %s",
    async (pageName, name) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const input = await showForm(pageName, name)
      await userEvent.keyboard("{Home}{ArrowRight}")
      await save()
      await userEvent.keyboard("kap{Delete}")
      act(() => {
        answer.refuse(new HttpError("errors.forbidden", 403))
      })
      await waitFor(() => {
        expect(screen.getByRole("button", { name: SAVE })).toBeEnabled()
      })
      // Where the cursor was.
      await userEvent.keyboard("nap")
      expect(shown(input)).toContain("Snapport")
      expect(document.activeElement).toBe(input)
    },
    TIMEOUT
  )
})
