/**
 * An edit form whose save leads away takes nothing that would be lost, and is
 * saved once (`SaveOnce.tsx`): the edit page of `ResourceForms.tsx` with its
 * save buttons, in a router whose next page the test holds back.
 *
 * „Mentés és vissza”, Enter in an input and „Mentés és új” lead to another
 * page, so whatever is typed after the press goes away with the form.
 * „Mentés és szerkesztés”, and „Mentés” of a form edited in place, stay, and
 * keep what is typed meanwhile: those forms never close. No test here waits
 * for a slow moment, as in `SaveOnce.test.tsx`, which tests the create page:
 * the answer, or the page that it leads to, is held back until the test lets
 * it come. The body editor has a file of its own
 * (`SaveOnce.body.test.tsx`), and what real keys do in the inputs is tested in
 * browsers (`SaveOnce.browser.test.tsx`).
 */
import { onlineManager } from "@tanstack/react-query"
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdmin,
  HttpError,
  Resource,
  testDataProvider,
  type DataProvider,
  type RaRecord,
} from "ra-core"
import { Suspense, lazy, type ReactNode } from "react"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { CalendarClockProvider } from "@/components/day-calendar/CalendarClock"
import { readSaveBasis } from "@/data-provider/stale-save"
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
  popup,
  press,
  saveAgainEveryWay,
  settled,
  titleField,
  watch,
} from "@/test/saved-form"

import { ResourceEdit, ResourceForm } from "./ResourceForms"

const { save_and_back, save_and_edit, save_and_new } = hu.app.form

/** The one button of a form edited in place. */
const save_in_place = hu.ra.action.save

/** The texts that stand for the two pages that a save leads to. */
const LIST = "a lista"
const CREATE_PAGE = "a létrehozó oldal"

/** The address of the edited record. */
const ADDRESS = `/${RESOURCE}/7`

/** A record of the probe form. */
interface Probe extends RaRecord {
  readonly title: string
  readonly version: string
}

/** The record as it is stored before the first save. */
const RECORD: Probe = {
  id: 7,
  title: "Sport",
  date: "2026-10-24",
  featured: false,
  color: "zárva",
  version: "1",
}

/** Another record, whose edit page the same route shows. */
const OTHER: Probe = { ...RECORD, id: 8, title: "Kirándulás" }

/** What the server answers to a save. */
type Answer = Awaited<ReturnType<DataProvider["update"]>>

/** What a save sends. */
interface Sent {
  readonly id: unknown
  readonly data: Readonly<Record<string, unknown>>
}

/** The provider's `update`, which each test answers. */
const update = vi.fn<(resource: string, params: Sent) => Promise<Answer>>()

/** Called for each form that the page mounts. */
const formOpened = vi.fn()

/**
 * The answer to a stored save.
 *
 * @param title - the title that was sent.
 * @param version - the version that the server gave it.
 */
const stored = (title = "Sport", version = "2"): Answer => ({
  data: { ...RECORD, title, version },
})

/** The server's refusal of a save over a version that is stored no more. */
const recordChanged = () =>
  new HttpError(hu.errors.record_changed, 409, {
    error: "record_changed",
    description: "",
  })

/** How {@link mount} shows the edit page. */
interface MountOptions {
  /** Whether the form is edited in place; off by default. */
  readonly inPlace?: boolean
  /** Whether the form asks before unsaved changes are left; off by default. */
  readonly warns?: boolean
}

/**
 * Mounts the edit page of record 7 of {@link RESOURCE}. The pages that a save
 * leads to stay away until the test lets them come.
 *
 * @param options - see {@link MountOptions}.
 * @returns the current address, what goes to another one or a step back, and
 *   what lets the next page come.
 */
function mount({ inPlace = false, warns = false }: MountOptions = {}) {
  const nextPage = held<void>()
  const later = (text: string) =>
    lazy(async () => {
      await nextPage.promise
      return { default: () => <p>{text}</p> }
    })
  const list = later(LIST)
  const create = later(CREATE_PAGE)
  // The records as they are stored, which a save changes.
  const page = () => (
    <ResourceEdit redirect={inPlace ? false : undefined}>
      <ResourceForm inPlace={inPlace} warnWhenUnsavedChanges={warns}>
        <ProbeInputs onOpened={formOpened} />
      </ResourceForm>
    </ResourceEdit>
  )
  const layout = ({ children }: { readonly children?: ReactNode }) => (
    <CalendarClockProvider now={() => NOW}>
      <Suspense fallback="no page">{children}</Suspense>
    </CalendarClockProvider>
  )
  const dataProvider = {
    ...testDataProvider({
      getOne: ((_resource: string, { id }: { readonly id: unknown }) =>
        Promise.resolve({
          data: String(id) === "8" ? OTHER : onServer.current,
        })) as DataProvider["getOne"],
      update: (async (resource: string, params: Sent) => {
        const answer = await update(resource, params)
        if (String(params.id) === "7") {
          onServer.current = answer.data as Probe
        }
        return answer
      }) as DataProvider["update"],
    }),
    getRevisions: () =>
      Promise.resolve({
        data: [2, 1].map((revision_no) => ({
          revision_no,
          created_at: "2026-12-20T10:00:00Z",
          reason: "update",
          actor: { kind: "system" },
        })),
        total: 2,
      }),
    getRevisionFields: (_resource: string, params: { revisionNo: number }) =>
      revisionAnswer().then(() => ({
        data: {
          revision_no: params.revisionNo,
          fields: [{ name: "title", value: "Régi cím", purged_ids: [] }],
        },
      })),
    getActivity: () => Promise.resolve({ data: [], total: 0 }),
  }
  const admin = (
    <CoreAdmin
      dataProvider={dataProvider}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      layout={layout}
    >
      <Resource name={RESOURCE} list={list} edit={page} create={create} />
    </CoreAdmin>
  )
  const router = createMemoryRouter([{ path: "/*", element: admin }], {
    initialEntries: [ADDRESS],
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

/** Record 7 as the server holds it. */
const onServer: { current: Probe } = { current: RECORD }

/** What a revision's fields wait for; nothing by default. */
let revisionAnswer: () => Promise<void> = () => Promise.resolve()

/** The ways to save that lead to another page, and where each leads. */
const LEADING_AWAY = [
  ["„Mentés és vissza”", save_and_back, `/${RESOURCE}`, LIST],
  ["Enter in an input", undefined, `/${RESOURCE}`, LIST],
  ["„Mentés és új”", save_and_new, `/${RESOURCE}/create`, CREATE_PAGE],
] as const

/**
 * Saves the form, whose title has the focus.
 *
 * @param name - the button; Enter without one.
 */
async function save(name: string | undefined): Promise<void> {
  if (name === undefined) {
    await userEvent.type(await titleField(), "{Enter}")
  } else {
    await userEvent.click(button(name))
  }
}

/** The values that each save sent. */
const sentTitles = () => update.mock.calls.map(([, { data }]) => data.title)

/** Expects a form that takes input and whose buttons work. */
async function expectOpen(): Promise<void> {
  expect((await titleField()).closest('[aria-busy="true"]')).toBeNull()
  for (const name of SAVE_BUTTONS) {
    expect(button(name)).toBeEnabled()
  }
}

beforeEach(() => {
  update.mockReset()
  formOpened.mockReset()
  onServer.current = RECORD
  revisionAnswer = () => Promise.resolve()
})

afterEach(() => {
  onlineManager.setOnline(true)
})

describe("an edit form after the answer, while the next page is on its way", () => {
  it.each(LEADING_AWAY)(
    "takes nothing that would be lost, and is saved once: %s",
    async (_way, name, path, page) => {
      update.mockResolvedValue(stored())
      const { address, showNextPage } = mount()
      await titleField()
      const closed = watch(button(save_and_edit))
      await save(name)
      await waitFor(() => {
        expect(address()).toBe(path)
      })
      await settled()

      // The gap: the address is the next page's, and the form is still here.
      expect(await titleField()).toBeVisible()
      await userEvent.type(await titleField(), "nap")
      expect(await titleField()).toHaveValue("Sport")
      await changeEveryInput()
      await expectUnchanged()
      await saveAgainEveryWay()
      expect(update).toHaveBeenCalledTimes(1)
      // Never given back, not even for the moment after the answer.
      expect(closed.slice(closed.indexOf(true))).not.toContain(false)

      await showNextPage()
      expect(await screen.findByText(page)).toBeInTheDocument()
      expect(screen.queryByRole("textbox")).toBeNull()
      expect(update).toHaveBeenCalledTimes(1)
      // The form for an editor who goes back never came up.
      expect(formOpened).toHaveBeenCalledTimes(1)
    }
  )

  it("keeps the cursor and the form, and tells a screen reader that it is at work", async () => {
    update.mockResolvedValue(stored())
    const { address } = mount()
    const field = await titleField()
    expect(field.closest('[aria-busy="true"]')).toBeNull()
    await save(undefined)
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

  it.each([
    ["a step back", -1],
    ["the record's address again", ADDRESS],
  ] as const)(
    "opens a form of the stored record for an editor who goes back: %s",
    async (_way, to) => {
      update
        .mockResolvedValueOnce(stored("Sportnap"))
        .mockResolvedValueOnce(stored("Sportnapok", "3"))
      const { address, navigate, showNextPage } = mount()
      const saved = await titleField()
      // The server trims it.
      await userEvent.type(saved, "nap ")
      await save(undefined)
      await waitFor(() => {
        expect(address()).toBe(`/${RESOURCE}`)
      })
      await settled()
      // The saved form, for as long as the next page is on its way.
      expect(await titleField()).toBe(saved)

      await navigate(to)
      expect(address()).toBe(ADDRESS)
      await settled()
      // Also once the page that nobody waits for any more has loaded.
      await showNextPage()
      const next = await titleField()
      await expectOpen()
      expect(next).toHaveValue("Sportnap")
      await userEvent.type(next, "ok")
      expect(next).toHaveValue("Sportnapok")
      await save(save_and_back)
      expect(await screen.findByText(LIST)).toBeInTheDocument()
      expect(sentTitles()).toEqual(["Sportnap ", "Sportnapok"])
      // Based on the version that the first save stored.
      expect(update.mock.calls[1]?.[1].data).toMatchObject({ version: "2" })
    }
  )

  it("leaves with „Mégse”", async () => {
    update.mockResolvedValue(stored())
    const { address } = mount()
    await titleField()
    await save(save_and_new)
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}/create`)
    })
    await settled()
    await userEvent.click(button(hu.ra.action.cancel))
    expect(address()).toBe(`/${RESOURCE}`)
  })
})

describe("an edit form before the answer to a save that leads away", () => {
  it.each(LEADING_AWAY)(
    "takes nothing that would be lost, and is saved once: %s",
    async (_way, name, path) => {
      const answer = held<Answer>()
      update.mockReturnValue(answer.promise)
      const { address } = mount()
      const field = await titleField()
      await save(name)
      await userEvent.type(field, "nap")
      expect(field).toHaveValue("Sport")
      await changeEveryInput()
      await expectUnchanged()
      await saveAgainEveryWay()
      expect(update).toHaveBeenCalledTimes(1)
      expect(address()).toBe(ADDRESS)
      answer.letGo(stored())
      await waitFor(() => {
        expect(address()).toBe(path)
      })
      expect(update).toHaveBeenCalledTimes(1)
    }
  )

  it("is saved once when two buttons are pressed before React has rendered", async () => {
    update.mockReturnValue(held<Answer>().promise)
    mount()
    await titleField()
    act(() => {
      button(save_and_new).click()
      button(save_and_back).click()
    })
    await settled()
    expect(update).toHaveBeenCalledTimes(1)
  })

  it("lets the editor go, who comes back to a form that works", async () => {
    const answer = held<Answer>()
    update
      .mockReturnValueOnce(answer.promise)
      .mockResolvedValueOnce(stored("Sportnapok", "3"))
    const { address, navigate, showNextPage } = mount()
    await userEvent.type(await titleField(), "nap")
    await save(save_and_back)
    await showNextPage()
    await navigate(`/${RESOURCE}`)
    expect(await screen.findByText(LIST)).toBeInTheDocument()
    await navigate(ADDRESS)
    const next = await titleField()
    await expectOpen()
    answer.letGo(stored("Sportnap"))
    await waitFor(() => {
      expect(next).toHaveValue("Sportnap")
    })
    // The answer calls nobody away.
    expect(address()).toBe(ADDRESS)
    await userEvent.type(next, "ok")
    expect(next).toHaveValue("Sportnapok")
  })

  it("leaves the form of another record alone, which the page shows meanwhile", async () => {
    const answer = held<Answer>()
    update.mockReturnValueOnce(answer.promise)
    const { address, navigate } = mount()
    await titleField()
    await save(save_and_back)
    await navigate(`/${RESOURCE}/8`)
    await waitFor(async () => {
      expect(await titleField()).toHaveValue("Kirándulás")
    })
    await expectOpen()
    const other = await titleField()
    await userEvent.type(other, " Egerbe")
    answer.letGo(stored())
    await settled()
    expect(address()).toBe(`/${RESOURCE}/8`)
    expect(await titleField()).toBe(other)
    expect(other).toHaveValue("Kirándulás Egerbe")
  })
})

describe("an edit form after a refused save that leads away", () => {
  beforeEach(() => {
    // ra-core logs every rejected save.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
  })

  it.each(LEADING_AWAY)(
    "works again at once, with everything typed before the press and the cursor where it was: %s",
    async (_way, name, path) => {
      const answer = held<Answer>()
      update.mockReturnValueOnce(answer.promise).mockResolvedValueOnce(stored())
      const { address } = mount()
      const field = await titleField()
      await userEvent.type(field, "nap")
      if (name === undefined) {
        await userEvent.keyboard("{Enter}")
      } else {
        // Without the focus, as assistive technology presses it.
        press(name)
      }
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(1)
      })
      await userEvent.keyboard("elveszett")
      answer.refuse(
        new HttpError("refused", 422, {
          errors: { title: hu.ra.validation.required },
        })
      )
      expect(await screen.findByText(hu.ra.validation.required)).toBeVisible()
      await settled()
      expect(field).toHaveValue("Sportnap")
      expect(field).toHaveFocus()
      await expectOpen()

      await userEvent.keyboard("ok")
      await userEvent.click(featuredSwitch())
      await userEvent.click(calendarButton())
      await userEvent.click(
        within(await screen.findByRole("dialog")).getByRole("button", {
          name: "2026. október 25., vasárnap",
        })
      )
      act(() => {
        popup().focus()
      })
      await userEvent.keyboard(" ")
      await userEvent.click(button(name ?? save_and_back))
      await waitFor(() => {
        expect(address()).toBe(path)
      })
      expect(update).toHaveBeenCalledTimes(2)
      expect(update.mock.lastCall?.[1].data).toMatchObject({
        title: "Sportnapok",
        date: "2026-10-25",
        featured: true,
        color: "leütve",
      })
    }
  )

  it.each([
    ["that no input shows", () => new HttpError("errors.forbidden", 403)],
    [
      "of a lost connection",
      () => new HttpError("ra.notification.http_error", 0),
    ],
  ])("works again after a refusal %s", async (_kind, refusal) => {
    update.mockRejectedValueOnce(refusal()).mockResolvedValueOnce(stored())
    const { address } = mount()
    await userEvent.type(await titleField(), "nap")
    await save(save_and_back)
    await settled()
    expect(update).toHaveBeenCalledTimes(1)
    await expectOpen()
    await userEvent.type(await titleField(), "ok")
    await save(save_and_back)
    await waitFor(() => {
      expect(address()).toBe(`/${RESOURCE}`)
    })
    expect(sentTitles()).toEqual(["Sportnap", "Sportnapok"])
  })

  it("works again at once when the browser is offline, and sends nothing later", async () => {
    update.mockRejectedValue(new HttpError("ra.notification.http_error", 0))
    mount()
    await userEvent.type(await titleField(), "nap")
    onlineManager.setOnline(false)
    await save(save_and_back)
    await settled()
    await expectOpen()
    await userEvent.type(await titleField(), "ok")
    expect(await titleField()).toHaveValue("Sportnapok")
    act(() => {
      onlineManager.setOnline(true)
    })
    await settled()
    expect(update).toHaveBeenCalledTimes(1)
  })

  it.each([
    ["leads away again", save_and_back, true],
    ["stays again", save_and_edit, false],
  ])(
    "opens for the notice of a newer version, whose „Mentés így is” %s",
    async (_way, name, leadsAway) => {
      const answer = held<Answer>()
      update
        .mockRejectedValueOnce(recordChanged())
        .mockReturnValueOnce(answer.promise)
      const { address } = mount()
      const field = await titleField()
      await userEvent.type(field, "nap")
      await save(name)
      const saveOver = await screen.findByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
      await expectOpen()
      await userEvent.type(field, "ok")
      expect(field).toHaveValue("Sportnapok")

      await userEvent.click(saveOver)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(2)
      })
      expect(readSaveBasis(update.mock.lastCall?.[1].data)).toEqual({
        version: "1",
        overwrite: true,
      })
      await userEvent.type(field, "ra")
      expect(field).toHaveValue(leadsAway ? "Sportnapok" : "Sportnapokra")
      answer.letGo(stored("Sportnapok"))
      await waitFor(() => {
        expect(
          screen.queryByRole("button", {
            name: hu.app.form.stale_save.overwrite,
          })
        ).toBeNull()
      })
      await settled()
      expect(address()).toBe(leadsAway ? `/${RESOURCE}` : ADDRESS)
      expect(field).toHaveValue(leadsAway ? "Sportnapok" : "Sportnapokra")
    }
  )
})

describe("an edit form whose save stays on its page", () => {
  it.each([
    ["„Mentés és szerkesztés”", save_and_edit, false],
    ["„Mentés” of a form edited in place", save_in_place, true],
  ])(
    "never closes, and keeps what is typed during the save: %s",
    async (_way, name, inPlace) => {
      const answer = held<Answer>()
      update
        .mockReturnValueOnce(answer.promise)
        .mockResolvedValueOnce(stored("Sportnapok", "3"))
      const { address } = mount({ inPlace })
      const field = await titleField()
      await userEvent.type(field, "nap ")
      const busy = watch(field)
      press(name)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(1)
      })
      expect(field.closest('[aria-busy="true"]')).toBeNull()
      await userEvent.type(field, "{Backspace}ok")
      await userEvent.click(featuredSwitch())
      act(() => {
        popup().focus()
      })
      await userEvent.keyboard(" ")
      expect(field).toHaveValue("Sportnapok")
      answer.letGo(stored("Sportnap"))
      await waitFor(() => {
        expect(button(name)).toBeEnabled()
      })
      await settled()

      expect(address()).toBe(ADDRESS)
      expect(await titleField()).toBe(field)
      expect(field.closest('[aria-busy="true"]')).toBeNull()
      expect(busy).not.toContain(true)
      expect(field).toHaveValue("Sportnapok")
      expect(featuredSwitch()).toBeChecked()
      expect(popup()).toHaveTextContent("leütve")
      // One form, all the time.
      expect(formOpened).toHaveBeenCalledTimes(1)

      press(name)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(2)
      })
      expect(update.mock.lastCall?.[1].data).toMatchObject({
        title: "Sportnapok",
        featured: true,
        color: "leütve",
      })
    }
  )

  it("closes for the next save, which leads away", async () => {
    const answer = held<Answer>()
    update.mockResolvedValueOnce(stored()).mockReturnValueOnce(answer.promise)
    mount()
    const field = await titleField()
    await save(save_and_edit)
    await settled()
    await userEvent.type(field, "nap")
    await save(save_and_back)
    await userEvent.type(field, "ok")
    expect(field).toHaveValue("Sportnap")
    expect(update).toHaveBeenCalledTimes(2)
  })
})

describe("the history panel under an edit form whose save leads away", () => {
  /** The name of the button that loads revision 1. */
  const LOAD_FIRST = hu.history.revert.action_for.replace("%{number}", "1")

  /** Opens the panel, whose first revision can be loaded then. */
  async function openHistory(): Promise<HTMLElement> {
    await titleField()
    await userEvent.click(button(hu.history.title))
    return screen.findByRole("button", { name: LOAD_FIRST })
  }

  it("loads no revision into the form, and takes none back", async () => {
    const answer = held<Answer>()
    update.mockReturnValue(answer.promise)
    mount()
    const load = await openHistory()
    await userEvent.click(load)
    const field = await titleField()
    await waitFor(() => {
      expect(field).toHaveValue("Régi cím")
    })
    await save(save_and_back)
    expect(update).toHaveBeenCalledTimes(1)
    press(hu.history.revert.undo)
    expect(field).toHaveValue("Régi cím")
    expect(load).toBeDisabled()
  })

  it("loads none that the server answers after the press", async () => {
    const answer = held<Answer>()
    const revision = held<void>()
    revisionAnswer = () => revision.promise
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    update.mockReturnValueOnce(answer.promise)
    mount()
    const load = await openHistory()
    await userEvent.click(load)
    const field = await titleField()
    await save(save_and_back)
    revision.letGo()
    await settled()
    await settled()
    expect(field).toHaveValue("Sport")
    answer.refuse(new HttpError("errors.forbidden", 403))
    await waitFor(() => {
      expect(load).toBeEnabled()
    })
    revisionAnswer = () => Promise.resolve()
    await userEvent.click(load)
    await waitFor(() => {
      expect(field).toHaveValue("Régi cím")
    })
  })
})

describe("the question about unsaved changes", () => {
  it("is not asked because the form is closed", async () => {
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false)
    update.mockReturnValue(held<Answer>().promise)
    const { address, navigate } = mount()
    await userEvent.type(await titleField(), "nap")
    await save(save_and_back)
    const closingTheTab = new Event("beforeunload", { cancelable: true })
    window.dispatchEvent(closingTheTab)
    expect(closingTheTab.defaultPrevented).toBe(false)
    await navigate(`/${RESOURCE}`)
    expect(address()).toBe(`/${RESOURCE}`)
    expect(confirm).not.toHaveBeenCalled()
  })

  it("is asked in a form that asks it, before a save and after a refused one", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false)
    update.mockRejectedValue(
      new HttpError("refused", 422, {
        errors: { title: hu.ra.validation.required },
      })
    )
    const { address, navigate } = mount({ warns: true })
    await userEvent.type(await titleField(), "nap")
    await navigate(`/${RESOURCE}`)
    await settled()
    expect(confirm).toHaveBeenCalledTimes(1)
    expect(address()).toBe(ADDRESS)
    await save(save_and_back)
    expect(await screen.findByText(hu.ra.validation.required)).toBeVisible()
    await navigate(`/${RESOURCE}`)
    await settled()
    expect(confirm).toHaveBeenCalledTimes(2)
    expect(address()).toBe(ADDRESS)
    expect(await titleField()).toHaveValue("Sportnap")
  })
})
