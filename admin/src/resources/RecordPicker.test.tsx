/**
 * The record picker in ra-core's form over a stub data provider (parity
 * POS-F01, POS-H11; ADR 0011 §3, ADR 0020): what it asks the server, what it
 * offers and in which order, what it gives the form, and how it shows a record
 * that is in the trash; that the focus is back on its button at once and a
 * held Enter chooses once; and `RecordPickerControl`, the same field over a
 * value that its caller holds: what it gives the holder, which refusal it
 * shows and what it hands the holder's ref. In the post form it is tested in
 * `posts/PostForm.test.tsx`, and in a browser in `e2e/post-forms.spec.ts` and
 * `e2e/record-picker.spec.ts`.
 */
import {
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
  ResourceContextProvider,
  testDataProvider,
  type GetListParams,
  type GetManyParams,
} from "ra-core"
import { useState } from "react"
import { describe, expect, it, vi } from "vitest"

import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { fadePopupsForever } from "@/test/fading-popups"
import { held } from "@/test/saved-form"

import {
  RecordPicker,
  RecordPickerControl,
  type RecordPickerProps,
} from "./RecordPicker"

const { picker } = hu.app.form

/** A record of the stub. */
interface Row {
  readonly id: number
  readonly name: string
}

/** Invented labels, two of them with one name, in no order. */
const ROWS: readonly Row[] = [
  { id: 1, name: "zsák" },
  { id: 2, name: "őz" },
  { id: 3, name: "cukor" },
  { id: 4, name: "csiga" },
  { id: 5, name: "zúgó" },
  { id: 6, name: "csiga" },
]

/**
 * The admin's query client, which asks a failed read only once: ra-core's
 * retries take seconds.
 *
 * @returns the client.
 */
function oneTryClient() {
  const queryClient = createAdminQueryClient()
  queryClient.setDefaultOptions({ queries: { retry: false } })
  return queryClient
}

/**
 * Mounts a form with one picker and a save button.
 *
 * @param value - the form's initial value of the field.
 * @param options - `props`: further props of the picker; `getList` and
 *   `getMany`: the stub's answers, by default those of a server whose live
 *   records are {@link ROWS}.
 * @returns the form's `onSubmit` stub and the two stubs.
 */
function mount(
  value: unknown,
  {
    props = { multiple: true },
    getList = ({ filter }) => {
      const { q = "" } = filter as { readonly q?: string }
      const data = ROWS.filter(({ name }) => name.includes(q))
      return Promise.resolve({ data, total: data.length })
    },
    getMany = ({ ids }) =>
      Promise.resolve({ data: ROWS.filter(({ id }) => ids.includes(id)) }),
  }: {
    readonly props?: Partial<RecordPickerProps>
    readonly getList?: (
      params: GetListParams
    ) => Promise<{ data: readonly Row[]; total: number }>
    readonly getMany?: (
      params: GetManyParams
    ) => Promise<{ data: readonly Row[] }>
  } = {}
) {
  const list = vi.fn((_resource: string, params: GetListParams) =>
    getList(params)
  )
  const many = vi.fn((_resource: string, params: GetManyParams) =>
    getMany(params)
  )
  const onSubmit = vi.fn()
  render(
    <CoreAdminContext
      dataProvider={testDataProvider({
        getList: list as never,
        getMany: many as never,
      })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      queryClient={oneTryClient()}
    >
      <ResourceContextProvider value="posts">
        <Form record={{ id: 7, held: value }} onSubmit={onSubmit}>
          <RecordPicker
            source="held"
            reference="labels"
            label="resources.posts.fields.labels"
            {...props}
          />
          <button type="submit">{hu.ra.action.save}</button>
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return { onSubmit, list, many }
}

/**
 * Finds the picker's button.
 *
 * @param action - what it says.
 * @returns the button.
 */
const opener = (action: string = picker.add) =>
  screen.getByRole("button", { name: `Címkék ${action}` })

/** The search box of the open popup. */
const searchBox = () => screen.findByRole("combobox", { name: picker.search })

/** The names of the chosen records, in the order shown. */
const chosen = () =>
  screen.queryAllByRole("listitem").map((item) => item.textContent)

/**
 * Takes a record off.
 *
 * @param name - the name that its button says.
 */
const remove = (name: string) =>
  userEvent.click(screen.getByRole("button", { name: `„${name}” levétele` }))

/**
 * Chooses a record of the open popup.
 *
 * @param name - its name.
 */
const choose = async (name: string) => {
  await userEvent.click(await screen.findByRole("option", { name }))
}

/**
 * Saves the form.
 *
 * @param onSubmit - the form's stub.
 * @returns the saved value of the field.
 */
async function saved(
  onSubmit: ReturnType<typeof mount>["onSubmit"]
): Promise<unknown> {
  await userEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))
  await waitFor(() => {
    expect(onSubmit).toHaveBeenCalledTimes(1)
  })
  return (onSubmit.mock.calls[0]?.[0] as Record<string, unknown>).held
}

describe("RecordPicker with several records", () => {
  it("shows the chosen ones by name in the Hungarian alphabet", async () => {
    const { list, many } = mount([1, 2, 3, 4, 5, 6])
    await waitFor(() => {
      expect(chosen()).toEqual([
        "cukor",
        "csiga",
        "csiga",
        "őz",
        "zúgó",
        "zsák",
      ])
    })
    expect(screen.getByRole("list", { name: "Címkék" })).toBeVisible()
    expect(many.mock.calls).toEqual([
      ["labels", expect.objectContaining({ ids: [1, 2, 3, 4, 5, 6] })],
    ])
    // Nothing is offered until the popup is open.
    expect(list).not.toHaveBeenCalled()
  })

  it("offers ten live records in that order, and says when there are more", async () => {
    const { list } = mount([2], {
      getList: () => Promise.resolve({ data: ROWS, total: 90 }),
    })
    await userEvent.click(opener())
    expect(await searchBox()).toHaveFocus()
    const options = await screen.findAllByRole("option")
    expect(options.map((option) => option.textContent)).toEqual([
      "cukor",
      "csiga",
      "csiga",
      "őz",
      "zúgó",
      "zsák",
    ])
    // The newer „csiga” first (ADR 0020 §4). An option's id ends in its
    // record's.
    expect(
      options.map((option) => Number(option.id.split("-").at(-1)))
    ).toEqual([3, 6, 4, 2, 5, 1])
    expect(screen.getByRole("listbox")).toHaveAttribute(
      "aria-multiselectable",
      "true"
    )
    expect(
      screen
        .getAllByRole("option", { selected: true })
        .map((option) => option.textContent)
    ).toEqual(["őz"])
    expect(screen.getByRole("status")).toHaveTextContent(picker.more)
    expect(list.mock.calls).toEqual([
      [
        "labels",
        expect.objectContaining({
          pagination: { page: 1, perPage: 10 },
          sort: { field: "name", order: "ASC" },
          filter: {},
        }),
      ],
    ])
  })

  it("adds and takes off without closing, and saves the ids in ascending order", async () => {
    const { onSubmit } = mount([4])
    await waitFor(() => {
      expect(chosen()).toEqual(["csiga"])
    })
    await userEvent.click(opener())
    await choose("zsák")
    await choose("cukor")
    await choose("őz")
    await choose("cukor")
    await waitFor(() => {
      expect(chosen()).toEqual(["csiga", "őz", "zsák"])
    })
    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("option")).toBeNull()
    })
    await remove("őz")
    expect(opener()).toHaveFocus()
    expect(await saved(onSubmit)).toEqual([1, 4])
  })

  it("lets the server search, once the typing rests, and chooses with Enter", async () => {
    const { list } = mount([])
    await userEvent.click(opener())
    await userEvent.type(await searchBox(), " zs ")
    await waitFor(() => {
      expect(screen.getAllByRole("option")).toHaveLength(1)
    })
    expect(list.mock.calls.map(([, { filter }]) => filter as unknown)).toEqual([
      {},
      { q: "zs" },
    ])
    expect(screen.getByRole("status")).toBeEmptyDOMElement()
    await userEvent.keyboard("{Enter}")
    expect(chosen()).toEqual(["zsák"])
    // The text is selected, so the next term replaces it.
    await userEvent.keyboard("nincs ilyen")
    expect(await searchBox()).toHaveValue("nincs ilyen")
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(picker.no_match)
    })
    expect(screen.queryByRole("option")).toBeNull()
  })

  it("marks the list as busy until the server has answered for the search box's term, before the first answer too", async () => {
    const answers = new Map<unknown, () => void>()
    mount([], {
      getList: ({ filter }) =>
        new Promise((resolve) => {
          answers.set((filter as { readonly q?: string }).q, () => {
            resolve({ data: ROWS.slice(0, 1), total: 1 })
          })
        }),
    })
    await userEvent.click(opener())
    const list = await screen.findByRole("listbox", { name: picker.offered })
    expect(list).toHaveAttribute("aria-busy", "true")
    await userEvent.type(await searchBox(), "zs")
    await waitFor(() => {
      expect(answers.has("zs")).toBe(true)
    })
    expect(list).toHaveAttribute("aria-busy", "true")
    answers.get("zs")?.()
    await waitFor(() => {
      expect(list).toHaveAttribute("aria-busy", "false")
    })
    expect(screen.getAllByRole("option")).toHaveLength(1)
  })

  it("moves the highlight with the arrow keys, and stops at both ends", async () => {
    mount([], {
      getList: () => Promise.resolve({ data: ROWS.slice(0, 3), total: 3 }),
    })
    await userEvent.click(opener())
    await screen.findAllByRole("option")
    const highlighted = async () =>
      document.getElementById(
        (await searchBox()).getAttribute("aria-activedescendant") ?? ""
      )?.textContent
    expect(await highlighted()).toBe("cukor")
    await userEvent.keyboard("{ArrowUp}")
    expect(await highlighted()).toBe("cukor")
    await userEvent.keyboard("{ArrowDown}")
    expect(await highlighted()).toBe("őz")
    await userEvent.keyboard("{ArrowDown}{ArrowDown}")
    expect(await highlighted()).toBe("zsák")
    await userEvent.keyboard("{Enter}")
    expect(chosen()).toEqual(["zsák"])
    // The focus never leaves the search box.
    expect(await searchBox()).toHaveFocus()
  })

  it("chooses nothing from the answer to an earlier term", async () => {
    mount([])
    await userEvent.click(opener())
    await screen.findAllByRole("option")
    await userEvent.type(await searchBox(), "zs{Enter}")
    expect(chosen()).toEqual([])
    await waitFor(() => {
      expect(screen.getAllByRole("option")).toHaveLength(1)
    })
    expect(chosen()).toEqual([])
  })

  it("shows a record in the trash, keeps it, and takes it off when asked", async () => {
    const { onSubmit } = mount([2, 99])
    const trashed = "#99 (lomtárban vagy törölve)"
    await waitFor(() => {
      expect(chosen()).toEqual([trashed, "őz"])
    })
    await userEvent.click(opener())
    await choose("zsák")
    await waitFor(() => {
      expect(chosen()).toEqual([trashed, "őz", "zsák"])
    })
    await userEvent.keyboard("{Escape}")
    await remove(trashed)
    expect(await saved(onSubmit)).toEqual([1, 2])
  })

  it("names every record while the server is asked for the names of the new ids", async () => {
    // With an id that no answer names, ra-core has nothing to show meanwhile:
    // „őz” keeps its name from the last answer, and „zsák” has the popup's.
    let answer: (value: { data: readonly Row[] }) => void = () => undefined
    const getMany = vi
      .fn<(params: GetManyParams) => Promise<{ data: readonly Row[] }>>()
      .mockResolvedValueOnce({ data: [{ id: 2, name: "őz" }] })
      .mockReturnValueOnce(
        new Promise((resolve) => {
          answer = resolve
        })
      )
    mount([2, 99], { getMany })
    const trashed = "#99 (lomtárban vagy törölve)"
    await waitFor(() => {
      expect(chosen()).toEqual([trashed, "őz"])
    })
    await userEvent.click(opener())
    await choose("zsák")
    await waitFor(() => {
      expect(getMany).toHaveBeenCalledTimes(2)
    })
    expect(chosen()).toEqual(["#99", "őz", "zsák"])
    // The names of the answer, once it is there.
    answer({
      data: [
        { id: 1, name: "zsák" },
        { id: 2, name: "őzike" },
      ],
    })
    await waitFor(() => {
      expect(chosen()).toEqual([trashed, "őzike", "zsák"])
    })
  })

  it("shows which record went to the trash when the save is refused", async () => {
    // The refusal names the field, not the record.
    let live = ROWS
    const { onSubmit } = mount([1, 2], {
      getMany: ({ ids }) =>
        Promise.resolve({ data: live.filter(({ id }) => ids.includes(id)) }),
    })
    await waitFor(() => {
      expect(chosen()).toEqual(["őz", "zsák"])
    })
    await userEvent.click(opener())
    await choose("cukor")
    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(chosen()).toEqual(["cukor", "őz", "zsák"])
      expect(screen.queryByRole("option")).toBeNull()
    })
    live = ROWS.filter(({ name }) => name !== "cukor")
    onSubmit.mockResolvedValue({ held: "errors.field_unavailable_record" })
    expect(await saved(onSubmit)).toEqual([1, 2, 3])
    await waitFor(() => {
      expect(chosen()).toEqual(["cukor (lomtárban vagy törölve)", "őz", "zsák"])
    })
    expect(opener()).toHaveAccessibleDescription(
      hu.errors.field_unavailable_record
    )
  })

  it("shows it also when the names are still on their way, and come from before the refusal", async () => {
    const first = held<{ data: readonly Row[] }>()
    const answers = [
      first.promise,
      Promise.resolve({ data: ROWS.filter(({ id }) => id === 1) }),
    ]
    let asked = 0
    const { onSubmit } = mount([1, 2], {
      getMany: () => {
        asked += 1
        return answers[asked - 1]
      },
    })
    onSubmit.mockResolvedValue({ held: "errors.field_unavailable_record" })
    await saved(onSubmit)
    await waitFor(() => expect(opener()).toHaveAccessibleDescription())
    first.letGo({ data: ROWS.filter(({ id }) => id < 3) })
    await waitFor(() => {
      expect(chosen()).toEqual(["#2 (lomtárban vagy törölve)", "zsák"])
    })
    expect(asked).toBe(2)
  })

  it("calls no record trashed when the names cannot be read, and says it of the list", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    mount([2], {
      getList: () => Promise.reject(new Error("offline")),
      getMany: () => Promise.reject(new Error("offline")),
    })
    await waitFor(() => {
      expect(chosen()).toEqual(["#2"])
    })
    await userEvent.click(opener())
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(picker.failed)
    })
  })
})

describe("RecordPicker with one record", () => {
  const props = { multiple: false }

  it("chooses one and closes, then replaces it", async () => {
    const { onSubmit } = mount(null, { props })
    expect(chosen()).toEqual([])
    await userEvent.click(opener(picker.choose))
    expect(await screen.findByRole("listbox")).toHaveAttribute(
      "aria-multiselectable",
      "false"
    )
    await choose("őz")
    await waitFor(() => {
      expect(screen.queryByRole("option")).toBeNull()
    })
    expect(chosen()).toEqual(["őz"])
    await userEvent.click(opener(picker.replace))
    await choose("zsák")
    expect(chosen()).toEqual(["zsák"])
    expect(await saved(onSubmit)).toBe(1)
  })

  it("saves null for a record that was taken off", async () => {
    const { onSubmit } = mount(2, { props })
    await waitFor(() => {
      expect(chosen()).toEqual(["őz"])
    })
    await remove("őz")
    expect(opener(picker.choose)).toHaveFocus()
    expect(await saved(onSubmit)).toBeNull()
  })
})

describe("the keyboard of a popup that closes", () => {
  /** Waits until the search box has the focus and Enter would choose. */
  const answered = async () => {
    await waitFor(() => {
      expect(screen.getByRole("combobox")).toHaveFocus()
      expect(screen.getAllByRole("option")).not.toHaveLength(0)
      expect(screen.getByRole("listbox")).toHaveAttribute("aria-busy", "false")
    })
  }

  it("has given the focus back to the field's button already, after Enter, a click and Escape, while the popup fades out", async () => {
    fadePopupsForever()
    const user = userEvent.setup()
    mount(null, { props: { multiple: false } })
    await user.click(opener(picker.choose))
    await answered()
    await user.keyboard("{Enter}")
    expect(chosen()).toEqual(["cukor"])
    // The popup is still there, and no longer holds the focus.
    expect(screen.getByRole("combobox")).toBeInTheDocument()
    expect(opener(picker.replace)).toHaveFocus()

    await user.click(opener(picker.replace))
    await answered()
    await user.click(screen.getByRole("option", { name: "őz" }))
    expect(chosen()).toEqual(["őz"])
    expect(screen.getByRole("combobox")).toBeInTheDocument()
    expect(opener(picker.replace)).toHaveFocus()

    await user.keyboard("{Enter}")
    await answered()
    await user.keyboard("{Escape}")
    expect(chosen()).toEqual(["őz"])
    expect(screen.getByRole("combobox")).toBeInTheDocument()
    expect(opener(picker.replace)).toHaveFocus()
  })

  it("does so after Escape on several records, whose popup Enter leaves open", async () => {
    fadePopupsForever()
    const user = userEvent.setup()
    mount([])
    await user.click(opener())
    await answered()
    await user.keyboard("{Enter}")
    expect(chosen()).toEqual(["cukor"])
    expect(screen.getByRole("combobox")).toHaveFocus()
    await user.keyboard("{Escape}")
    expect(screen.getByRole("combobox")).toBeInTheDocument()
    expect(opener()).toHaveFocus()
  })

  it.each([
    ["one record", false],
    ["several records", true],
  ])(
    "chooses once however long Enter is held on %s",
    async (_what, multiple) => {
      const user = userEvent.setup()
      const { onSubmit } = mount(multiple ? [] : null, { props: { multiple } })
      const button = opener(multiple ? picker.add : picker.choose)
      button.focus()
      // Held on the button: it only opens the popup.
      await user.keyboard("{Enter>8}")
      await answered()
      // Still held down, now in the search box. By hand: user-event starts
      // each of its calls with a press that is no repeat.
      fireEvent.keyDown(screen.getByRole("combobox"), {
        key: "Enter",
        repeat: true,
      })
      expect(chosen()).toEqual([])

      // The second record, so that a second choice, of the first one, shows;
      // an even number of presses, which would take one of several off again.
      await user.keyboard("{/Enter}{ArrowDown}{Enter>8/}")
      expect(chosen()).toEqual(["csiga"])
      if (multiple) {
        expect(screen.getByRole("combobox")).toHaveFocus()
        await user.keyboard("{Escape}")
      }
      await waitFor(() => {
        expect(screen.queryByRole("combobox")).toBeNull()
      })
      expect(button).toHaveFocus()
      expect(await saved(onSubmit)).toEqual(multiple ? [6] : 6)
    }
  )
})

describe("the field", () => {
  it("is described by its help text", () => {
    mount([], {
      props: { multiple: true, helperText: "resources.posts.help.labels" },
    })
    expect(opener()).toHaveAccessibleDescription(hu.resources.posts.help.labels)
  })

  it("has no working button while it is disabled", async () => {
    mount([2], { props: { multiple: true, disabled: true } })
    await screen.findByText("őz")
    for (const button of within(screen.getByRole("group")).getAllByRole(
      "button"
    )) {
      expect(button).toBeDisabled()
    }
  })
})

describe("RecordPicker over another name field and a filter", () => {
  /** The rows of {@link ROWS} as pages, named by their `title`. */
  const PAGES = ROWS.map(({ id, name }) => ({ id, title: name }))

  it("sorts, offers and shows the records by that field, and asks only what the filter lets through", async () => {
    const { onSubmit, list, many } = mount(4, {
      props: {
        multiple: false,
        nameField: "title",
        filter: { top_level: true },
      },
      getList: ({ filter }) => {
        const { q = "" } = filter as { readonly q?: string }
        const data = PAGES.filter(({ title }) => title.includes(q))
        return Promise.resolve({ data: data as never, total: data.length })
      },
      getMany: ({ ids }) =>
        Promise.resolve({
          data: PAGES.filter(({ id }) => ids.includes(id)) as never,
        }),
    })
    await waitFor(() => {
      expect(chosen()).toEqual(["csiga"])
    })
    expect(many.mock.calls).toEqual([
      ["labels", expect.objectContaining({ ids: [4] })],
    ])
    await userEvent.click(opener(picker.replace))
    const options = await screen.findAllByRole("option")
    expect(options.map((option) => option.textContent)).toEqual([
      "cukor",
      "csiga",
      "csiga",
      "őz",
      "zúgó",
      "zsák",
    ])
    await userEvent.type(await searchBox(), "z")
    await waitFor(() => {
      expect(list.mock.calls.at(-1)?.[1]).toEqual(
        expect.objectContaining({
          sort: { field: "title", order: "ASC" },
          filter: { top_level: true, q: "z" },
        })
      )
    })
    expect(list.mock.calls[0]?.[1]).toEqual(
      expect.objectContaining({
        sort: { field: "title", order: "ASC" },
        filter: { top_level: true },
      })
    )
    await choose("zsák")
    expect(chosen()).toEqual(["zsák"])
    expect(await saved(onSubmit)).toBe(1)
  })

  it("names a record whose field holds no text by its id once read", async () => {
    mount(2, {
      props: { multiple: false, nameField: "title" },
      getMany: () =>
        Promise.resolve({ data: [{ id: 2, title: null }] as never }),
    })
    await waitFor(() => {
      expect(chosen()).toEqual(["#2"])
    })
  })
})

/**
 * Mounts ra-core's form with one {@link RecordPickerControl} whose value a
 * component outside it holds, as `canteen-days/DishSlotsInput.tsx` holds its
 * three slots, and a save button.
 *
 * @param initial - the value that the holder starts with.
 * @param options - `multiple`: whether the field takes several records;
 *   `refuse`: the errors that the save answers, by path, as a server's
 *   refusal reaches the form.
 * @returns the stubs of the control's callbacks.
 */
function mountControl(
  initial: unknown,
  {
    multiple = false,
    refuse = {},
  }: {
    readonly multiple?: boolean
    readonly refuse?: Readonly<Record<string, string>>
  } = {}
) {
  const onChange = vi.fn()
  const onBlur = vi.fn()
  const buttonRef = vi.fn()
  /** The holder of the value: the control only reports a change. */
  function Holder() {
    const [value, setValue] = useState<unknown>(initial)
    return (
      <RecordPickerControl
        id="slot-1"
        name="held.1"
        source="held"
        value={value}
        onChange={(next) => {
          onChange(next)
          setValue(next)
        }}
        onBlur={onBlur}
        buttonRef={buttonRef}
        reference="labels"
        label="resources.posts.fields.labels"
        multiple={multiple}
      />
    )
  }
  render(
    <CoreAdminContext
      dataProvider={testDataProvider({
        getList: (() =>
          Promise.resolve({ data: ROWS, total: ROWS.length })) as never,
        getMany: ((_resource: string, { ids }: GetManyParams) =>
          Promise.resolve({
            data: ROWS.filter(({ id }) => ids.includes(id)),
          })) as never,
      })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      queryClient={oneTryClient()}
    >
      <ResourceContextProvider value="posts">
        <Form record={{ id: 7 }} onSubmit={() => Promise.resolve(refuse)}>
          <Holder />
          <button type="submit">{hu.ra.action.save}</button>
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return { onChange, onBlur, buttonRef }
}

describe("RecordPickerControl", () => {
  it("gives its holder one id, or null once it is taken off", async () => {
    const { onChange } = mountControl(2)
    await waitFor(() => {
      expect(chosen()).toEqual(["őz"])
    })
    await userEvent.click(opener(picker.replace))
    await choose("zsák")
    expect(onChange).toHaveBeenLastCalledWith(1)
    expect(chosen()).toEqual(["zsák"])
    await remove("zsák")
    expect(onChange).toHaveBeenLastCalledWith(null)
    expect(chosen()).toEqual([])
    expect(opener(picker.choose)).toHaveFocus()
  })

  it("gives its holder several ids in ascending order", async () => {
    const { onChange } = mountControl([2], { multiple: true })
    await waitFor(() => {
      expect(chosen()).toEqual(["őz"])
    })
    await userEvent.click(opener())
    await choose("cukor")
    expect(onChange).toHaveBeenLastCalledWith([2, 3])
    await choose("zsák")
    expect(onChange).toHaveBeenLastCalledWith([1, 2, 3])
    expect(chosen()).toEqual(["cukor", "őz", "zsák"])
  })

  it("shows the refusal at its own path only, not at its source or a neighbour's", async () => {
    mountControl(2, {
      refuse: {
        held: "errors.field_required",
        "held.0": "errors.canteen.dish_repeated",
        "held.1": "errors.field_unavailable_record",
      },
    })
    await waitFor(() => {
      expect(chosen()).toEqual(["őz"])
    })
    expect(opener(picker.replace)).not.toHaveAccessibleDescription()
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.action.save })
    )
    await waitFor(() => {
      expect(opener(picker.replace)).toHaveAccessibleDescription(
        hu.errors.field_unavailable_record
      )
    })
  })

  it("hands its button to its holder's ref, and says when it loses the focus", async () => {
    const { onBlur, buttonRef } = mountControl(null)
    const button = opener(picker.choose)
    expect(buttonRef).toHaveBeenCalledWith(button)
    button.focus()
    expect(onBlur).not.toHaveBeenCalled()
    await userEvent.tab()
    expect(onBlur).toHaveBeenCalledTimes(1)
  })
})
