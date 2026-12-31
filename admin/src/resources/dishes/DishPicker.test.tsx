/**
 * The dish picker of a canteen day's slot (parity CAN-03, DSH-03; ADR 0018
 * §4.3) over a stub data provider: what it asks the server for the slot's
 * course and the typed term, how it shows the answer's groups with each
 * dish's usage count and, for a repeated name, the last day, what it gives
 * its holder, the inline create „Új étel” with its refusals and its late
 * answers, and how it shows a dish in the trash; what the week editor's grid
 * adds to a slot, its keyboard (whose pure rules `slot-keys.test.ts` tests)
 * and its course under the label; and its pure helpers. In the single-day form
 * it is tested in `canteen-days/CanteenDayForm.test.tsx`, in the week editor in
 * `canteen-weeks/CanteenWeekPage.test.tsx`, in both when the session ends in
 * `dish-picker-session.test.tsx`, and in a browser in
 * `e2e/canteen-day-form.spec.ts` and `e2e/canteen-week-keyboard.spec.ts`.
 * The rules are the server's (`tests/requests/admin_dish_picker.rs`).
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
  CoreAdminContext,
  Form,
  HttpError,
  ResourceContextProvider,
  testDataProvider,
  type GetManyParams,
} from "ra-core"
import { useState } from "react"
import { describe, expect, it, vi } from "vitest"

import { keyMessage, refusalError } from "@/api/error-envelope"
import type { DishCourse } from "@/bindings/DishCourse"
import type { DishPickerResponse } from "@/bindings/DishPickerResponse"
import type { DishResponse } from "@/bindings/DishResponse"
import type {
  DishInPickerParams,
  DishPickerParams,
} from "@/data-provider/dish-picker-methods"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { fadePopupsForever } from "@/test/fading-popups"
import { overtakenRead } from "@/test/overtaken-read"
import { held, settled } from "@/test/saved-form"

import {
  DishPickerControl,
  PICKER_LIMIT,
  createFailure,
  entryKey,
  extraEntries,
  hasExactName,
  shownGroups,
  slotCourse,
  type DishPickerControlProps,
} from "./DishPicker"

const { picker } = hu.app.form
const own = hu.resources.dishes.picker
const courses = hu.enums.dish_course

/** The version of every invented dish. */
const V = "2026-12-01T08:00:00Z"

/** The invented live dishes that the slot's names are read from. */
const DISHES: readonly DishResponse[] = [
  { id: 3, name: "Gulyásleves", course: "soup", version: V },
  { id: 8, name: "Rántott sajt", course: "main_dish", version: V },
  { id: 9, name: "Palacsinta", course: "dessert", version: V },
  { id: 10, name: "Palacsinta", course: "dessert", version: V },
]

/**
 * An answer for a main dish's slot: two groups, the slot's course first,
 * with a name that two desserts share.
 */
const ANSWER: DishPickerResponse = {
  groups: [
    {
      course: "main_dish",
      dishes: [
        {
          id: 8,
          name: "Rántott sajt",
          days: 12,
          last_used: null,
          exact: false,
        },
      ],
    },
    {
      course: "dessert",
      dishes: [
        {
          id: 9,
          name: "Palacsinta",
          days: 5,
          last_used: "2026-11-30",
          exact: false,
        },
        { id: 10, name: "Palacsinta", days: 0, last_used: null, exact: false },
      ],
    },
  ],
}

/** An answer that matches nothing. */
const NOTHING: DishPickerResponse = { groups: [] }

/**
 * Fills a message of `hu.ts`.
 *
 * @param message - the message with its `%{name}` placeholders.
 * @param values - the values, by name.
 * @returns the message as the screen shows it.
 */
const fill = (message: string, values: Record<string, string | number>) =>
  message.replace(/%\{(\w+)\}/g, (_, name: string) => String(values[name]))

/** The stubs of the picker's two methods and of the slot's read. */
interface PickerStubs {
  /** Answers a read of the picker. */
  readonly getDishPicker?: (
    params: DishPickerParams
  ) => Promise<{ data: DishPickerResponse }>
  /** Answers an inline create. */
  readonly createDishInPicker?: (
    params: DishInPickerParams
  ) => Promise<{ data: DishResponse }>
  /** The live dishes, whose names `getMany` answers. */
  readonly dishes?: readonly DishResponse[]
  /**
   * Answers the read of the slot's dish by its id (`getMany`); by default
   * from `dishes`, at once.
   */
  readonly getMany?: (
    ids: readonly unknown[]
  ) => Promise<{ data: readonly DishResponse[] }>
}

/**
 * Mounts ra-core's form with one {@link DishPickerControl} whose value a
 * component outside it holds, as `canteen-days/DishSlotsInput.tsx` holds its
 * three slots.
 *
 * @param initial - the slot's value at the start.
 * @param stubs - the picker's answers: by default {@link ANSWER} to every
 *   read, a create that the test does not expect, and {@link DISHES} as the
 *   live dishes, which the slot's read answers at once.
 * @param defaultCourse - the slot's own course.
 * @param grid - what the week editor's grid asks of its slots; by default
 *   nothing, as the single-day form.
 * @returns the stubs that the control called, its callbacks' stubs, and the
 *   query client.
 */
function mount(
  initial: number | null,
  {
    getDishPicker = () => Promise.resolve({ data: ANSWER }),
    createDishInPicker = () => Promise.reject(new Error("unexpected create")),
    dishes = DISHES,
    getMany = (ids) =>
      Promise.resolve({ data: dishes.filter(({ id }) => ids.includes(id)) }),
  }: PickerStubs = {},
  defaultCourse: DishCourse = "main_dish",
  grid: Pick<DishPickerControlProps, "keyboardEntry" | "showCourse"> = {}
) {
  const read = vi.fn((_resource: string, params: DishPickerParams) =>
    getDishPicker(params)
  )
  const create = vi.fn((_resource: string, params: DishInPickerParams) =>
    createDishInPicker(params)
  )
  const onChange = vi.fn()
  const buttonRef = vi.fn()
  /** The holder of the value: the control only reports a change. */
  function Holder() {
    const [value, setValue] = useState<number | null>(initial)
    return (
      <DishPickerControl
        id="slot-1"
        name="dish_ids.1"
        source="dish_ids.1"
        label="resources.canteen_days.slots.second"
        value={value}
        defaultCourse={defaultCourse}
        onChange={(next) => {
          onChange(next)
          setValue(next)
        }}
        buttonRef={buttonRef}
        {...grid}
      />
    )
  }
  const queryClient = createAdminQueryClient()
  queryClient.setDefaultOptions({ queries: { retry: false } })
  render(
    <CoreAdminContext
      dataProvider={testDataProvider({
        getMany: ((_resource: string, { ids }: GetManyParams) =>
          getMany(ids)) as never,
        getDishPicker: read,
        createDishInPicker: create,
      })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      queryClient={queryClient}
    >
      <ResourceContextProvider value="canteen_days">
        <Form record={{ id: 7 }} onSubmit={() => undefined}>
          <Holder />
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return { read, create, onChange, buttonRef, queryClient }
}

/**
 * The slot's button.
 *
 * @param action - what it says.
 * @returns the button.
 */
const opener = (action: string) =>
  screen.getByRole("button", {
    name: `${hu.resources.canteen_days.slots.second} ${action}`,
  })

/** The search box of the open popup. */
const searchBox = () => screen.findByRole("combobox", { name: picker.search })

/** The names of the options of the open popup, as a screen reader reads them. */
const optionNames = () =>
  screen.queryAllByRole("option").map((option) => option.textContent)

/** The name of the dish that the slot shows. */
const shown = () =>
  screen.queryAllByRole("listitem").map((item) => item.textContent)

/** Waits until the open search has answered what the search box holds. */
const answered = () =>
  waitFor(() => {
    expect(
      screen.getByRole("listbox", { name: picker.offered })
    ).toHaveAttribute("aria-busy", "false")
  })

/** The props with which the week editor's grid mounts its slots. */
const GRID = { keyboardEntry: true, showCourse: true } as const

/** The two ways in which a slot is mounted: the grid's, and the form's. */
const SLOTS = [
  { where: "the week editor's grid", grid: GRID },
  { where: "the single-day form", grid: {} },
] as const

describe("the dish picker's answer", () => {
  it("asks for the slot's course with an empty term, and shows each group under its course with the usage counts", async () => {
    const { read } = mount(null)
    await userEvent.click(opener(picker.choose))
    const main = await screen.findByRole("group", { name: courses.main_dish })
    expect(
      within(main)
        .getAllByRole("option")
        .map((option) => option.textContent)
    ).toEqual([`Rántott sajt ${fill(own.usage, { days: 12 })}`])
    // The repeated name shows its last day, written as ADR 0021 §5 has it,
    // and a dish that no day uses says so.
    expect(
      within(screen.getByRole("group", { name: courses.dessert }))
        .getAllByRole("option")
        .map((option) => option.textContent)
    ).toEqual([
      `Palacsinta ${fill(own.usage_last, { days: 5, day: "2026. 11. 30." })}`,
      `Palacsinta ${fill(own.usage, { days: 0 })}`,
    ])
    expect(read).toHaveBeenCalledWith(
      "dishes",
      expect.objectContaining({ term: "", course: "main_dish" })
    )
    expect(screen.getByRole("radio", { name: courses.main_dish })).toBeChecked()
    expect(screen.getByRole("status")).toHaveTextContent("")
  })

  it("asks again with the typed term once the typing rests, and with the course that the editor switches to", async () => {
    const { read } = mount(null)
    await userEvent.click(opener(picker.choose))
    await userEvent.type(await searchBox(), "  sajt ")
    await waitFor(() => {
      expect(read).toHaveBeenLastCalledWith(
        "dishes",
        expect.objectContaining({ term: "sajt", course: "main_dish" })
      )
    })
    await userEvent.click(screen.getByRole("radio", { name: courses.dessert }))
    await waitFor(() => {
      expect(read).toHaveBeenLastCalledWith(
        "dishes",
        expect.objectContaining({ term: "sajt", course: "dessert" })
      )
    })
    expect(screen.getByRole("radio", { name: courses.dessert })).toBeChecked()
  })

  it("marks the list as busy until the server has answered for the search box's term, before the first answer too", async () => {
    const answers = new Map<string, () => void>()
    mount(null, {
      getDishPicker: ({ term }) =>
        new Promise((resolve) => {
          answers.set(term, () => {
            resolve({ data: ANSWER })
          })
        }),
    })
    await userEvent.click(opener(picker.choose))
    const list = await screen.findByRole("listbox", { name: picker.offered })
    expect(list).toHaveAttribute("aria-busy", "true")
    await userEvent.type(await searchBox(), "sajt")
    await waitFor(() => {
      expect(answers.has("sajt")).toBe(true)
    })
    expect(list).toHaveAttribute("aria-busy", "true")
    answers.get("sajt")?.()
    await answered()
    expect(optionNames()).toContain("Rántott sajt 12 napon")
  })

  it("says when the server sent as many dishes as it sends at most, and when it found nothing", async () => {
    const many: DishPickerResponse = {
      groups: [
        {
          course: "main_dish",
          dishes: Array.from({ length: PICKER_LIMIT }, (_, index) => ({
            id: index + 20,
            name: `Étel ${String(index)}`,
            days: 1,
            last_used: null,
            exact: false,
          })),
        },
      ],
    }
    mount(null, {
      getDishPicker: ({ term }) =>
        Promise.resolve({ data: term === "" ? many : NOTHING }),
    })
    await userEvent.click(opener(picker.choose))
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(own.limit)
    })
    expect(screen.getAllByRole("option")).toHaveLength(PICKER_LIMIT)
    await userEvent.type(await searchBox(), "x")
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(picker.no_match)
    })
  })

  it("says when the read failed, and offers nothing", async () => {
    mount(null, {
      getDishPicker: () => Promise.reject(new HttpError("boom", 500)),
    })
    // ra-core logs the rejected read, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await userEvent.click(opener(picker.choose))
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(picker.failed)
    })
    expect(optionNames()).toEqual([])
  })
})

describe("choosing a dish", () => {
  it("gives the holder the dish with Enter, closes, and takes the dish's course for the slot", async () => {
    const { onChange } = mount(null)
    await userEvent.click(opener(picker.choose))
    await screen.findByRole("group", { name: courses.dessert })
    await userEvent.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}{ArrowUp}")
    await userEvent.keyboard("{Enter}")
    expect(onChange).toHaveBeenLastCalledWith(9)
    await waitFor(() => {
      expect(shown()).toEqual(["Palacsinta"])
    })
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
    await userEvent.click(opener(picker.replace))
    await searchBox()
    expect(screen.getByRole("radio", { name: courses.dessert })).toBeChecked()
    expect(
      screen.getByRole("option", { name: /^Palacsinta .*2026\. 11\. 30\./ })
    ).toHaveAttribute("aria-selected", "true")
  })

  it.each(SLOTS)(
    "picks once in $where however long Enter is held, and does not open the search again",
    async ({ grid }) => {
      const user = userEvent.setup()
      const { onChange } = mount(null, {}, "main_dish", grid)
      await user.click(opener(picker.choose))
      await searchBox()
      await answered()
      // The second entry, so that a second pick, of the first one, shows.
      await user.keyboard("{ArrowDown}{Enter>8/}")
      expect(onChange.mock.calls).toEqual([[9]])
      expect(opener(picker.replace)).toHaveFocus()
      expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
    }
  )

  it.each(SLOTS)(
    "only opens the search in $where when Enter is held on the slot's button",
    async ({ grid }) => {
      const user = userEvent.setup()
      const { onChange } = mount(null, {}, "main_dish", grid)
      opener(picker.choose).focus()
      await user.keyboard("{Enter>8}")
      await waitFor(() => {
        expect(screen.getByRole("combobox")).toHaveFocus()
      })
      await answered()
      // Still held down, now in the search box. By hand: user-event starts
      // each of its calls with a press that is no repeat.
      const search = screen.getByRole("combobox")
      fireEvent.keyDown(search, { key: "Enter", repeat: true })
      fireEvent.keyDown(search, { key: "Enter", repeat: true })
      expect(onChange).not.toHaveBeenCalled()
      expect(search).toHaveFocus()
      // The next press of its own picks.
      await user.keyboard("{/Enter}{Enter}")
      expect(onChange.mock.calls).toEqual([[8]])
    }
  )

  it("chooses nothing from the answer to an earlier term", async () => {
    const { onChange } = mount(null)
    await userEvent.click(opener(picker.choose))
    await screen.findByRole("group", { name: courses.main_dish })
    await userEvent.type(await searchBox(), "z{Enter}")
    expect(onChange).not.toHaveBeenCalled()
  })

  it("takes the dish off, and gives the focus to its button", async () => {
    const { onChange, buttonRef } = mount(8)
    await waitFor(() => {
      expect(shown()).toEqual(["Rántott sajt"])
    })
    expect(buttonRef).toHaveBeenCalledWith(opener(picker.replace))
    await userEvent.click(
      screen.getByRole("button", {
        name: fill(picker.remove, { name: "Rántott sajt" }),
      })
    )
    expect(onChange).toHaveBeenLastCalledWith(null)
    expect(shown()).toEqual([])
    expect(opener(picker.choose)).toHaveFocus()
  })

  it("shows a dish of the slot that went to the trash, marked", async () => {
    mount(42)
    await waitFor(() => {
      expect(shown()).toEqual([fill(picker.unavailable, { name: "#42" })])
    })
  })
})

describe("a popup that fades out", () => {
  it.each(SLOTS)(
    "has given the focus back to the button of $where already, after Enter, a click and Escape",
    async ({ grid }) => {
      fadePopupsForever()
      const user = userEvent.setup()
      const { onChange } = mount(null, {}, "main_dish", grid)
      await user.click(opener(picker.choose))
      await searchBox()
      await answered()
      await user.keyboard("{Enter}")
      expect(onChange).toHaveBeenLastCalledWith(8)
      // The popup is still there, and no longer holds the focus.
      expect(screen.getByRole("combobox")).toBeInTheDocument()
      expect(opener(picker.replace)).toHaveFocus()

      await user.click(opener(picker.replace))
      await waitFor(() => {
        expect(screen.getByRole("combobox")).toHaveFocus()
      })
      await answered()
      await user.click(
        screen.getByRole("option", { name: /^Palacsinta .*2026\./ })
      )
      expect(onChange).toHaveBeenLastCalledWith(9)
      expect(screen.getByRole("combobox")).toBeInTheDocument()
      expect(opener(picker.replace)).toHaveFocus()

      await user.keyboard("{Enter}")
      await waitFor(() => {
        expect(screen.getByRole("combobox")).toHaveFocus()
      })
      await user.keyboard("{Escape}")
      expect(screen.getByRole("combobox")).toBeInTheDocument()
      expect(opener(picker.replace)).toHaveFocus()
      expect(onChange).toHaveBeenCalledTimes(2)
    }
  )

  it("leaves the focus where the editor has moved it when an inline create is answered later", async () => {
    fadePopupsForever()
    const user = userEvent.setup()
    let answer: () => void = () => undefined
    const { onChange } = mount(
      null,
      {
        getDishPicker: ({ term }) =>
          Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
        createDishInPicker: ({ name, course }) =>
          new Promise((resolve) => {
            answer = () => {
              resolve({ data: { id: 34, name, course, version: V } })
            }
          }),
      },
      "main_dish",
      GRID
    )
    const elsewhere = document.createElement("button")
    document.body.append(elsewhere)
    try {
      opener(picker.choose).focus()
      await user.keyboard("Lecsó")
      await screen.findByRole("option", {
        name: fill(own.create, { name: "Lecsó" }),
      })
      await user.keyboard("{Enter}")
      elsewhere.focus()
      answer()
      await waitFor(() => {
        expect(onChange).toHaveBeenLastCalledWith(34)
      })
      expect(elsewhere).toHaveFocus()
    } finally {
      elsewhere.remove()
    }
  })
})

describe("a slot of the week editor's grid (ADR 0018 §4.2)", () => {
  it.each([
    { keys: "typed without a pause between the keys", delay: null },
    { keys: "typed one after another", delay: 20 },
  ])(
    "opens the search with the characters on the slot's button, $keys, and picks with Enter",
    async ({ delay }) => {
      const user = userEvent.setup({ delay })
      const { read, onChange } = mount(null, {}, "main_dish", GRID)
      await user.tab()
      expect(opener(picker.choose)).toHaveFocus()
      // With a space, which would press the button of a closed slot.
      await user.keyboard("r sajt")
      const search = await searchBox()
      await waitFor(() => {
        expect(search).toHaveFocus()
      })
      expect(search).toHaveValue("r sajt")
      // The caret stands after them, so that the typing goes on.
      expect((search as HTMLInputElement).selectionStart).toBe(6)
      await waitFor(() => {
        expect(read).toHaveBeenLastCalledWith(
          "dishes",
          expect.objectContaining({ term: "r sajt", course: "main_dish" })
        )
      })
      await waitFor(() => {
        expect(
          screen.getByRole("listbox", { name: picker.offered })
        ).toHaveAttribute("aria-busy", "false")
      })
      await user.keyboard("{Enter}")
      expect(onChange).toHaveBeenLastCalledWith(8)
      // The focus is back on the slot, from which Tab goes on.
      await waitFor(() => {
        expect(opener(picker.replace)).toHaveFocus()
      })
      expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
    }
  )

  it("starts each opening afresh: empty with Enter, with the character alone when typed", async () => {
    const user = userEvent.setup()
    mount(null, {}, "main_dish", GRID)
    await user.tab()
    await user.keyboard("sajt")
    expect(await searchBox()).toHaveValue("sajt")
    await user.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
    })
    expect(opener(picker.choose)).toHaveFocus()
    await user.keyboard("{Enter}")
    expect(await searchBox()).toHaveValue("")
    await user.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
    })
    await user.keyboard("p")
    expect(await searchBox()).toHaveValue("p")
  })

  it("asks the server for the typed characters at once, never for all dishes first", async () => {
    const user = userEvent.setup()
    const { read } = mount(null, {}, "main_dish", GRID)
    await user.tab()
    await user.keyboard("s")
    await waitFor(() => {
      expect(read).toHaveBeenCalled()
    })
    await answered()
    expect(read.mock.calls.map(([, { term }]) => term)).toEqual(["s"])
  })

  it("goes on with the open search when a character is typed on its button, and gives the search box the focus at once", async () => {
    const user = userEvent.setup()
    mount(null, {}, "main_dish", GRID)
    await user.tab()
    await user.keyboard("r")
    const search = await searchBox()
    await waitFor(() => {
      expect(search).toHaveFocus()
    })
    // Back on the button, with the popup still open.
    opener(picker.choose).focus()
    await user.keyboard(" ")
    expect(search).toHaveFocus()
    await user.keyboard("s")
    expect(search).toHaveValue("r s")
  })

  it.each([
    { shortcut: "Ctrl+S", keys: "{Control>}s{/Control}" },
    { shortcut: "Alt+S", keys: "{Alt>}s{/Alt}" },
    { shortcut: "Command+S", keys: "{Meta>}s{/Meta}" },
  ])("leaves $shortcut to the browser", async ({ keys }) => {
    const user = userEvent.setup()
    mount(null, {}, "main_dish", GRID)
    await user.tab()
    // Heard after the slot's own handler: what it left of the key's default.
    const prevented: boolean[] = []
    const listen = (event: Event) => {
      prevented.push(event.defaultPrevented)
    }
    window.addEventListener("keydown", listen)
    try {
      await user.keyboard(keys)
    } finally {
      window.removeEventListener("keydown", listen)
    }
    // The modifier's own press and the letter's.
    expect(prevented).toEqual([false, false])
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
  })

  it("types a character of AltGr, which Windows reports with Ctrl and Alt", async () => {
    const user = userEvent.setup()
    mount(null, {}, "main_dish", GRID)
    await user.tab()
    await user.keyboard("{Control>}{Alt>}{AltGraph>}@")
    expect(await searchBox()).toHaveValue("@")
  })

  it("opens nothing for a key that an input method composes with", async () => {
    mount(null, {}, "main_dish", GRID)
    const button = opener(picker.choose)
    button.focus()
    fireEvent.keyDown(button, { key: "a", isComposing: true })
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
    // The same press without the composition opens the search.
    fireEvent.keyDown(button, { key: "a" })
    expect(await searchBox()).toHaveValue("a")
  })

  it.each(["Delete", "Backspace"])(
    "takes its dish off with %s, whose „×” is no Tab stop, and keeps the focus",
    async (key) => {
      const user = userEvent.setup()
      const { onChange } = mount(8, {}, "main_dish", GRID)
      await waitFor(() => {
        expect(shown()).toEqual(["Rántott sajt"])
      })
      await user.tab()
      expect(opener(picker.replace)).toHaveFocus()
      expect(opener(picker.replace)).toHaveAttribute(
        "aria-keyshortcuts",
        "Delete Backspace"
      )
      await user.keyboard(`{${key}}`)
      expect(onChange).toHaveBeenLastCalledWith(null)
      expect(shown()).toEqual([])
      expect(opener(picker.choose)).toHaveFocus()
      // An empty slot has nothing to take off.
      expect(opener(picker.choose)).not.toHaveAttribute("aria-keyshortcuts")
      await user.keyboard(`{${key}}`)
      expect(onChange).toHaveBeenCalledTimes(1)
      expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
    }
  )

  it("shows its course, which follows the switch in the search and the chosen dish, and is its own again once empty", async () => {
    const user = userEvent.setup()
    mount(null, {}, "soup", GRID)
    const course = (name: string) => fill(own.slot_course, { course: name })
    expect(opener(picker.choose)).toHaveAccessibleDescription(
      course(courses.soup)
    )
    // Two steps to another course: open the slot, choose the course.
    await user.click(opener(picker.choose))
    await user.click(
      await screen.findByRole("radio", { name: courses.main_dish })
    )
    expect(opener(picker.choose)).toHaveAccessibleDescription(
      course(courses.main_dish)
    )
    await user.click(
      await screen.findByRole("option", { name: /^Palacsinta .*2026\./ })
    )
    await waitFor(() => {
      expect(opener(picker.replace)).toHaveAccessibleDescription(
        course(courses.dessert)
      )
    })
    await waitFor(() => {
      expect(opener(picker.replace)).toHaveFocus()
    })
    await user.keyboard("{Delete}")
    expect(opener(picker.choose)).toHaveAccessibleDescription(
      course(courses.soup)
    )
  })

  it("leaves the single-day form's slot as it is: no typing on its button, „×” in the Tab order, no course under its label", async () => {
    const user = userEvent.setup()
    const { onChange } = mount(8)
    await waitFor(() => {
      expect(shown()).toEqual(["Rántott sajt"])
    })
    await user.tab()
    expect(
      screen.getByRole("button", {
        name: fill(picker.remove, { name: "Rántott sajt" }),
      })
    ).toHaveFocus()
    await user.tab()
    const button = opener(picker.replace)
    expect(button).toHaveFocus()
    await user.keyboard("s{Delete}")
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument()
    expect(onChange).not.toHaveBeenCalled()
    expect(button).not.toHaveAttribute("aria-keyshortcuts")
    expect(button).not.toHaveAccessibleDescription()
  })
})

describe("creating a dish in the picker", () => {
  it("offers „Új étel” for a term that matches nothing, creates it in the slot's course and puts it into the slot", async () => {
    const created: DishResponse = {
      id: 31,
      name: "Túrós csusza",
      course: "main_dish",
      version: V,
    }
    const { create, onChange, queryClient } = mount(null, {
      getDishPicker: ({ term }) =>
        Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
      createDishInPicker: () => Promise.resolve({ data: created }),
      dishes: [...DISHES, created],
    })
    // Another page's, which was asked before the create.
    const list = overtakenRead(queryClient, ["dishes", "getList", {}])
    await userEvent.click(opener(picker.choose))
    await screen.findByRole("group", { name: courses.main_dish })
    // Nothing is offered while the term is empty.
    const offerStart = fill(own.create, { name: "" }).trim()
    expect(
      optionNames().filter((name) => name?.startsWith(offerStart))
    ).toEqual([])
    await userEvent.type(await searchBox(), " Túrós csusza ")
    const offer = await screen.findByRole("option", {
      name: fill(own.create, { name: "Túrós csusza" }),
    })
    expect(screen.getByRole("status")).toHaveTextContent(picker.no_match)
    await userEvent.click(offer)
    expect(create).toHaveBeenCalledWith("dishes", {
      name: "Túrós csusza",
      course: "main_dish",
    })
    await waitFor(() => {
      expect(onChange).toHaveBeenLastCalledWith(31)
    })
    expect(shown()).toEqual(["Túrós csusza"])
    await list.expectNewAnswer()
  })

  it.each([
    [
      "before React hears of the first press",
      (option: HTMLElement) => {
        act(() => {
          option.click()
          option.click()
        })
      },
    ],
    [
      "in the popup that fades out",
      async (option: HTMLElement) => {
        await userEvent.click(option)
        await waitFor(() => {
          expect(shown()).toEqual(["Túrós csusza"])
        })
        act(() => {
          option.click()
        })
      },
    ],
  ])(
    "creates the dish once when „Új étel” is pressed twice, %s, and leaves the focus on the slot",
    async (_when, pressTwice) => {
      fadePopupsForever()
      // ra-core would log the refusal of a second create.
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const created: DishResponse = {
        id: 31,
        name: "Túrós csusza",
        course: "main_dish",
        version: V,
      }
      let isCreated = false
      const { create, onChange } = mount(null, {
        getDishPicker: ({ term }) =>
          Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
        createDishInPicker: () => {
          if (isCreated) {
            return Promise.reject(
              refusalError(409, {
                error: "dish.name_taken",
                description: "taken",
                field: "name",
                params: { id: 31, name: "Túrós csusza" },
              })
            )
          }
          isCreated = true
          return Promise.resolve({ data: created })
        },
        dishes: [...DISHES, created],
      })
      await userEvent.click(opener(picker.choose))
      await userEvent.type(await searchBox(), "Túrós csusza")
      await pressTwice(
        await screen.findByRole("option", {
          name: fill(own.create, { name: "Túrós csusza" }),
        })
      )
      await waitFor(() => {
        expect(shown()).toEqual(["Túrós csusza"])
      })
      // What a second answer would do, it has done by now.
      await act(
        () =>
          new Promise<void>((resolve) => {
            setTimeout(resolve, 20)
          })
      )
      expect(create).toHaveBeenCalledOnce()
      expect(onChange).toHaveBeenCalledOnce()
      expect(screen.queryByRole("alert")).toBeNull()
      expect(opener(picker.replace)).toHaveFocus()
    }
  )

  it("offers „Új étel” beside dishes that only contain the term and beside another course's dish of the name, but not when the slot's course has the name (D306)", async () => {
    // The server marks a dish whose name is the term without regard to case
    // and accents (`exact`); the stub answers as it would for each term.
    const cheese = {
      id: 8,
      name: "Rántott sajt",
      days: 12,
      last_used: null,
      exact: false,
    }
    const answers = new Map<string, DishPickerResponse>([
      ["", ANSWER],
      ["sajt", { groups: [{ course: "main_dish", dishes: [cheese] }] }],
      [
        "palacsinta",
        {
          groups: ANSWER.groups
            .filter(({ course }) => course === "dessert")
            .map((group) => ({
              ...group,
              dishes: group.dishes.map((dish) => ({ ...dish, exact: true })),
            })),
        },
      ],
      [
        "rantott SAJT",
        {
          groups: [
            { course: "main_dish", dishes: [{ ...cheese, exact: true }] },
          ],
        },
      ],
    ])
    const { create, onChange } = mount(null, {
      getDishPicker: ({ term }) =>
        Promise.resolve({ data: answers.get(term) ?? NOTHING }),
    })
    const cheeseName = `Rántott sajt ${fill(own.usage, { days: 12 })}`
    /** Types a term in place of the last one, and waits for its answer. */
    const search = async (term: string, names: readonly string[]) => {
      const box = await searchBox()
      await userEvent.clear(box)
      await userEvent.type(box, term)
      await waitFor(() => {
        expect(
          screen.getByRole("listbox", { name: picker.offered })
        ).toHaveAttribute("aria-busy", "false")
        expect(optionNames()).toEqual(names)
      })
    }
    await userEvent.click(opener(picker.choose))
    await screen.findByRole("group", { name: courses.main_dish })
    // A dish that only contains the term: „Új étel” stands after it.
    await search("sajt", [cheeseName, fill(own.create, { name: "sajt" })])
    expect(screen.getByRole("status")).toHaveTextContent("")
    // The name in another course than the slot's main dish.
    await search("palacsinta", [
      `Palacsinta ${fill(own.usage_last, { days: 5, day: "2026. 11. 30." })}`,
      `Palacsinta ${fill(own.usage, { days: 0 })}`,
      fill(own.create, { name: "palacsinta" }),
    ])
    // The name in the slot's course, in another case and without accents:
    // no „Új étel”. This answer lists no other dish, so Enter picks it; the
    // server's order puts no exact name first (ADR 0018 §4.3).
    await search("rantott SAJT", [cheeseName])
    await userEvent.keyboard("{Enter}")
    expect(onChange).toHaveBeenLastCalledWith(8)
    expect(create).not.toHaveBeenCalled()
  })

  it("creates „Új étel” beside a dish that only contains the term", async () => {
    const created: DishResponse = {
      id: 33,
      name: "Sajt",
      course: "main_dish",
      version: V,
    }
    const { create, onChange } = mount(null, {
      createDishInPicker: () => Promise.resolve({ data: created }),
      dishes: [...DISHES, created],
    })
    await userEvent.click(opener(picker.choose))
    await userEvent.type(await searchBox(), "Sajt")
    // The answer's dishes come first; the arrow keys reach „Új étel” last.
    await screen.findByRole("option", {
      name: fill(own.create, { name: "Sajt" }),
    })
    const count = screen.getAllByRole("option").length
    for (let step = 1; step < count; step += 1) {
      await userEvent.keyboard("{ArrowDown}")
    }
    await userEvent.keyboard("{Enter}")
    expect(create).toHaveBeenCalledWith("dishes", {
      name: "Sajt",
      course: "main_dish",
    })
    await waitFor(() => {
      expect(onChange).toHaveBeenLastCalledWith(33)
    })
  })

  it("creates the dish in the course that the editor switched the slot to", async () => {
    const { create } = mount(null, {
      getDishPicker: ({ term }) =>
        Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
      createDishInPicker: ({ name, course }) =>
        Promise.resolve({ data: { id: 32, name, course, version: V } }),
    })
    await userEvent.click(opener(picker.choose))
    await userEvent.click(screen.getByRole("radio", { name: courses.soup }))
    await userEvent.type(await searchBox(), "Tökleves")
    await userEvent.click(
      await screen.findByRole("option", {
        name: fill(own.create, { name: "Tökleves" }),
      })
    )
    expect(create).toHaveBeenCalledWith("dishes", {
      name: "Tökleves",
      course: "soup",
    })
  })

  it("shows the refusal of a name that a dish of the course has, and offers that dish instead", async () => {
    const { onChange } = mount(null, {
      getDishPicker: ({ term }) =>
        Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
      createDishInPicker: () =>
        Promise.reject(
          refusalError(409, {
            error: "dish.name_taken",
            description: "taken",
            field: "name",
            params: { id: 8, name: "Rántott sajt" },
          })
        ),
    })
    await userEvent.click(opener(picker.choose))
    await userEvent.type(await searchBox(), "rantott SAJT")
    // ra-core logs the rejected create, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await userEvent.click(
      await screen.findByRole("option", {
        name: fill(own.create, { name: "rantott SAJT" }),
      })
    )
    expect(await screen.findByRole("alert")).toHaveTextContent(
      fill(hu.errors["dish.name_taken"], { name: "Rántott sajt" })
    )
    // The refused create is not offered again; the dish that has the name is.
    expect(optionNames()).toEqual([
      fill(own.existing, { name: "Rántott sajt" }),
    ])
    await userEvent.keyboard("{Enter}")
    expect(onChange).toHaveBeenLastCalledWith(8)
    await waitFor(() => {
      expect(shown()).toEqual(["Rántott sajt"])
    })
  })

  it("holds the course while a create runs, and offers the refused name's dish in the course that the create asked for", async () => {
    // The slot's dish, a main dish, is read only when the test lets it, so
    // that its course replaces the slot's own while the create runs.
    let releaseNames: () => void = () => undefined
    const named = new Promise<void>((resolve) => {
      releaseNames = resolve
    })
    let refuse: () => void = () => undefined
    const { create, read, onChange } = mount(
      8,
      {
        getDishPicker: ({ term }) =>
          Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
        createDishInPicker: () =>
          new Promise((_resolve, reject) => {
            refuse = () => {
              reject(
                refusalError(409, {
                  error: "dish.name_taken",
                  description: "taken",
                  field: "name",
                  params: { id: 3, name: "Gulyásleves" },
                })
              )
            }
          }),
        // The refused name's dish is never read: until it is, the slot
        // knows its course only from the choice.
        getMany: async (ids) => {
          if (!ids.includes(8)) {
            return new Promise<never>(() => undefined)
          }
          await named
          return { data: DISHES.filter(({ id }) => id === 8) }
        },
      },
      "soup"
    )
    await userEvent.click(opener(picker.replace))
    expect(screen.getByRole("radio", { name: courses.soup })).toBeChecked()
    await userEvent.type(await searchBox(), "gulyasleves")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await userEvent.click(
      await screen.findByRole("option", {
        name: fill(own.create, { name: "gulyasleves" }),
      })
    )
    expect(create).toHaveBeenCalledWith("dishes", {
      name: "gulyasleves",
      course: "soup",
    })
    // „Fogás” cannot be switched while the create runs.
    for (const radio of screen.getAllByRole("radio")) {
      expect(radio).toBeDisabled()
    }
    // The slot's dish arrives and moves the slot to its course meanwhile.
    releaseNames()
    await waitFor(() => {
      expect(
        screen.getByRole("radio", { name: courses.main_dish })
      ).toBeChecked()
    })
    refuse()
    expect(await screen.findByRole("alert")).toHaveTextContent(
      fill(hu.errors["dish.name_taken"], { name: "Gulyásleves" })
    )
    for (const radio of screen.getAllByRole("radio")) {
      expect(radio).toBeEnabled()
    }
    expect(optionNames()).toEqual([fill(own.existing, { name: "Gulyásleves" })])
    await userEvent.keyboard("{Enter}")
    expect(onChange).toHaveBeenLastCalledWith(3)
    // The chosen dish is a soup, the course of the refused create, and not
    // the main dish that the slot showed when the refusal came.
    await userEvent.click(opener(picker.replace))
    expect(screen.getByRole("radio", { name: courses.soup })).toBeChecked()
    await waitFor(() => {
      expect(read).toHaveBeenLastCalledWith(
        "dishes",
        expect.objectContaining({ term: "", course: "soup" })
      )
    })
  })

  it("shows another refusal in Hungarian, puts nothing into the slot, and forgets it with the next term", async () => {
    const { onChange } = mount(null, {
      getDishPicker: ({ term }) =>
        Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
      createDishInPicker: () =>
        Promise.reject(
          refusalError(403, {
            error: "forbidden",
            description: "forbidden",
            field: null,
            params: {},
          })
        ),
    })
    await userEvent.click(opener(picker.choose))
    await userEvent.type(await searchBox(), "Tökleves")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await userEvent.click(
      await screen.findByRole("option", {
        name: fill(own.create, { name: "Tökleves" }),
      })
    )
    expect(await screen.findByRole("alert")).toHaveTextContent(
      hu.errors.forbidden
    )
    expect(onChange).not.toHaveBeenCalled()
    await userEvent.type(await searchBox(), "x")
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
  })
})

describe("an inline create that is answered late", () => {
  const LECSO = fill(own.create, { name: "Lecsó" })

  /**
   * Opens the slot's search, types a name into it and presses „Új étel”.
   *
   * @param name - the new dish's name.
   * @param action - what the slot's button says.
   */
  async function askFor(name: string, action: string): Promise<void> {
    await userEvent.click(opener(action))
    await userEvent.type(await searchBox(), name)
    await screen.findByRole("option", { name: fill(own.create, { name }) })
    await userEvent.keyboard("{Enter}")
    await settled()
  }

  /**
   * Mounts a slot and asks for „Lecsó” in it, whose answer the test holds
   * back.
   *
   * @param initial - the slot's value at the start.
   * @returns the stubs, and the answers of the creates in their order.
   */
  async function pressCreate(initial: number | null) {
    const answers = [
      held<{ data: DishResponse }>(),
      held<{ data: DishResponse }>(),
    ] as const
    const creates = [...answers]
    const stubs = mount(initial, {
      getDishPicker: ({ term }) =>
        Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
      createDishInPicker: () =>
        creates.shift()?.promise ??
        Promise.reject(new Error("unexpected create")),
      dishes: [...DISHES, CREATED.data, NEWER.data],
    })
    await askFor("Lecsó", initial === null ? picker.choose : picker.replace)
    expect(stubs.create).toHaveBeenCalledOnce()
    return { ...stubs, answers }
  }

  /** „Lecsó” as the server stores it. */
  const CREATED = {
    data: { id: 34, name: "Lecsó", course: "main_dish", version: V },
  } as const

  /** „Tökfőzelék”, which a test asks for after it, as the server stores it. */
  const NEWER = {
    data: { id: 35, name: "Tökfőzelék", course: "main_dish", version: V },
  } as const

  /** Closes the open search with Escape, and waits until it is gone. */
  async function closeSearch(): Promise<void> {
    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("combobox")).toBeNull()
    })
  }

  it("leaves the slot, the popup and the typed name as they are after a sign-out's empty answer, and can be sent again", async () => {
    const { create, read, onChange, answers } = await pressCreate(8)
    const reads = read.mock.calls.length
    // What ra-core makes of a refusal that signed the user out.
    answers[0].letGo({ data: {} as never })
    await settled()
    expect(onChange).not.toHaveBeenCalled()
    expect(shown()).toEqual(["Rántott sajt"])
    expect(await searchBox()).toHaveValue("Lecsó")
    expect(optionNames()).toEqual([LECSO])
    expect(read).toHaveBeenCalledTimes(reads)

    await userEvent.keyboard("{Enter}")
    expect(create).toHaveBeenCalledTimes(2)
  })

  it("leaves a dish that was chosen for the slot since", async () => {
    const { onChange, answers } = await pressCreate(8)
    await closeSearch()
    await userEvent.click(opener(picker.replace))
    await userEvent.click(
      await screen.findByRole("option", { name: /^Palacsinta .*2026\./ })
    )
    answers[0].letGo(CREATED)
    await settled()
    expect(onChange.mock.calls).toEqual([[9]])
    expect(shown()).toEqual(["Palacsinta"])
  })

  it("leaves the slot's own dish when that was chosen again since", async () => {
    const { onChange, answers } = await pressCreate(8)
    await closeSearch()
    await userEvent.click(opener(picker.replace))
    await userEvent.click(
      await screen.findByRole("option", { name: /^Rántott sajt/ })
    )
    answers[0].letGo(CREATED)
    await settled()
    expect(onChange.mock.calls).toEqual([[8]])
    expect(shown()).toEqual(["Rántott sajt"])
  })

  it.each([
    { first: "older", order: [0, 1], changes: [[34], [35]] },
    { first: "newer", order: [1, 0], changes: [[35]] },
  ] as const)(
    "gives way to a newer one when both are answered before the slot renders, the $first one first",
    async ({ order, changes }) => {
      const { create, onChange, answers } = await pressCreate(null)
      await closeSearch()
      await askFor("Tökfőzelék", picker.choose)
      expect(create).toHaveBeenCalledTimes(2)
      const stored = [CREATED, NEWER] as const
      // React renders nothing until the end of `act`.
      await act(async () => {
        for (const index of order) {
          answers[index].letGo(stored[index])
        }
        await new Promise<void>((resolve) => {
          setTimeout(resolve)
        })
      })
      expect(onChange.mock.calls).toEqual(changes)
      expect(shown()).toEqual(["Tökfőzelék"])
    }
  )

  it("stays out of a slot whose newer dish was made and taken off again", async () => {
    const { onChange, answers } = await pressCreate(null)
    await closeSearch()
    await askFor("Tökfőzelék", picker.choose)
    answers[1].letGo(NEWER)
    await userEvent.click(
      await screen.findByRole("button", {
        name: fill(picker.remove, { name: "Tökfőzelék" }),
      })
    )
    answers[0].letGo(CREATED)
    await settled()
    expect(onChange.mock.calls).toEqual([[35], [null]])
    expect(shown()).toEqual([])
  })

  it("comes into a slot whose dish was only taken off since", async () => {
    const { onChange, answers } = await pressCreate(8)
    await closeSearch()
    await userEvent.click(
      screen.getByRole("button", {
        name: fill(picker.remove, { name: "Rántott sajt" }),
      })
    )
    answers[0].letGo(CREATED)
    await waitFor(() => {
      expect(onChange.mock.calls).toEqual([[null], [34]])
    })
  })

  it("is sent at once while the browser says that it is offline, never once it is back", async () => {
    onlineManager.setOnline(false)
    try {
      await pressCreate(null)
    } finally {
      onlineManager.setOnline(true)
    }
  })

  it("does not close the search that was opened again, nor take its text", async () => {
    const { onChange, answers } = await pressCreate(null)
    await closeSearch()
    await userEvent.click(opener(picker.choose))
    await userEvent.type(await searchBox(), "Tök")
    answers[0].letGo(CREATED)
    await waitFor(() => {
      expect(onChange.mock.calls).toEqual([[34]])
    })
    await settled()
    expect(await searchBox()).toHaveValue("Tök")
    expect(await searchBox()).toHaveFocus()
  })
})

describe("the picker's helpers", () => {
  it("keys each entry uniquely within its kind", () => {
    const dish = {
      id: 8,
      name: "Rántott sajt",
      days: 1,
      last_used: null,
      exact: false,
    }
    expect(entryKey({ kind: "dish", dish, course: "main_dish" })).toBe("dish-8")
    expect(entryKey({ kind: "create", name: "Tökleves" })).toBe("create")
    expect(
      entryKey({
        kind: "existing",
        dish: { id: 8, name: "Rántott sajt", course: "main_dish" },
      })
    ).toBe("existing-8")
  })

  it("keeps the answer's groups and dishes in the server's order", () => {
    expect(shownGroups(undefined)).toEqual([])
    expect(
      shownGroups(ANSWER).map(({ course, entries }) => [
        course,
        entries.map(({ dish, course: of }) => [dish.id, of]),
      ])
    ).toEqual([
      ["main_dish", [[8, "main_dish"]]],
      [
        "dessert",
        [
          [9, "dessert"],
          [10, "dessert"],
        ],
      ],
    ])
  })

  it("offers „Új étel” for an answered term unless a dish of the slot's course has its name, and the taken dish instead after a refusal (D306)", () => {
    /** A dish of the answer, marked by the server or not. */
    const dish = (id: number, exact: boolean) => ({
      id,
      name: `Étel ${String(id)}`,
      days: 0,
      last_used: null,
      exact,
    })
    /** An answer's group of `course` with the given dishes. */
    const group = (
      course: DishCourse,
      ...dishes: ReturnType<typeof dish>[]
    ) => ({
      course,
      entries: dishes.map((one) => ({
        kind: "dish" as const,
        dish: one,
        course,
      })),
    })
    const base = {
      term: "Tökleves",
      isAnswered: true,
      course: "soup" as const,
      groups: [],
      taken: undefined,
    }
    const create = [{ kind: "create", name: "Tökleves" }]
    // Nothing matched.
    expect(extraEntries(base)).toEqual(create)
    // Only partial matches, in the slot's course and in another.
    expect(
      extraEntries({
        ...base,
        groups: [
          group("soup", dish(1, false)),
          group("main_dish", dish(2, false)),
        ],
      })
    ).toEqual(create)
    // The name in another course only.
    expect(
      extraEntries({
        ...base,
        groups: [
          group("soup", dish(1, false)),
          group("dessert", dish(3, true)),
        ],
      })
    ).toEqual(create)
    // The name in the slot's course, wherever its group stands.
    for (const groups of [
      [group("soup", dish(1, false), dish(4, true))],
      [group("main_dish", dish(2, true)), group("soup", dish(4, true))],
    ]) {
      expect(extraEntries({ ...base, groups })).toEqual([])
    }
    expect(
      extraEntries({
        ...base,
        course: "main_dish",
        groups: [group("soup", dish(4, true))],
      })
    ).toEqual(create)
    // No term, or no answer of the term and the course yet.
    expect(extraEntries({ ...base, term: "" })).toEqual([])
    expect(extraEntries({ ...base, isAnswered: false })).toEqual([])
    const taken = { id: 8, name: "Rántott sajt", course: "main_dish" } as const
    expect(extraEntries({ ...base, taken })).toEqual([
      { kind: "existing", dish: taken },
    ])
  })

  it("finds a dish of the term's name only in the course's own group", () => {
    const entry = (course: DishCourse, exact: boolean) => ({
      kind: "dish" as const,
      dish: { id: 1, name: "Bableves", days: 0, last_used: null, exact },
      course,
    })
    expect(hasExactName([], "soup")).toBe(false)
    expect(
      hasExactName([{ course: "soup", entries: [entry("soup", true)] }], "soup")
    ).toBe(true)
    expect(
      hasExactName(
        [{ course: "dessert", entries: [entry("dessert", true)] }],
        "soup"
      )
    ).toBe(false)
    expect(
      hasExactName(
        [{ course: "soup", entries: [entry("soup", false)] }],
        "soup"
      )
    ).toBe(false)
  })

  it("reads a refusal's message from its envelope, and says a failure without one", () => {
    expect(
      createFailure(
        refusalError(409, {
          error: "dish.name_taken",
          description: "taken",
          field: "name",
          params: { id: 8, name: "Rántott sajt" },
        })
      )
    ).toEqual(
      keyMessage("errors.dish.name_taken", { id: 8, name: "Rántott sajt" })
    )
    expect(
      createFailure(
        refusalError(409, {
          error: "dish.newer_code",
          description: "the server's own text",
          field: null,
          params: {},
        })
      )
    ).toEqual({ kind: "text", text: "the server's own text" })
    expect(createFailure(new TypeError("Failed to fetch"))).toEqual(
      keyMessage("ra.notification.http_error")
    )
  })

  it("takes the switched course first, then the chosen dish's, then the slot's own", () => {
    expect(slotCourse("soup", "dessert", "main_dish")).toBe("soup")
    expect(slotCourse(undefined, "dessert", "main_dish")).toBe("dessert")
    expect(slotCourse(undefined, undefined, "main_dish")).toBe("main_dish")
  })
})
