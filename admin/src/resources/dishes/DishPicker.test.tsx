/**
 * The dish picker of a canteen day's slot (parity CAN-03, DSH-03; ADR 0018
 * §4.3) over a stub data provider: what it asks the server for the slot's
 * course and the typed term, how it shows the answer's groups with each
 * dish's usage count and, for a repeated name, the last day, what it gives
 * its holder, the inline create „Új étel” with its refusals, and how it shows
 * a dish in the trash; and its pure helpers. In the single-day form it is
 * tested in `canteen-days/CanteenDayForm.test.tsx`, and in a browser in
 * `e2e/canteen-day-form.spec.ts`. The rules are the server's
 * (`tests/requests/admin_dish_picker.rs`).
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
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
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import {
  DishPickerControl,
  PICKER_LIMIT,
  createFailure,
  entryKey,
  extraEntries,
  hasExactName,
  shownGroups,
  slotCourse,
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
 * @returns the stubs that the control called, and its callbacks' stubs.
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
  defaultCourse: DishCourse = "main_dish"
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
      />
    )
  }
  render(
    <CoreAdminContext
      dataProvider={testDataProvider({
        getMany: ((_resource: string, { ids }: GetManyParams) =>
          getMany(ids)) as never,
        getDishPicker: read,
        createDishInPicker: create,
      })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      queryClient={
        new QueryClient({ defaultOptions: { queries: { retry: false } } })
      }
    >
      <ResourceContextProvider value="canteen_days">
        <Form record={{ id: 7 }} onSubmit={() => undefined}>
          <Holder />
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return { read, create, onChange, buttonRef }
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

describe("creating a dish in the picker", () => {
  it("offers „Új étel” for a term that matches nothing, creates it in the slot's course and puts it into the slot", async () => {
    const created: DishResponse = {
      id: 31,
      name: "Túrós csusza",
      course: "main_dish",
      version: V,
    }
    const { create, onChange } = mount(null, {
      getDishPicker: ({ term }) =>
        Promise.resolve({ data: term === "" ? ANSWER : NOTHING }),
      createDishInPicker: () => Promise.resolve({ data: created }),
      dishes: [...DISHES, created],
    })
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
  })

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
