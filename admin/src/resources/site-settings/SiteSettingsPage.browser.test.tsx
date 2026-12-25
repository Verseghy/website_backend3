/**
 * The list of phones of „Oldalbeállítások” (`SiteSettingsPage.tsx`) under the
 * keys and the mouse of real browsers, before, during and after a save that
 * stays on the page: where the focus, the selection and the cursor are, and
 * which row a text, a message and a label belong to. jsdom does not show every
 * loss of the focus, and has no cursor that keys move.
 *
 * The answer to the save is held back until the test lets it go, so „during”
 * is no matter of time. What is saved is tested in `SiteSettingsPage.test.tsx`,
 * and how a row keeps its key in `../kept-rows.test.ts`. Every value is
 * invented.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react"
import {
  CoreAdminContext,
  HttpError,
  ResourceContextProvider,
  ResourceDefinitionContextProvider,
  testDataProvider,
  type DataProvider,
} from "ra-core"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { userEvent } from "vitest/browser"

import type { SitePhone } from "@/bindings/SitePhone"
import type { SiteSettingsResponse } from "@/bindings/SiteSettingsResponse"
import { SidebarProvider } from "@/components/ui/sidebar"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"
import { held, settled } from "@/test/saved-form"

import { SiteSettingsPage } from "./SiteSettingsPage"

/** The page's resource. */
const RESOURCE = "site_settings"

const { fields, phone } = hu.resources.site_settings
const { action } = hu.ra

/** The stored phones: three, so that one has a row above and one below it. */
const PHONES: readonly SitePhone[] = [
  { number: "76/111-111", label: "Porta" },
  { number: "76/222-222", label: "Titkárság" },
  { number: "76/333-333", label: "Könyvtár" },
]

/** The record as it is stored before the first save. */
const RECORD: SiteSettingsResponse = {
  id: 1,
  address: "6000 Kecskemét, Próba utca 1.",
  phones: [...PHONES],
  contact_email: null,
  footer_email: null,
  om_identifier: null,
  version: "1",
}

/**
 * How long a test may take, in ms. Vitest gives a test in a browser 15
 * seconds, which the many keys here exceed on a loaded machine.
 */
const TIMEOUT = 60_000

/** The address that the server answers: the sign that the form shows it. */
const STORED_ADDRESS = "6000 Kecskemét, Mentett utca 2."

/** The numbers and labels of {@link PHONES}, as {@link shownPhones} has them. */
const [PORTA, OFFICE, LIBRARY] = PHONES.map(({ number, label }) => [
  number,
  label ?? "",
])

/** What the server answers to a save. */
type Answer = Awaited<ReturnType<DataProvider["update"]>>

/** The provider's `update`, whose answers are held back. */
const update =
  vi.fn<
    (
      resource: string,
      params: { readonly data: SiteSettingsResponse }
    ) => Promise<Answer>
  >()

/** The answer to the last save, which waits for the test. */
let answer: ReturnType<typeof held<Answer>>

/** The record as the server holds it. */
let onServer: SiteSettingsResponse

/** Opens the page and waits for its form. */
async function showPage() {
  const dataProvider = testDataProvider({
    getOne: (() =>
      Promise.resolve({ data: onServer })) as unknown as DataProvider["getOne"],
    update: update as unknown as DataProvider["update"],
  })
  const admin = (
    <CoreAdminContext
      dataProvider={dataProvider}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <SidebarProvider>
        <ResourceDefinitionContextProvider
          definitions={{ [RESOURCE]: { name: RESOURCE, hasList: true } }}
        >
          <ResourceContextProvider value={RESOURCE}>
            <SiteSettingsPage />
          </ResourceContextProvider>
        </ResourceDefinitionContextProvider>
      </SidebarProvider>
    </CoreAdminContext>
  )
  const router = createMemoryRouter([{ path: "/*", element: admin }])
  render(<RouterProvider router={router} />)
  await addressField()
}

/** The input above the list, once the form is there. */
const addressField = () =>
  screen.findByRole<HTMLInputElement>("textbox", { name: fields.address })

/** The rows of the list. */
const rows = () => screen.queryAllByRole("listitem")

/**
 * An input of a row, by the name that a screen reader gives it.
 *
 * @param row - the row's place, from 0.
 * @param name - which of the two.
 * @returns the input.
 */
function rowInput(row: number, name: keyof SitePhone): HTMLInputElement {
  const item = rows()[row]
  if (item === undefined) {
    throw new Error(`no row ${String(row)}`)
  }
  return within(item).getByRole<HTMLInputElement>("textbox", {
    name: new RegExp(`^${phone[name]}`),
  })
}

/** What every row shows: its number and its label. */
const shownPhones = () =>
  rows().map((_, row) => [
    rowInput(row, "number").value,
    rowInput(row, "label").value,
  ])

/**
 * A button of a row.
 *
 * @param row - the row's place, from 0.
 * @param name - its label.
 * @returns the button.
 */
function rowButton(row: number, name: string): HTMLElement {
  const button = screen.getAllByRole("button", { name })[row]
  if (button === undefined) {
    throw new Error(`no „${name}” in row ${String(row)}`)
  }
  return button
}

/** Adds a row below the others with the mouse. */
async function addRow() {
  const before = rows().length
  await userEvent.click(screen.getByRole("button", { name: action.add }))
  await waitFor(() => {
    expect(rows()).toHaveLength(before + 1)
  })
}

/**
 * Takes a row out with the mouse.
 *
 * @param row - its place, from 0.
 */
async function removeRow(row: number) {
  const before = rows().length
  await userEvent.click(rowButton(row, action.remove))
  await waitFor(() => {
    expect(rows()).toHaveLength(before - 1)
  })
}

/**
 * Moves a row above the one before it, with the mouse.
 *
 * @param row - its place, from 0.
 */
async function moveRowUp(row: number) {
  const { value } = rowInput(row, "number")
  await userEvent.click(rowButton(row, action.move_up))
  await waitFor(() => {
    expect(rowInput(row - 1, "number")).toHaveValue(value)
  })
}

/**
 * Clicks into an input of a row and types at its end.
 *
 * @param row - the row's place, from 0.
 * @param name - which of the row's inputs.
 * @param keys - what is typed, in the notation of `userEvent.keyboard`.
 * @returns the input.
 */
async function typeInto(
  row: number,
  name: keyof SitePhone,
  keys: string
): Promise<HTMLInputElement> {
  const input = rowInput(row, name)
  await userEvent.click(input)
  await userEvent.keyboard(`{End}${keys}`)
  expect(document.activeElement).toBe(input)
  return input
}

/** Presses „Mentés” with the mouse and waits until the save is on its way. */
async function save() {
  const before = update.mock.calls.length
  await userEvent.click(screen.getByRole("button", { name: action.save }))
  await waitFor(() => {
    expect(update).toHaveBeenCalledTimes(before + 1)
  })
}

/** Lets the held save be stored, and waits until the form shows the answer. */
async function letGo() {
  onServer = {
    ...onServer,
    ...update.mock.lastCall?.[1].data,
    address: STORED_ADDRESS,
    version: "2",
  }
  answer.letGo({ data: onServer })
  await waitFor(async () => {
    expect(await addressField()).toHaveValue(STORED_ADDRESS)
  })
  // ra-core resets the form once more, for the changed record.
  await settled()
}

/** Refuses the held save, at no input, and waits until the form is back. */
async function refuse() {
  answer.refuse(new HttpError("errors.forbidden", 403))
  await waitFor(() => {
    expect(screen.getByRole("button", { name: action.save })).toBeEnabled()
  })
  await settled()
}

/** Every input has a label of its own, in the order of the list. */
function expectLabelsRight() {
  const inputs = rows().flatMap((_, row) => [
    rowInput(row, "number"),
    rowInput(row, "label"),
  ])
  expect(new Set(inputs.map(({ id }) => id)).size).toBe(inputs.length)
  expect(
    inputs.map((input) =>
      [...(input.labels ?? [])].map(({ htmlFor }) => htmlFor)
    )
  ).toEqual(inputs.map(({ id }) => [id]))
}

beforeEach(() => {
  onServer = RECORD
  update.mockReset().mockImplementation(() => {
    answer = held<Answer>()
    return answer.promise
  })
})

/** What the editor does between the press and the answer, and in which input
 * the cursor is then, with the rows on the screen. */
const DURING: readonly (readonly [
  string,
  () => Promise<HTMLInputElement>,
  readonly (readonly string[] | undefined)[],
])[] = [
  [
    "whose number is typed into",
    () => typeInto(1, "number", "-22"),
    [PORTA, ["76/222-222-22", "Titkárság"], LIBRARY],
  ],
  [
    "whose label is typed into",
    () => typeInto(2, "label", "unk"),
    [PORTA, OFFICE, ["76/333-333", "Könyvtárunk"]],
  ],
  [
    "that is only clicked into",
    () => typeInto(1, "label", ""),
    [PORTA, OFFICE, LIBRARY],
  ],
  [
    "that is new",
    async () => {
      await addRow()
      return typeInto(3, "number", "76/444-444")
    },
    [PORTA, OFFICE, LIBRARY, ["76/444-444", ""]],
  ],
  [
    "above a new one",
    async () => {
      await addRow()
      return typeInto(0, "label", " 2")
    },
    [["76/111-111", "Porta 2"], OFFICE, LIBRARY, ["", ""]],
  ],
  [
    "below a removed one",
    async () => {
      await removeRow(0)
      return typeInto(1, "number", "3")
    },
    [OFFICE, ["76/333-3333", "Könyvtár"]],
  ],
  [
    "above a removed one",
    async () => {
      await removeRow(1)
      return typeInto(0, "number", "1")
    },
    [["76/111-1111", "Porta"], LIBRARY],
  ],
  [
    "that is moved",
    async () => {
      await moveRowUp(2)
      return typeInto(1, "label", "unk")
    },
    [PORTA, ["76/333-333", "Könyvtárunk"], OFFICE],
  ],
  [
    "that a moved one passes",
    async () => {
      await moveRowUp(2)
      return typeInto(2, "number", "2")
    },
    [PORTA, LIBRARY, ["76/222-2222", "Titkárság"]],
  ],
  [
    "of a list with a removed, a new and a moved one",
    async () => {
      await removeRow(0)
      await addRow()
      await typeInto(2, "number", "76/444-444")
      await moveRowUp(2)
      return typeInto(1, "label", "Edzőterem")
    },
    [OFFICE, ["76/444-444", "Edzőterem"], LIBRARY],
  ],
]

/** A row of each kind, for a refused save, which sets no list. */
const REFUSED = DURING.filter(([what]) =>
  ["that is new", "below a removed one", "that is moved"].includes(what)
)

describe("the cursor in a phone's row while the save is under way", () => {
  it.each(DURING)(
    "stays where it is when the server has stored the record: a row %s",
    async (_what, change, phones) => {
      await showPage()
      await save()
      const input = await change()
      // The third character is selected.
      await userEvent.keyboard("{Home}{ArrowRight}{ArrowRight}")
      await userEvent.keyboard("{Shift>}{ArrowRight}{/Shift}")
      expect([input.selectionStart, input.selectionEnd]).toEqual([2, 3])
      const { value } = input
      expect(shownPhones()).toEqual(phones)

      await letGo()
      expect(document.activeElement).toBe(input)
      expect([input.selectionStart, input.selectionEnd]).toEqual([2, 3])
      expect(shownPhones()).toEqual(phones)
      expectLabelsRight()

      // The next keys go there, without a click.
      await userEvent.keyboard("89")
      expect(document.activeElement).toBe(input)
      expect(input).toHaveValue(`${value.slice(0, 2)}89${value.slice(3)}`)
    },
    TIMEOUT
  )

  it.each(REFUSED)(
    "stays where it is when the server refuses the save: a row %s",
    async (_what, change, phones) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await showPage()
      await save()
      const input = await change()
      await userEvent.keyboard("{Home}{ArrowRight}{ArrowRight}")
      await refuse()
      expect(document.activeElement).toBe(input)
      expect([input.selectionStart, input.selectionEnd]).toEqual([2, 2])
      expect(shownPhones()).toEqual(phones)
      expectLabelsRight()
    },
    TIMEOUT
  )

  it(
    "stays through a second save, after rows were removed and added before each",
    async () => {
      await showPage()
      await removeRow(1)
      await addRow()
      await typeInto(2, "number", "76/444-444")
      await save()
      await typeInto(1, "label", "unk")
      await letGo()
      await userEvent.keyboard("{Backspace}{Backspace}{Backspace}")
      await removeRow(0)
      await addRow()
      await typeInto(2, "number", "76/555-555")
      await save()
      const input = await typeInto(0, "number", "{Backspace}")
      answer.letGo({
        data: { ...onServer, address: "A második", version: "3" },
      })
      await waitFor(async () => {
        expect(await addressField()).toHaveValue("A második")
      })
      await settled()
      expect(document.activeElement).toBe(input)
      expect(shownPhones()).toEqual([
        ["76/333-33", "Könyvtár"],
        ["76/444-444", ""],
        ["76/555-555", ""],
      ])
      expectLabelsRight()
    },
    TIMEOUT
  )
})

/** Brings the form to each moment at which a row is added, moved or removed. */
const MOMENTS: readonly (readonly [string, () => Promise<void>])[] = [
  ["before a save", async () => undefined],
  ["during a save", save],
  [
    "after a save",
    async () => {
      await save()
      await letGo()
    },
  ],
]

/** Lets a save that is still under way be stored. */
async function finish() {
  if (update.mock.calls.length > 0 && onServer === RECORD) {
    await letGo()
  }
}

describe.each(MOMENTS)("the rows of the phones %s", (_when, reach) => {
  beforeEach(async () => {
    await showPage()
    await reach()
  })

  it(
    "take the cursor to the number of a new one",
    async () => {
      await addRow()
      await waitFor(() => {
        expect(document.activeElement).toBe(rowInput(3, "number"))
      })
      await userEvent.keyboard("76/4")
      await finish()
      await userEvent.keyboard("44")
      expect(shownPhones()).toEqual([PORTA, OFFICE, LIBRARY, ["76/444", ""]])
      expectLabelsRight()
    },
    TIMEOUT
  )

  it(
    "keep the focus on the arrow of a moved one, which goes with it",
    async () => {
      await moveRowUp(2)
      expect(shownPhones()).toEqual([PORTA, LIBRARY, OFFICE])
      const arrow = rowButton(1, action.move_up)
      expect(document.activeElement).toBe(arrow)
      await finish()
      expect(document.activeElement).toBe(arrow)
      // Up once more, with the key.
      await userEvent.keyboard("{Enter}")
      await waitFor(() => {
        expect(shownPhones()).toEqual([LIBRARY, PORTA, OFFICE])
      })
      expectLabelsRight()
    },
    TIMEOUT
  )

  it(
    "keep the cursor in one whose neighbour is taken out, with its own text",
    async () => {
      const input = await typeInto(2, "number", "")
      await userEvent.keyboard("{Home}{ArrowRight}")
      // As assistive technology presses it, which leaves the focus alone.
      act(() => {
        rowButton(1, action.remove).click()
      })
      await waitFor(() => {
        expect(rows()).toHaveLength(2)
      })
      expect(shownPhones()).toEqual([PORTA, LIBRARY])
      expect(rowInput(1, "number")).toBe(input)
      expect(document.activeElement).toBe(input)
      await finish()
      expect(shownPhones()).toEqual([PORTA, LIBRARY])
      expect(rowInput(1, "number")).toBe(input)
      expect(document.activeElement).toBe(input)
      expect([input.selectionStart, input.selectionEnd]).toEqual([1, 1])
      expectLabelsRight()
    },
    TIMEOUT
  )
})

describe("the refusal of a phone's number", () => {
  it(
    "stays at its row when the rows around it are moved and taken out",
    async () => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await showPage()
      await typeInto(2, "number", "x")
      await save()
      const message = hu.errors["site_settings.phone_invalid"]
      answer.refuse(
        new HttpError("refused", 422, {
          errors: { "phones.2.number": "errors.site_settings.phone_invalid" },
        })
      )
      /** The rows whose number shows the refusal. */
      const refused = () =>
        rows().map(
          (_, row) =>
            document
              .getElementById(`${rowInput(row, "number").id}-message`)
              ?.textContent?.includes(message) === true
        )
      await waitFor(() => {
        expect(refused()).toEqual([false, false, true])
      })
      await moveRowUp(2)
      expect(refused()).toEqual([false, true, false])
      await removeRow(0)
      expect(refused()).toEqual([true, false])
      await addRow()
      expect(refused()).toEqual([true, false, false])
      expect(shownPhones()).toEqual([
        ["76/333-333x", "Könyvtár"],
        OFFICE,
        ["", ""],
      ])
      // The corrected number is saved.
      await typeInto(0, "number", "{Backspace}")
      await typeInto(2, "number", "76/4")
      await save()
      expect(update.mock.lastCall?.[1].data.phones).toEqual([
        PHONES[2],
        PHONES[1],
        { number: "76/4", label: null },
      ])
    },
    TIMEOUT
  )
})
