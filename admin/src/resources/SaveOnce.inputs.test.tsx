/**
 * The inputs that do more than hold a text, in an edit form whose save leads
 * away (`SaveOnce.tsx`): one of each kind that opens a popup elsewhere in the
 * page, takes files, or sends requests of its own.
 *
 * Which resource's form has which: the record picker the posts and the menu
 * items; the dish picker the canteen days; the picker of the media library the
 * partner banners and the Diáktoll issues; one image the authors, the
 * colleagues and the posts; a gallery the posts; a calendar the posts, the
 * events, the notices, the canteen days and the Diáktoll issues; a colour the
 * labels, the events and the posts. The body editor of the posts and the pages
 * has a file of its own (`SaveOnce.body.test.tsx`). The week editor of the
 * canteen and the site settings stay on their page, so they never close, and
 * keep what changes during a save (`canteen-weeks/CanteenWeekPage.test.tsx`,
 * `SaveOnce.edit.test.tsx`).
 *
 * Each popup is open before the press, which comes as a submit event: a click
 * on a save button would close it. Then somebody goes on in it, as if nothing
 * had been pressed. The save is refused, and the next one shows that nothing
 * of that reached the form, and that the input works again.
 */
import { render, screen, waitFor, fireEvent } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  HttpError,
  ResourceContextProvider,
  ResourceDefinitionContextProvider,
  TestMemoryRouter,
  testDataProvider,
  type DataProvider,
} from "ra-core"
import pick from "lodash/pick"
import type { ReactNode } from "react"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { DishPickerResponse } from "@/bindings/DishPickerResponse"
import type { DishResponse } from "@/bindings/DishResponse"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { RadioButtonGroupInput } from "@/components/admin"
import { CalendarClockProvider } from "@/components/day-calendar/CalendarClock"
import type { DishPickerMethods } from "@/data-provider/dish-picker-methods"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { NOW, held, settled } from "@/test/saved-form"

import { ColorInput } from "./ColorInput"
import { DateInput } from "./DateInput"
import { GalleryInput } from "./GalleryInput"
import { ImageInput } from "./ImageInput"
import { LibraryFileInput } from "./LibraryFileInput"
import { RecordPicker } from "./RecordPicker"
import { ResourceEdit, ResourceForm } from "./ResourceForms"
import { DishSlotsInput } from "./canteen-days/DishSlotsInput"

/** The version of every invented record. */
const V = "2026-12-20T10:00:00.000000Z"

/** The records that the record picker offers. */
const LABELS = [
  { id: 1, name: "Hírek", color: "#1E88E5", version: V },
  { id: 2, name: "Sport", color: "#E53935", version: V },
]

/** The dishes of the edited day. */
const DISHES: readonly DishResponse[] = [
  { id: 3, name: "Gulyásleves", course: "soup", version: V },
  { id: 8, name: "Rántott sajt", course: "main_dish", version: V },
]

/** What the dish picker offers for any term: nothing, so „Új étel”. */
const NO_DISH: DishPickerResponse = { groups: [] }

/** The one file of the media library. */
const LIBRARY_FILE: MediaEntryResponse = {
  id: "uploads/uj.jpg",
  name: "uj.jpg",
  kind: "image",
  size: 1024,
  modified_at: "2026-12-18T08:00:00Z",
  src: "/storage/uploads/uj.jpg",
  public_url: "https://example.org/storage/uploads/uj.jpg",
}

/** A file from the disk. */
const PNG = new File(["x"], "udvar.png", { type: "image/png" })

/** What a save sends. */
interface Sent {
  readonly data: Readonly<Record<string, unknown>>
}

/** The provider's `update`, which each test answers. */
const update = vi.fn<(resource: string, params: Sent) => Promise<never>>()

/** The provider's list, which the pickers read. */
const getList = vi.fn((resource: string) =>
  Promise.resolve(
    resource === "media"
      ? { data: [LIBRARY_FILE], total: 1 }
      : { data: LABELS, total: LABELS.length }
  )
)

/** The dish picker's own two requests. */
const getDishPicker = vi.fn<DishPickerMethods["getDishPicker"]>()
const createDishInPicker = vi.fn<DishPickerMethods["createDishInPicker"]>()

/** One kind of input. */
interface Kind {
  /** What it is, for the test's name. */
  readonly name: string
  /** The resource whose texts it takes. */
  readonly resource: string
  /** The input. */
  readonly input: ReactNode
  /** The edited record, without its id and version. */
  readonly record: Readonly<Record<string, unknown>>
  /** The name of the button that opens its popup; none without one. */
  readonly opener?: RegExp
  /** Goes on in the open popup, and stops right before the change. */
  readonly prepare?: () => Promise<unknown>
  /**
   * Makes the change, for which {@link prepare} has got ready. While the form
   * is closed it does what it can.
   */
  readonly change: () => Promise<void>
  /** What the form sends once the change went in. */
  readonly changed: Readonly<Record<string, unknown>>
}

/**
 * Clicks a button or an entry of the page, also behind an open dialog.
 *
 * @param role - its role.
 * @param name - its name.
 */
async function click(role: string, name: string | RegExp): Promise<void> {
  await userEvent.click(await screen.findByRole(role, { name, hidden: true }))
}

const { gallery, library_file } = hu.app.form
const { labels, color, index_image } = hu.resources.posts.fields

/** One input of each kind. */
const KINDS: readonly Kind[] = [
  {
    name: "a record picker",
    resource: "posts",
    input: (
      <RecordPicker
        source="labels"
        label="resources.posts.fields.labels"
        reference="labels"
        multiple
      />
    ),
    record: { labels: [1] },
    opener: new RegExp(`^${labels} `),
    prepare: () => screen.findByRole("option", { name: "Sport" }),
    change: () => click("option", "Sport"),
    changed: { labels: [1, 2] },
  },
  {
    name: "a dish picker, which creates a dish",
    resource: "canteen_days",
    input: <DishSlotsInput />,
    record: { dish_ids: [3, 8] },
    opener: /^3\. étel/,
    prepare: async () => {
      await userEvent.type(await screen.findByRole("combobox"), "Kakaós csiga")
      await screen.findByRole("option", { name: /Kakaós csiga/ })
    },
    change: () => click("option", /Kakaós csiga/),
    changed: { dish_ids: [3, 8, 12] },
  },
  {
    name: "a file of the media library",
    resource: "banners",
    input: (
      <LibraryFileInput
        source="image"
        kind="image"
        helperText="resources.banners.help.image"
        noPickerHelperText="resources.banners.help.image_no_picker"
      />
    ),
    record: { image: "uploads/regi.jpg" },
    opener: new RegExp(library_file.replace),
    prepare: () => screen.findByRole("button", { name: /^uj\.jpg/ }),
    change: () => click("button", /^uj\.jpg/),
    changed: { image: "uploads/uj.jpg" },
  },
  {
    name: "an image from the disk",
    resource: "posts",
    input: <ImageInput source="index_image" />,
    record: { index_image: "/storage/uploads/posts/7/regi.jpg" },
    change: () =>
      userEvent.upload(
        screen.getByLabelText(new RegExp(`^${index_image}`), {
          selector: "input",
        }),
        PNG
      ),
    changed: { index_image: PNG },
  },
  {
    name: "a gallery",
    resource: "posts",
    input: <GalleryInput source="images" />,
    record: { images: ["/storage/uploads/posts/7/egy.jpg"] },
    change: () => click("button", gallery.remove.replace("%{name}", "1. kép")),
    changed: { images: [] },
  },
  {
    name: "a day's calendar",
    resource: "posts",
    input: <DateInput source="date" />,
    record: { date: "2026-10-24" },
    opener: new RegExp(`^${hu.resources.posts.fields.date}`),
    prepare: () => screen.findByRole("dialog"),
    change: () => click("button", "2026. október 25., vasárnap"),
    changed: { date: "2026-10-25" },
  },
  {
    name: "a colour",
    resource: "posts",
    input: <ColorInput source="color" />,
    record: { color: "#1E88E5" },
    change: async () => {
      // What the browser's own colour dialog does.
      fireEvent.change(
        screen.getByLabelText(new RegExp(color), {
          selector: 'input[type="color"]',
        }),
        { target: { value: "#e53935" } }
      )
      await settled()
    },
    changed: { color: "#e53935" },
  },
  {
    name: "a choice of a few",
    resource: "posts",
    input: (
      <RadioButtonGroupInput
        source="title"
        choices={[
          { id: "a", name: "Egyik" },
          { id: "b", name: "Másik" },
        ]}
        translateChoice={false}
      />
    ),
    record: { title: "a" },
    change: () => click("radio", "Másik"),
    changed: { title: "b" },
  },
]

/**
 * Mounts the edit page of record 7 with one input.
 *
 * @param kind - the input.
 * @returns the page's form.
 */
async function mount({ resource, input, record }: Kind) {
  const dataProvider = {
    ...testDataProvider({
      getOne: (() =>
        Promise.resolve({
          data: { id: 7, version: V, ...record },
        })) as unknown as DataProvider["getOne"],
      getMany: ((reference: string, { ids }: { ids: readonly unknown[] }) =>
        Promise.resolve({
          data: (reference === "dishes" ? DISHES : LABELS).filter(({ id }) =>
            ids.includes(id)
          ),
        })) as unknown as DataProvider["getMany"],
      getList: getList as unknown as DataProvider["getList"],
      update: update as unknown as DataProvider["update"],
    }),
    getDishPicker,
    createDishInPicker,
  }
  render(
    <TestMemoryRouter initialEntries={[`/${resource}/7`]}>
      <CoreAdminContext
        dataProvider={dataProvider}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      >
        <CalendarClockProvider now={() => NOW}>
          <ResourceDefinitionContextProvider
            definitions={{
              [resource]: { name: resource, hasCreate: true, hasEdit: true },
            }}
          >
            <ResourceContextProvider value={resource}>
              <ResourceEdit id={7}>
                <ResourceForm>{input}</ResourceForm>
              </ResourceEdit>
            </ResourceContextProvider>
          </ResourceDefinitionContextProvider>
        </CalendarClockProvider>
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  const save = await screen.findByRole("button", {
    name: hu.app.form.save_and_back,
  })
  return save.closest("form")!
}

/**
 * Opens an input's popup, up to right before the change.
 *
 * @param kind - the input; nothing happens for one without a popup.
 */
async function open({ opener, prepare }: Kind): Promise<void> {
  if (opener !== undefined) {
    await click("button", opener)
    await prepare?.()
  }
}

/**
 * What a save sent of the input's field.
 *
 * @param call - the save's number, from 0.
 * @param kind - the input.
 */
const sent = (call: number, { record }: Kind) =>
  pick(update.mock.calls[call]?.[1].data, Object.keys(record))

beforeEach(() => {
  update.mockReset()
  getList.mockClear()
  getDishPicker.mockReset().mockResolvedValue({ data: NO_DISH })
  createDishInPicker.mockReset().mockResolvedValue({
    data: { id: 12, name: "Kakaós csiga", course: "dessert", version: V },
  })
  // ra-core logs every refused save.
  vi.spyOn(console, "error").mockImplementation(() => undefined)
})

describe("an input of an edit form whose save leads away", () => {
  it.each(KINDS)(
    "changes nothing after the press, and works again after a refusal: $name",
    async (kind) => {
      const answer = held<never>()
      update
        .mockReturnValueOnce(answer.promise)
        .mockRejectedValue(new HttpError("errors.forbidden", 403))
      const form = await mount(kind)
      await open(kind)
      const asked = getList.mock.calls.length + getDishPicker.mock.calls.length
      fireEvent.submit(form)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(1)
      })
      await kind.change()
      await settled()
      // Nothing went out in its name.
      expect(createDishInPicker).not.toHaveBeenCalled()
      expect(getList.mock.calls.length + getDishPicker.mock.calls.length).toBe(
        asked
      )

      answer.refuse(new HttpError("errors.forbidden", 403))
      await settled()
      fireEvent.submit(form)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(2)
      })
      await settled()
      expect(sent(0, kind)).toEqual(kind.record)
      expect(sent(1, kind)).toEqual(kind.record)

      await kind.change()
      await settled()
      fireEvent.submit(form)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(3)
      })
      expect(sent(2, kind)).toEqual(kind.changed)
    }
  )

  it.each(KINDS.filter(({ opener }) => opener !== undefined))(
    "opens no popup after the press: $name",
    async (kind) => {
      update.mockReturnValue(held<never>().promise)
      const form = await mount(kind)
      fireEvent.submit(form)
      await waitFor(() => {
        expect(update).toHaveBeenCalledTimes(1)
      })
      const asked = getList.mock.calls.length + getDishPicker.mock.calls.length
      const opener = screen.getByRole("button", { name: kind.opener })
      await userEvent.click(opener)
      opener.focus()
      await userEvent.keyboard("{Enter} {ArrowDown}")
      await settled()
      expect(screen.queryByRole("dialog")).toBeNull()
      expect(screen.queryByRole("option")).toBeNull()
      expect(screen.queryByRole("combobox")).toBeNull()
      expect(getList.mock.calls.length + getDishPicker.mock.calls.length).toBe(
        asked
      )
    }
  )
})

describe("a dish that a picker was creating at the press", () => {
  it("is in the form after a refusal: it was asked for before", async () => {
    const answer = held<never>()
    const dish = held<{ data: DishResponse }>()
    createDishInPicker.mockReturnValue(dish.promise)
    update
      .mockReturnValueOnce(answer.promise)
      .mockReturnValueOnce(held<never>().promise)
    const kind = KINDS[1]!
    const form = await mount(kind)
    await open(kind)
    await kind.change()
    expect(createDishInPicker).toHaveBeenCalledTimes(1)
    fireEvent.submit(form)
    await waitFor(() => {
      expect(update).toHaveBeenCalledTimes(1)
    })
    dish.letGo({
      data: { id: 12, name: "Kakaós csiga", course: "dessert", version: V },
    })
    await settled()
    answer.refuse(new HttpError("errors.forbidden", 403))
    await settled()
    fireEvent.submit(form)
    await waitFor(() => {
      expect(update).toHaveBeenCalledTimes(2)
    })
    expect(sent(0, kind)).toEqual(kind.record)
    expect(sent(1, kind)).toEqual(kind.changed)
  })
})
