/**
 * A create form saves its record once, and takes nothing that would be lost
 * (`SaveOnce.tsx`): the create page of `ResourceForms.tsx` with its save
 * buttons, in a router whose next page the test holds back. The edit page has
 * tests of its own (`SaveOnce.edit.test.tsx`).
 *
 * Between the server's answer and the next page the create form is still on
 * the screen, for as long as React needs to render that page: seconds on a
 * busy computer. No test here waits for a slow moment. The list and the edit
 * page are lazy, and a navigation keeps the page that it leaves until the next
 * one has loaded, as it does while the next one is rendered; and the answer
 * itself is held back where the time before it counts. What real keys do in
 * the inputs is tested in browsers, in `SaveOnce.browser.test.tsx`.
 */
import { onlineManager } from "@tanstack/react-query"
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
  useSaveContext,
  type DataProvider,
  type OnError,
  type RaRecord,
  type SaveContextValue,
} from "ra-core"
import { Suspense, lazy, type ReactNode, type SyntheticEvent } from "react"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { CalendarClockProvider } from "@/components/day-calendar/CalendarClock"
import { SavedWithoutImageError } from "@/data-provider/write-handlers"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import {
  NOW,
  ProbeInputs,
  RESOURCE,
  SAVE_BUTTONS,
  button,
  calendarButton,
  changeEveryInput,
  dateField,
  expectUnchanged,
  featuredSwitch,
  held,
  saveAgainEveryWay,
  settled,
  titleField,
  watch,
} from "@/test/saved-form"

import { ResourceCreate, ResourceForm } from "./ResourceForms"
import { ClosableFields, SaveOnce, useIsFormClosed } from "./SaveOnce"
import type { SaveCallbacks } from "./save-callbacks"

const { save_and_back, save_and_edit, save_and_new } = hu.app.form

/** What the server answers to the first save. */
const STORED = { data: { id: 7 } }

/** The texts that stand for the two pages that a save leads to. */
const LIST = "a lista"
const EDIT_PAGE = "a szerkesztő oldal"

/** The answer to a save. */
type Answer = Awaited<ReturnType<DataProvider["create"]>>

/** The provider's `create`, which each test answers. */
const create =
  vi.fn<
    (resource: string, params: { readonly data: unknown }) => Promise<Answer>
  >()

/** Called for each form that the page opens. */
const formOpened = vi.fn()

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
        <ProbeInputs onOpened={formOpened} />
      </ResourceForm>
    </ResourceCreate>
  )
  const layout = ({ children }: { readonly children?: ReactNode }) => (
    <CalendarClockProvider now={() => NOW}>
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

afterEach(() => {
  onlineManager.setOnline(true)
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
      const closed = watch(button(save_and_edit))
      if (name === undefined) {
        await userEvent.keyboard("{Enter}")
      } else {
        await userEvent.click(button(name))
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
      expect(button(name)).toBeDisabled()
      expect(button(name).querySelector(".animate-spin")).not.toBeNull()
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
    await userEvent.click(button(save_and_edit))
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
        await userEvent.click(button(name))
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
      await userEvent.click(button(save_and_edit))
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
    await userEvent.dblClick(button(save_and_edit))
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
      button(save_and_edit).click()
      button(save_and_new).click()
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
    // No correction gets in before the refusal, which is about this text.
    await userEvent.keyboard("elveszett")
    answer.refuse(
      new HttpError("refused", 422, {
        errors: { title: hu.ra.validation.required },
      })
    )
    expect(await screen.findByText(hu.ra.validation.required)).toBeVisible()
    await settled()
    expect(field).toHaveValue("Sport")
    expect(field).toHaveFocus()
    expect(field.closest('[aria-busy="true"]')).toBeNull()
    for (const name of SAVE_BUTTONS) {
      expect(button(name)).toBeEnabled()
    }

    await userEvent.keyboard("nap")
    await userEvent.click(featuredSwitch())
    await userEvent.click(calendarButton())
    await userEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", {
        name: "2026. október 25., vasárnap",
      })
    )
    await userEvent.click(button(save_and_edit))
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
    await userEvent.click(button(save_and_back))
    await settled()
    expect(create).toHaveBeenCalledTimes(1)
    await userEvent.type(await titleField(), "nap")
    await userEvent.click(button(save_and_back))
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}`)
    })
    expect(create.mock.lastCall?.[1].data).toMatchObject({ title: "Sportnap" })
  })

  it("works again at once when the browser is offline, and sends nothing later", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    create.mockRejectedValue(new HttpError("ra.notification.http_error", 0))
    mount()
    await fill()
    onlineManager.setOnline(false)
    await userEvent.click(button(save_and_edit))
    await settled()
    expect(button(save_and_edit)).toBeEnabled()
    const field = await titleField()
    expect(field.closest('[aria-busy="true"]')).toBeNull()
    await userEvent.type(field, "nap")
    expect(field).toHaveValue("Sportnap")
    act(() => {
      onlineManager.setOnline(true)
    })
    await settled()
    expect(create).toHaveBeenCalledTimes(1)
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
    await userEvent.click(button(save_and_new))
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
    await userEvent.click(button(save_and_edit))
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

/**
 * Mounts a button that saves through the guard, as a page's save button does.
 *
 * @param save - the save of the page around the guard.
 * @param callbacks - what the button gives its save, beside the values.
 * @param fields - the inputs of the form; none by default.
 * @returns the button, which is closed while the form is, what became of each
 *   save, and the two callbacks of the page.
 */
function mountGuard(
  save: SaveContextValue["save"],
  callbacks?: SaveCallbacks,
  fields?: ReactNode
) {
  const outcomes: string[] = []
  const onStored = vi.fn()
  const onRejected = vi.fn<OnError>()
  /** A button that saves, and notes what became of it. */
  function Save() {
    const context = useSaveContext()
    const isClosed = useIsFormClosed()
    return (
      <button
        type="button"
        aria-pressed={isClosed}
        onClick={() => {
          Promise.resolve(context.save?.({}, callbacks)).then(
            () => outcomes.push("saved"),
            () => outcomes.push("failed")
          )
        }}
      />
    )
  }
  render(
    <SaveContextProvider value={{ save }}>
      <SaveOnce onStored={onStored} onRejected={onRejected}>
        <Save />
        <ClosableFields>{fields}</ClosableFields>
      </SaveOnce>
    </SaveContextProvider>
  )
  return {
    saveButton: screen.getByRole("button"),
    outcomes,
    onStored,
    onRejected,
  }
}

describe("a save that fails before anything is sent", () => {
  it("leaves the form open", async () => {
    // As a page's `transform` that throws: ra-core's save rejects then.
    const save = vi
      .fn<() => Promise<undefined>>()
      .mockRejectedValueOnce(new Error("no request"))
      .mockResolvedValueOnce(undefined)
    const { saveButton, outcomes } = mountGuard(save)
    await userEvent.click(saveButton)
    await settled()
    expect(outcomes).toEqual(["failed"])
    expect(saveButton).toHaveAttribute("aria-pressed", "false")
    await userEvent.click(saveButton)
    await settled()
    expect(outcomes).toEqual(["failed", "saved"])
    expect(saveButton).toHaveAttribute("aria-pressed", "true")
    // The third one finds the form closed.
    await userEvent.click(saveButton)
    await settled()
    expect(save).toHaveBeenCalledTimes(2)
  })
})

describe("what a save button says about its save", () => {
  /** A page's save that stores the record: ra-core calls the button's. */
  const storing = vi.fn(
    (_data: unknown, { onSuccess }: SaveCallbacks): Promise<void> => {
      onSuccess?.({ id: 7 }, {}, undefined, {} as never)
      return Promise.resolve()
    }
  )

  it("leads away unless it says that it stays, and then the page opens the next form", async () => {
    const onSuccess = vi.fn()
    const { saveButton, onStored } = mountGuard(
      storing as unknown as SaveContextValue["save"],
      { onSuccess }
    )
    await userEvent.click(saveButton)
    await settled()
    expect(onSuccess).toHaveBeenCalledTimes(1)
    expect(onStored).toHaveBeenCalledTimes(1)
    expect(saveButton).toHaveAttribute("aria-pressed", "true")
  })

  it("closes nothing when it stays, however often it is pressed, and keeps the page's refusal", async () => {
    const onSuccess = vi.fn()
    const { saveButton, onStored, onRejected } = mountGuard(
      storing as unknown as SaveContextValue["save"],
      { onSuccess, staysOnPage: true }
    )
    storing.mockClear()
    await userEvent.click(saveButton)
    await userEvent.click(saveButton)
    await settled()
    expect(onSuccess).toHaveBeenCalledTimes(2)
    expect(onStored).not.toHaveBeenCalled()
    expect(saveButton).toHaveAttribute("aria-pressed", "false")
    expect(storing.mock.lastCall?.[1].onError).toBe(onRejected)
  })
})

describe("the fields of a closed form", () => {
  /**
   * Sends an event of the clipboard or of a drag to a field that listens to
   * the browser's own events, as the body editor does.
   *
   * @param type - the event's type.
   * @returns whether the field heard it, whether the browser was kept from
   *   acting on it, and what the pointer says of a drop.
   */
  function send(type: string) {
    const field = screen.getByRole("textbox")
    const heard = vi.fn()
    field.addEventListener(type, heard, { once: true })
    const dataTransfer = { dropEffect: "copy" }
    const event = Object.assign(
      new Event(type, { bubbles: true, cancelable: true }),
      { dataTransfer }
    )
    act(() => {
      field.dispatchEvent(event)
    })
    return {
      isHeard: heard.mock.calls.length > 0,
      isPrevented: event.defaultPrevented,
      dropEffect: dataTransfer.dropEffect,
    }
  }

  const OPEN = { isHeard: true, isPrevented: false, dropEffect: "copy" }
  const REFUSED = { isHeard: false, isPrevented: true, dropEffect: "copy" }

  it("keep what is pasted, typed, dropped or dragged over them from the field and from the browser", async () => {
    // A browser opens a dropped file in the place of the page when nobody
    // answers the drag.
    let refuse: (error: Error) => void = () => undefined
    const { saveButton } = mountGuard(
      () =>
        new Promise((_resolve, reject) => {
          refuse = reject
        }),
      undefined,
      <input />
    )
    const types = ["beforeinput", "paste", "drop", "dragenter", "dragover"]
    expect(types.map(send)).toEqual(types.map(() => OPEN))
    await userEvent.click(saveButton)
    expect(types.map(send)).toEqual([
      REFUSED,
      REFUSED,
      REFUSED,
      { ...REFUSED, dropEffect: "none" },
      { ...REFUSED, dropEffect: "none" },
    ])
    refuse(new Error("no request"))
    await settled()
    expect(types.map(send)).toEqual(types.map(() => OPEN))
  })

  it("let nothing submit that has a form of its own", async () => {
    const onSubmit = vi.fn((event: SyntheticEvent) => {
      event.preventDefault()
    })
    const { saveButton } = mountGuard(
      () => new Promise(() => undefined),
      undefined,
      <form aria-label="hivatkozás" onSubmit={onSubmit} />
    )
    const form = screen.getByRole("form")
    fireEvent.submit(form)
    expect(onSubmit).toHaveBeenCalledTimes(1)
    await userEvent.click(saveButton)
    // `false`: the browser is kept from it too.
    expect(fireEvent.submit(form)).toBe(false)
    expect(onSubmit).toHaveBeenCalledTimes(1)
  })
})
