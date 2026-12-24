/**
 * A create form saves its record once, and takes nothing that would be lost
 * (`CreateOnce.tsx`): the create page of `ResourceForms.tsx` with its save
 * buttons, in a router whose next page the test holds back.
 *
 * Between the server's answer and the next page the create form is still on
 * the screen, for as long as React needs to render that page: seconds on a
 * busy computer. No test here waits for a slow moment. The list and the edit
 * page are lazy, and a navigation keeps the page that it leaves until the next
 * one has loaded, as it does while the next one is rendered; and the answer
 * itself is held back where the time before it counts. What real keys do in
 * the inputs is tested in browsers, in `CreateOnce.browser.test.tsx`.
 */
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdmin,
  HttpError,
  Resource,
  SaveContextProvider,
  testDataProvider,
  useInput,
  useSaveContext,
  type DataProvider,
  type RaRecord,
} from "ra-core"
import { Suspense, lazy, useEffect, type ReactNode } from "react"
import { createPortal } from "react-dom"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { BooleanInput, TextInput } from "@/components/admin"
import { CalendarClockProvider } from "@/components/day-calendar/CalendarClock"
import { SavedWithoutImageError } from "@/data-provider/write-handlers"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { CreateOnce, useIsFormClosed } from "./CreateOnce"
import { DateInput } from "./DateInput"
import { ResourceCreate, ResourceForm } from "./ResourceForms"

/** A resource whose Hungarian names exist. */
const RESOURCE = "posts"

/** The fields' Hungarian labels. */
const { title, date, featured } = hu.resources.posts.fields

const { save_and_back, save_and_edit, save_and_new } = hu.app.form

/** Every save button of a create form. */
const SAVE_BUTTONS = [save_and_back, save_and_edit, save_and_new]

/** What the server answers to the first save. */
const STORED = { data: { id: 7 } }

/** The texts that stand for the two pages that a save leads to. */
const LIST = "a lista"
const EDIT_PAGE = "a szerkesztő oldal"

/**
 * A promise that the test settles.
 *
 * @returns the promise, and what fulfils and rejects it.
 */
function held<T>() {
  let letGo: (value: T) => void = () => undefined
  let refuse: (error: Error) => void = () => undefined
  const promise = new Promise<T>((resolve, reject) => {
    letGo = resolve
    refuse = reject
  })
  return { promise, letGo, refuse }
}

/** The answer to a save. */
type Answer = Awaited<ReturnType<DataProvider["create"]>>

/** The provider's `create`, which each test answers. */
const create =
  vi.fn<
    (resource: string, params: { readonly data: unknown }) => Promise<Answer>
  >()

/** Called for each form that the page opens. */
const formOpened = vi.fn()

/** The name of {@link PopupInput}. */
const POPUP = "a felugró ablak"

/**
 * An input whose popup, elsewhere in the page, takes a key by itself, as the
 * search of a record picker takes Enter.
 *
 * @returns the popup, whose text is the input's value.
 */
function PopupInput() {
  const { field } = useInput({ source: "color", defaultValue: "zárva" })
  useEffect(() => {
    formOpened()
  }, [])
  return createPortal(
    <button
      type="button"
      aria-label={POPUP}
      onKeyDown={() => {
        field.onChange("leütve")
      }}
    >
      {String(field.value)}
    </button>,
    document.body
  )
}

/**
 * Mounts the create page of {@link RESOURCE}. The pages that a save leads to
 * stay away until the test lets them come.
 *
 * @returns the current address, what goes to another one or a step back, and
 *   what lets the next page come.
 */
function mount() {
  const nextPage = held<void>()
  const later = (text: string) =>
    lazy(async () => {
      await nextPage.promise
      return { default: () => <p>{text}</p> }
    })
  const list = later(LIST)
  const edit = later(EDIT_PAGE)
  const page = () => (
    <ResourceCreate>
      <ResourceForm>
        <TextInput source="title" />
        <DateInput source="date" />
        <BooleanInput source="featured" />
        <PopupInput />
      </ResourceForm>
    </ResourceCreate>
  )
  const layout = ({ children }: { readonly children?: ReactNode }) => (
    <CalendarClockProvider now={() => Date.parse("2026-12-21T10:00:00Z")}>
      <Suspense fallback="no page">{children}</Suspense>
    </CalendarClockProvider>
  )
  const admin = (
    <CoreAdmin
      dataProvider={testDataProvider({
        create: create as DataProvider["create"],
      })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      layout={layout}
    >
      <Resource name={RESOURCE} list={list} edit={edit} create={page} />
    </CoreAdmin>
  )
  const router = createMemoryRouter([{ path: "/*", element: admin }], {
    initialEntries: [`/${RESOURCE}/create`],
  })
  render(<RouterProvider router={router} />)
  return {
    address: () => router.state.location.pathname,
    navigate: (to: string | -1) =>
      act(() => (to === -1 ? router.navigate(to) : router.navigate(to))),
    showNextPage: () =>
      act(async () => {
        nextPage.letGo()
        await nextPage.promise
      }),
  }
}

const titleField = () => screen.findByRole("textbox", { name: title })
const dateField = () => screen.getByRole("textbox", { name: date })
const featuredSwitch = () => screen.getByRole("switch", { name: featured })
const popup = () => screen.getByRole("button", { name: POPUP })
const saveButton = (name: string) => screen.getByRole("button", { name })

/**
 * Lets everything that an answer started come to its end: the callbacks of the
 * save, the form's own end of it, and what React renders for both.
 */
const settled = () =>
  act(
    () =>
      new Promise<void>((resolve) => {
        setTimeout(resolve)
      })
  )

/**
 * Watches a save button.
 *
 * @param button - the button.
 * @returns whether it was closed at each change of the page since, for as
 *   long as it was on the screen.
 */
function watch(button: HTMLElement): readonly boolean[] {
  const closed: boolean[] = []
  new MutationObserver(() => {
    if (button.isConnected) {
      closed.push(button.matches(":disabled"))
    }
  }).observe(document.body, {
    attributes: true,
    childList: true,
    subtree: true,
  })
  return closed
}

/** Tries every way to save the form on the screen once more. */
async function saveAgainEveryWay(): Promise<void> {
  const field = await titleField()
  for (const name of SAVE_BUTTONS) {
    await userEvent.dblClick(saveButton(name))
    // As assistive technology presses a button.
    act(() => {
      saveButton(name).click()
    })
    await settled()
  }
  await userEvent.type(field, "{Enter}")
  // What a browser sends for Enter while the submit button works.
  fireEvent.submit(field)
  await settled()
}

/** Tries to change every input of the form on the screen. */
async function changeEveryInput(): Promise<void> {
  const field = await titleField()
  await userEvent.type(field, " és{Backspace}")
  await userEvent.click(field)
  await userEvent.paste("beillesztve")
  // The letter that an input method composes: no `beforeinput` holds it up.
  fireEvent.change(field, { target: { value: "ékezet" } })
  await userEvent.type(dateField(), "1")
  await userEvent.click(
    screen.getByRole("button", { name: new RegExp(`^${date}`) })
  )
  expect(screen.queryByRole("dialog")).toBeNull()
  await userEvent.click(featuredSwitch())
  for (const control of [featuredSwitch(), popup()]) {
    act(() => {
      control.focus()
    })
    await userEvent.keyboard(" ")
  }
}

/** Expects the form as {@link fill} filled it. */
async function expectUnchanged(): Promise<void> {
  expect(await titleField()).toHaveValue("Sport")
  expect(dateField()).toHaveValue("2026. 10. 24.")
  expect(featuredSwitch()).not.toBeChecked()
  expect(popup()).toHaveTextContent("zárva")
}

/** Fills the form's inputs; the cursor is in the title then. */
async function fill(): Promise<void> {
  await titleField()
  await userEvent.type(dateField(), "2026. 10. 24.")
  await userEvent.type(await titleField(), "Sport")
}

beforeEach(() => {
  create.mockReset()
  formOpened.mockReset()
})

describe("a create form after the answer, while the next page is on its way", () => {
  it.each([
    ["„Mentés és vissza”", save_and_back, `/${RESOURCE}`, LIST],
    ["„Mentés és szerkesztés”", save_and_edit, `/${RESOURCE}/7`, EDIT_PAGE],
    ["Enter in an input", undefined, `/${RESOURCE}`, LIST],
  ])(
    "saves nothing more, and takes nothing that would be lost: %s",
    async (_way, name, path, page) => {
      create.mockResolvedValue(STORED)
      const { address, showNextPage } = mount()
      await fill()
      const closed = watch(saveButton(save_and_edit))
      if (name === undefined) {
        await userEvent.keyboard("{Enter}")
      } else {
        await userEvent.click(saveButton(name))
      }
      await waitFor(() => {
        expect(address()).toBe(path)
      })
      await settled()

      // The gap: the address is the next page's, and the form is still here.
      expect(await titleField()).toBeVisible()
      await saveAgainEveryWay()
      expect(create).toHaveBeenCalledTimes(1)
      await changeEveryInput()
      await expectUnchanged()
      // Never given back, not even for the moment after the answer.
      expect(closed.slice(closed.indexOf(true))).not.toContain(false)

      await showNextPage()
      expect(await screen.findByText(page)).toBeInTheDocument()
      expect(screen.queryByRole("textbox")).toBeNull()
      expect(create).toHaveBeenCalledTimes(1)
      // The new form for an editor who goes back never came up.
      expect(formOpened).toHaveBeenCalledTimes(1)
    }
  )

  it("keeps the cursor and the form, and tells a screen reader that it is at work", async () => {
    create.mockResolvedValue(STORED)
    const { address } = mount()
    await fill()
    const field = await titleField()
    expect(field.closest('[aria-busy="true"]')).toBeNull()
    await userEvent.keyboard("{Enter}")
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}`)
    })
    await settled()
    expect(field).toHaveFocus()
    expect(field).toBeEnabled()
    expect(field.closest('[aria-busy="true"]')).not.toBeNull()
    // The sign of work turns until the next page is there.
    for (const name of SAVE_BUTTONS) {
      expect(saveButton(name)).toBeDisabled()
      expect(saveButton(name).querySelector(".animate-spin")).not.toBeNull()
    }
    // Tab moves on, as in any form.
    await userEvent.tab()
    expect(dateField()).toHaveFocus()
  })

  it("does the same for a record that was stored without its image", async () => {
    // ra-core logs the rejected save.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    create.mockRejectedValue(
      new SavedWithoutImageError(7, new Error("errors.forbidden"))
    )
    const { address, showNextPage } = mount()
    await fill()
    const field = await titleField()
    await userEvent.keyboard("{Enter}")
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}/7`)
    })
    await settled()
    expect(field).toHaveFocus()
    await saveAgainEveryWay()
    await changeEveryInput()
    await expectUnchanged()
    await showNextPage()
    expect(await screen.findByText(EDIT_PAGE)).toBeInTheDocument()
    expect(create).toHaveBeenCalledTimes(1)
  })

  it("leaves with „Mégse”", async () => {
    create.mockResolvedValue(STORED)
    const { address } = mount()
    await fill()
    await userEvent.click(saveButton(save_and_edit))
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}/7`)
    })
    await settled()
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.action.cancel })
    )
    expect(address()).toBe(`/${RESOURCE}`)
  })
})

describe("a create page that is still there when its save has led on", () => {
  it.each([
    ["„Mentés és szerkesztés”, a step back", save_and_edit, STORED, -1],
    [
      "„Mentés és szerkesztés”, the create page's address again",
      save_and_edit,
      STORED,
      `/${RESOURCE}/create`,
    ],
    ["Enter in an input, a step back", undefined, STORED, -1],
    [
      "a record stored without its image, a step back",
      save_and_back,
      new SavedWithoutImageError(7, new Error("errors.forbidden")),
      -1,
    ],
  ] as const)(
    "opens a new form that can be saved, once: %s",
    async (_way, name, first, to) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      if (first instanceof Error) {
        create.mockRejectedValueOnce(first)
      } else {
        create.mockResolvedValueOnce(first)
      }
      create.mockResolvedValueOnce({ data: { id: 8 } })
      const { address, navigate, showNextPage } = mount()
      await fill()
      const saved = await titleField()
      if (name === undefined) {
        await userEvent.keyboard("{Enter}")
      } else {
        await userEvent.click(saveButton(name))
      }
      await waitFor(() => {
        expect(address()).not.toBe(`/${RESOURCE}/create`)
      })
      await settled()
      // The saved form, for as long as the next page is on its way.
      expect(await titleField()).toBe(saved)

      await navigate(to)
      expect(address()).toBe(`/${RESOURCE}/create`)
      await waitFor(() => {
        expect(saved).not.toBeInTheDocument()
      })
      // Also once the page that nobody waits for any more has loaded.
      await showNextPage()
      const next = await titleField()
      expect(next).toHaveValue("")
      expect(next.closest('[aria-busy="true"]')).toBeNull()
      await userEvent.type(next, "Verseny")
      expect(next).toHaveValue("Verseny")
      await userEvent.click(saveButton(save_and_edit))
      expect(await screen.findByText(EDIT_PAGE)).toBeInTheDocument()
      expect(address()).toBe(`/${RESOURCE}/8`)
      expect(
        create.mock.calls.map(([, { data }]) => (data as RaRecord).title)
      ).toEqual(["Sport", "Verseny"])
    }
  )
})

describe("a create form before the answer", () => {
  it("saves nothing more, and takes nothing that would be lost", async () => {
    const answer = held<Answer>()
    create.mockReturnValue(answer.promise)
    const { address } = mount()
    await fill()
    await userEvent.dblClick(saveButton(save_and_edit))
    await saveAgainEveryWay()
    await changeEveryInput()
    await expectUnchanged()
    expect(create).toHaveBeenCalledTimes(1)
    expect(address()).toBe(`/${RESOURCE}/create`)
    answer.letGo(STORED)
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}/7`)
    })
    expect(create).toHaveBeenCalledTimes(1)
  })

  it("saves once when two buttons are pressed before React has rendered", async () => {
    create.mockReturnValue(held<Answer>().promise)
    mount()
    await fill()
    act(() => {
      saveButton(save_and_edit).click()
      saveButton(save_and_new).click()
    })
    await settled()
    expect(create).toHaveBeenCalledTimes(1)
  })
})

describe("a create form after a refused save", () => {
  it("works again at once, with the cursor where it was", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const answer = held<Answer>()
    create.mockReturnValueOnce(answer.promise).mockResolvedValueOnce(STORED)
    const { address } = mount()
    await fill()
    const field = await titleField()
    await userEvent.keyboard("{Enter}")
    await waitFor(() => {
      expect(create).toHaveBeenCalledTimes(1)
    })
    answer.refuse(
      new HttpError("refused", 422, {
        errors: { title: hu.ra.validation.required },
      })
    )
    expect(await screen.findByText(hu.ra.validation.required)).toBeVisible()
    await settled()
    expect(field).toHaveFocus()
    expect(field.closest('[aria-busy="true"]')).toBeNull()
    for (const name of SAVE_BUTTONS) {
      expect(saveButton(name)).toBeEnabled()
    }

    await userEvent.keyboard("nap")
    await userEvent.click(featuredSwitch())
    await userEvent.click(
      screen.getByRole("button", { name: new RegExp(`^${date}`) })
    )
    await userEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", {
        name: "2026. október 25., vasárnap",
      })
    )
    await userEvent.click(saveButton(save_and_edit))
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}/7`)
    })
    expect(create).toHaveBeenCalledTimes(2)
    expect(create.mock.lastCall?.[1].data).toEqual({
      title: "Sportnap",
      date: "2026-10-25",
      featured: true,
      color: "zárva",
    })
  })

  it("works again after a refusal that no input shows", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    create
      .mockRejectedValueOnce(new HttpError("errors.forbidden", 403))
      .mockResolvedValueOnce(STORED)
    const { address } = mount()
    await fill()
    await userEvent.click(saveButton(save_and_back))
    await settled()
    expect(create).toHaveBeenCalledTimes(1)
    await userEvent.type(await titleField(), "nap")
    await userEvent.click(saveButton(save_and_back))
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}`)
    })
    expect(create.mock.lastCall?.[1].data).toMatchObject({ title: "Sportnap" })
  })
})

describe("„Mentés és új”", () => {
  it("opens a new form that takes input and can be saved, once", async () => {
    const answer = held<Answer>()
    create
      .mockReturnValueOnce(answer.promise)
      .mockResolvedValueOnce({ data: { id: 8 } })
    const { address } = mount()
    await fill()
    const saved = await titleField()
    await userEvent.click(saveButton(save_and_new))
    await userEvent.type(saved, "kör")
    expect(saved).toHaveValue("Sport")
    answer.letGo(STORED)
    await waitFor(() => {
      expect(saved).not.toBeInTheDocument()
    })
    await settled()

    // One new form, not a second one in its place a moment later.
    expect(formOpened).toHaveBeenCalledTimes(2)
    const next = await titleField()
    expect(next).toHaveValue("")
    await userEvent.type(next, "Verseny")
    await userEvent.click(saveButton(save_and_edit))
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}/8`)
    })
    await settled()
    await saveAgainEveryWay()
    expect(
      create.mock.calls.map(([, { data }]) => (data as RaRecord).title)
    ).toEqual(["Sport", "Verseny"])
  })
})

describe("a save that fails before anything is sent", () => {
  it("leaves the form open", async () => {
    // As a page's `transform` that throws: ra-core's save rejects then.
    const save = vi
      .fn<() => Promise<undefined>>()
      .mockRejectedValueOnce(new Error("no request"))
      .mockResolvedValueOnce(undefined)
    const outcomes: string[] = []
    /** A button that saves, and notes what became of it. */
    function Save() {
      const context = useSaveContext()
      const isClosed = useIsFormClosed()
      return (
        <button
          type="button"
          disabled={isClosed}
          onClick={() => {
            Promise.resolve(context.save?.({})).then(
              () => outcomes.push("saved"),
              () => outcomes.push("failed")
            )
          }}
        />
      )
    }
    render(
      <SaveContextProvider value={{ save }}>
        <CreateOnce onStored={() => undefined} onRejected={() => undefined}>
          <Save />
        </CreateOnce>
      </SaveContextProvider>
    )
    const button = screen.getByRole("button")
    await userEvent.click(button)
    await settled()
    expect(outcomes).toEqual(["failed"])
    expect(button).toBeEnabled()
    await userEvent.click(button)
    await settled()
    expect(outcomes).toEqual(["failed", "saved"])
    expect(button).toBeDisabled()
  })
})
