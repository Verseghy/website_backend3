/**
 * The label forms (parity LBL-02; SHR-05, SHR-06, SHR-07, SHR-18) in the
 * whole admin over the fake admin API of `src/test/labels-admin.tsx`: the
 * fields with their markers, each way of saving, the refusals at their
 * inputs, and the access gates. As the first resource with forms, they also
 * test what every resource form shares: `ResourceForms`, `SaveToolbar`,
 * `ColorInput` and the field errors of `write-handlers.ts`.
 */
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { AccessAction } from "@/bindings/AccessAction"
import { hu } from "@/i18n/hu"
import { accessChecksAnswered } from "@/test/access-checks"
import {
  LABEL_EDITOR,
  mountLabelsAdmin,
  refusal,
  type LabelFixture,
} from "@/test/labels-admin"
import { overtakenRead } from "@/test/overtaken-read"

/** The version of the second label as the form reads it (ADR 0064). */
const LABEL_VERSION = "2026-11-30T07:00:00.000002Z"

/** Two invented labels; the first one's name is longer than a list cell. */
const LABELS: readonly LabelFixture[] = [
  {
    id: 1,
    name: "Nagyon hosszú nevű próbacímke a negyven betűn túl",
    color: "#1E88E5",
  },
  { id: 2, name: "Hírek", color: "#E53935", version: LABEL_VERSION },
]

const { save_and_back, save_and_edit, save_and_new, pick_color } = hu.app.form

/**
 * Mounts the admin at `entry` with {@link LABELS}.
 *
 * @param entry - the initial path.
 * @param access - the account's actions on labels.
 * @returns as `mountLabelsAdmin`.
 */
function mount(entry: string, access?: AccessAction[]) {
  return mountLabelsAdmin(
    entry,
    LABELS,
    access === undefined
      ? LABEL_EDITOR
      : { ...LABEL_EDITOR, access: { labels: access } }
  )
}

/** The name input, once the form is on screen. */
const nameInput = () => screen.findByRole("textbox", { name: /^Név/ })

/** The colour's text input. */
const colourInput = () => screen.getByRole("textbox", { name: /^Szín/ })

/** The browser's colour picker. */
const picker = () => screen.getByLabelText(pick_color)

/**
 * Clicks a button of the toolbar.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

/**
 * Fills the form.
 *
 * @param name - the name to type.
 * @param colour - the colour to type.
 */
async function fill(name: string, colour: string): Promise<void> {
  const input = await nameInput()
  await userEvent.clear(input)
  await userEvent.type(input, name)
  await userEvent.clear(colourInput())
  await userEvent.type(colourInput(), colour)
}

/**
 * Waits until the admin is at `path`.
 *
 * @param router - the mounted admin's router.
 * @param path - the expected path.
 */
async function arrivedAt(
  router: ReturnType<typeof mount>["router"],
  path: string
): Promise<void> {
  await waitFor(() => expect(router.state.location.pathname).toBe(path))
}

/**
 * Silences ra-core's log of a rejected data-provider call, which the test
 * setup would fail the test for.
 */
function expectLoggedRejection(): void {
  vi.spyOn(console, "error").mockImplementation(() => undefined)
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("creating a label", () => {
  it("marks both fields as required and refuses them empty, without a request", async () => {
    const { api } = mount("/admin/labels/create")
    expect(
      await screen.findByRole("heading", { name: "Címke létrehozása" })
    ).toBeInTheDocument()
    for (const input of [await nameInput(), colourInput()]) {
      expect(input).toHaveValue("")
      expect(input).toBeRequired()
      expect(
        within(
          input.closest('[data-slot="form-item"]') as HTMLElement
        ).getByText("*", { exact: false, selector: '[aria-hidden="true"]' })
      ).toBeInTheDocument()
    }
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      2
    )
    expect(api.saves).toEqual([])
  })

  it("saves the two fields and goes back to the list", async () => {
    const { api, router } = mount("/admin/labels/create")
    await fill("Sport", "#43A047")
    await click(save_and_back)
    // Before the list: the notice is gone after four seconds.
    expect(
      await screen.findByText(hu.ra.notification.created)
    ).toBeInTheDocument()
    await arrivedAt(router, "/admin/labels")
    expect(await screen.findByText("Sport")).toBeInTheDocument()
    expect(api.saves).toEqual([
      { request: "POST /labels", body: { name: "Sport", color: "#43A047" } },
    ])
  })

  it("saves on Enter like „Mentés és vissza”", async () => {
    const { api, router } = mount("/admin/labels/create")
    await fill("Sport", "#43A047{Enter}")
    await arrivedAt(router, "/admin/labels")
    expect(api.saves).toHaveLength(1)
  })

  it("saves and opens the new label's edit page", async () => {
    const { router } = mount("/admin/labels/create")
    await fill("Sport", "#43A047")
    await click(save_and_edit)
    // Before the next page: the notice is gone after four seconds.
    expect(await screen.findAllByText(hu.ra.notification.created)).toHaveLength(
      1
    )
    expect(
      await screen.findByRole("heading", { name: "Címke szerkesztése: Sport" })
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/labels/3")
  })

  it("saves and starts another with an empty form", async () => {
    const { api, router } = mount("/admin/labels/create")
    await fill("Sport", "#43A047")
    await click(save_and_new)
    await waitFor(async () => expect(await nameInput()).toHaveValue(""))
    expect(colourInput()).toHaveValue("")
    expect(router.state.location.pathname).toBe("/admin/labels/create")

    await fill("Verseny", "#8E24AA")
    await click(save_and_back)
    await arrivedAt(router, "/admin/labels")
    expect(api.saves.map(({ body }) => body)).toEqual([
      { name: "Sport", color: "#43A047" },
      { name: "Verseny", color: "#8E24AA" },
    ])
  })
})

describe("what is read while a save is on its way", () => {
  /** What another page may show of a label. */
  const LIST = ["labels", "getList", { filter: {} }]
  const NAMES = ["labels", "getMany", { ids: ["2"] }]
  const HISTORY = ["labels", "history", "2", "getRevisions"]
  const RECORD = ["labels", "getOne", { id: "2", meta: { page: "another" } }]

  it.each([
    ["a list", LIST],
    ["the names", NAMES],
    ["the record", RECORD],
    ["the history", HISTORY],
  ])("is read again after an edit: %s", async (_what, queryKey) => {
    const { api, queryClient } = mount("/admin/labels/2")
    await fill("Hírek és események", "#E53935")
    const letGo = api.holdNextSave()
    await click(save_and_edit)
    await waitFor(() => expect(api.saves).toHaveLength(1))
    const page = overtakenRead(queryClient, queryKey)
    letGo()
    await screen.findByText("Módosítva")
    await page.expectNewAnswer()
  })

  it.each([
    ["before the press", true],
    ["after the press", false],
  ])(
    "is read again after a create: a list asked %s",
    async (_when, isEarly) => {
      const { api, queryClient, router } = mount("/admin/labels/create")
      await fill("Sport", "#43A047")
      const early = isEarly ? overtakenRead(queryClient, LIST) : undefined
      const letGo = api.holdNextSave()
      await click(save_and_edit)
      await waitFor(() => expect(api.saves).toHaveLength(1))
      const list = early ?? overtakenRead(queryClient, LIST)
      letGo()
      await arrivedAt(router, "/admin/labels/3")
      await list.expectNewAnswer()
    }
  )
})

describe("the colour", () => {
  it("is one value for the text input and the picker", async () => {
    const { api } = mount("/admin/labels/create")
    await fill("Sport", "#43a047")
    expect(picker()).toHaveValue("#43a047")

    fireEvent.change(picker(), { target: { value: "#8e24aa" } })
    expect(colourInput()).toHaveValue("#8e24aa")
    await click(save_and_back)
    await waitFor(() => {
      expect(api.saves[0]?.body).toEqual({ name: "Sport", color: "#8e24aa" })
    })
  })

  it("leaves the picker all but white while the text is no colour", async () => {
    mount("/admin/labels/create")
    await fill("Sport", "#43A")
    expect(picker()).toHaveValue("#fefefe")
    expect(colourInput()).toHaveValue("#43A")
  })

  it("can be picked white in an empty field", async () => {
    mount("/admin/labels/create")
    await nameInput()
    // As in a browser, picking the colour already shown would be no change.
    fireEvent.change(picker(), { target: { value: "#ffffff" } })
    expect(colourInput()).toHaveValue("#ffffff")
  })
})

describe("editing a label", () => {
  it("shows the full name, which the list cuts (SHR-05), and goes back to the list", async () => {
    const { api, router } = mount("/admin/labels/1")
    expect(await nameInput()).toHaveValue(LABELS[0].name)
    expect(colourInput()).toHaveValue("#1E88E5")
    await fill("Rövid", "#1E88E5")
    await click(save_and_back)
    await arrivedAt(router, "/admin/labels")
    expect(await screen.findByText("Rövid")).toBeInTheDocument()
    // The record's id stays out of the body: the server refuses it (SHR-10).
    // The version is the one that the fake API gave the label (ADR 0064).
    expect(api.saves).toEqual([
      {
        request: "PUT /labels/1",
        body: {
          name: "Rövid",
          color: "#1E88E5",
          version: "2026-11-30T08:00:00.000001Z",
        },
      },
    ])
  })

  it("saves and stays, with the values as the server stored them", async () => {
    const { api, router } = mount("/admin/labels/2")
    // The stored label does not change, so only the form's own reset can
    // drop the space.
    await fill("Hírek ", "#E53935")
    await click(save_and_edit)
    await waitFor(async () => expect(await nameInput()).toHaveValue("Hírek"))
    expect(api.saves).toHaveLength(1)
    expect(router.state.location.pathname).toBe("/admin/labels/2")
    expect(await screen.findAllByText("Módosítva")).toHaveLength(1)
  })

  it("saves and stays, with what was typed while the save was under way", async () => {
    const { api, router } = mount("/admin/labels/2")
    await fill("Hírek A", "#43A047 ")
    const letGo = api.holdNextSave()
    await click(save_and_edit)
    await waitFor(() => expect(api.saves).toHaveLength(1))
    await userEvent.type(await nameInput(), "BC")
    letGo()
    // The page's title shows the stored record, so ra-core has it too.
    expect(
      await screen.findByRole("heading", {
        name: "Címke szerkesztése: Hírek A",
      })
    ).toBeInTheDocument()
    await waitFor(() => expect(colourInput()).toHaveValue("#43A047"))
    expect(await nameInput()).toHaveValue("Hírek ABC")

    await click(save_and_back)
    await arrivedAt(router, "/admin/labels")
    // The second save is based on the version that the first one stored,
    // which the form noted as its own (ADR 0064).
    expect(api.saves.map(({ body }) => body)).toEqual([
      { name: "Hírek A", color: "#43A047 ", version: LABEL_VERSION },
      {
        name: "Hírek ABC",
        color: "#43A047",
        version: "2026-11-30T08:00:00.000002Z",
      },
    ])
  })

  it("saves and opens an empty create form", async () => {
    const { router } = mount("/admin/labels/2")
    await fill("Hírek és események", "#E53935")
    await click(save_and_new)
    expect(
      await screen.findByRole("heading", { name: "Címke létrehozása" })
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/labels/create")
    expect(await nameInput()).toHaveValue("")
  })

  it("offers no „Törlés” to an account that may not delete", async () => {
    // What it does for one that may: `trash/trash.test.tsx`.
    const { queryClient } = mount("/admin/labels/2", ["list", "show", "edit"])
    await screen.findByRole("button", { name: save_and_back })
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("leaves with „Mégse” to the list, saving nothing", async () => {
    const { api, router } = mount("/admin/labels/2")
    await nameInput()
    await click(hu.ra.action.cancel)
    await arrivedAt(router, "/admin/labels")
    expect(api.saves).toEqual([])
  })
})

describe("a refused save", () => {
  it.each([
    [
      "a taken name (409)",
      refusal(409, "label.name_taken", "name", { name: "Hírek" }),
      "Név",
      "Már van „Hírek” nevű címke. A kis- és nagybetűk nem számítanak, ezért válassz másik nevet!",
    ],
    [
      "a name that is too long (422)",
      refusal(422, "field_too_long", "name", { max: 64 }),
      "Név",
      "Legfeljebb 64 karakter lehet.",
    ],
    [
      "a malformed colour (422)",
      refusal(422, "field_invalid_color", "color"),
      "Szín",
      hu.errors.field_invalid_color,
    ],
    [
      "a code this build does not know",
      refusal(422, "label.newer_rule", "name"),
      "Név",
      "English text",
    ],
  ])(
    "shows %s at its input and keeps the form, which can be saved again",
    async (_what, answer, label, message) => {
      const { api, router } = mount("/admin/labels/create")
      await fill("Sport", "#43A047")
      expectLoggedRejection()
      api.refuseNext(answer)
      await click(save_and_back)
      const input = screen.getByRole("textbox", {
        name: new RegExp(`^${label}`),
      })
      await waitFor(() => expect(input).toHaveAccessibleDescription(message))
      expect(input).toBeInvalid()
      expect(
        await screen.findByText(hu.ra.message.invalid_form)
      ).toBeInTheDocument()
      expect(router.state.location.pathname).toBe("/admin/labels/create")
      expect(await nameInput()).toHaveValue("Sport")

      await click(save_and_back)
      await arrivedAt(router, "/admin/labels")
      expect(api.saves).toHaveLength(2)
    }
  )

  it("shows a refusal of an edit at its input too", async () => {
    const { api } = mount("/admin/labels/1")
    await nameInput()
    expectLoggedRejection()
    api.refuseNext(refusal(409, "label.name_taken", "name", { name: "Hírek" }))
    await click(save_and_edit)
    await waitFor(async () =>
      expect(await nameInput()).toHaveAccessibleDescription(/^Már van „Hírek”/)
    )
  })

  it.each([
    ["the whole request", refusal(403, "forbidden"), hu.errors.forbidden],
    [
      "a field the form does not have, with the message's values",
      refusal(422, "field_too_long", "other", { max: 64 }),
      "Legfeljebb 64 karakter lehet.",
    ],
    [
      "a code this build does not know",
      refusal(409, "label.newer_rule"),
      "English text",
    ],
    [
      "a server out of reach",
      () => {
        throw new TypeError("Failed to fetch")
      },
      hu.ra.notification.http_error,
    ],
  ])(
    "notifies about %s and keeps the form, which can be saved again",
    async (_what, answer, message) => {
      const { api, router } = mount("/admin/labels/2")
      await nameInput()
      expectLoggedRejection()
      api.refuseNext(answer)
      await click(save_and_back)
      expect(await screen.findByText(message)).toBeInTheDocument()
      expect(router.state.location.pathname).toBe("/admin/labels/2")
      await click(save_and_back)
      await arrivedAt(router, "/admin/labels")
      expect(api.saves).toHaveLength(2)
    }
  )
})

describe("a refused create that no input can show", () => {
  it("is a notification with the message's values", async () => {
    const { api, router } = mount("/admin/labels/create")
    await fill("Sport", "#43A047")
    expectLoggedRejection()
    api.refuseNext(refusal(422, "field_too_long", "other", { max: 64 }))
    await click(save_and_new)
    expect(
      await screen.findByText("Legfeljebb 64 karakter lehet.")
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/labels/create")
    expect(await nameInput()).toHaveValue("Sport")
  })
})

describe("a label read again under an open form", () => {
  it("keeps the page and what was typed when the reading fails", async () => {
    const { api, router, queryClient } = mount("/admin/labels/2")
    await fill("Félkész", "#E53935")
    expectLoggedRejection()
    api.refuseNext(() => {
      throw new TypeError("Failed to fetch")
    })
    // What the header's refresh button does.
    await act(() => queryClient.invalidateQueries())
    expect(
      await screen.findByText(hu.ra.notification.http_error)
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/labels/2")
    expect(await nameInput()).toHaveValue("Félkész")
  })

  it("takes another editor's change only where nothing was typed", async () => {
    const { api, queryClient } = mount("/admin/labels/2")
    await userEvent.type(await nameInput(), " ma")
    api.changeElsewhere({ id: 2, name: "Más", color: "#8E24AA" })
    await act(() => queryClient.invalidateQueries())
    await waitFor(() => expect(colourInput()).toHaveValue("#8E24AA"))
    expect(await nameInput()).toHaveValue("Hírek ma")
  })
})

describe("a save over a newer version (ADR 0064)", () => {
  const { message, load, overwrite } = hu.app.form.stale_save

  /** The notice of a refused save, once it is on screen. */
  const staleNotice = () => screen.findByTestId("stale-save")

  /**
   * Opens label 2, types into its name, and has another editor save it.
   *
   * @returns as `mount`, and the label as the other editor saved it.
   */
  async function typedThenSavedElsewhere() {
    const mounted = mount("/admin/labels/2")
    await userEvent.type(await nameInput(), " ma")
    const other = mounted.api.changeElsewhere({
      id: 2,
      name: "Más",
      color: "#8E24AA",
    })
    return { ...mounted, other }
  }

  it("is refused, keeps what was typed and says what the two buttons do", async () => {
    const { api, router } = await typedThenSavedElsewhere()
    const read = api.stored(2)
    expectLoggedRejection()
    await click(save_and_back)
    const notice = await staleNotice()
    expect(notice).toHaveRole("alert")
    expect(notice).toHaveFocus()
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(notice).toHaveTextContent(message)
    // Based on the version that the form read, with the typed values.
    expect(api.saves.at(-1)?.body).toEqual({
      name: "Hírek ma",
      color: "#E53935",
      version: LABEL_VERSION,
    })
    expect(read?.name).toBe("Más")
    expect(router.state.location.pathname).toBe("/admin/labels/2")
    expect(await nameInput()).toHaveValue("Hírek ma")
    // Not a field's message, nor a notification besides the notice.
    expect(await nameInput()).not.toHaveAttribute("aria-invalid", "true")
  })

  it("is refused also when nothing was changed", async () => {
    const { api } = mount("/admin/labels/2")
    await nameInput()
    api.changeElsewhere({ id: 2, name: "Hírek", color: "#E53935" })
    expectLoggedRejection()
    await click(save_and_edit)
    await staleNotice()
    expect(api.saves.at(-1)?.body).toMatchObject({ version: LABEL_VERSION })
  })

  it("loads the newer version in the place of what was typed", async () => {
    const { api, other } = await typedThenSavedElsewhere()
    expectLoggedRejection()
    await click(save_and_edit)
    const notice = await staleNotice()
    await userEvent.click(within(notice).getByRole("button", { name: load }))
    await waitFor(() => expect(screen.queryByTestId("stale-save")).toBeNull())
    expect(await nameInput()).toHaveValue("Más")
    expect(colourInput()).toHaveValue("#8E24AA")
    // The next save is based on the version that was loaded, and is stored.
    await userEvent.type(await nameInput(), " is")
    await click(save_and_edit)
    await waitFor(() =>
      expect(api.saves.at(-1)?.body).toEqual({
        name: "Más is",
        color: "#8E24AA",
        version: other.version,
      })
    )
    await waitFor(() => expect(api.stored(2)?.name).toBe("Más is"))
  })

  it("saves over it on purpose, as the button that was pressed would have", async () => {
    const { api, router } = await typedThenSavedElsewhere()
    expectLoggedRejection()
    await click(save_and_back)
    const notice = await staleNotice()
    await userEvent.click(
      within(notice).getByRole("button", { name: overwrite })
    )
    // „Mentés és vissza” leads back to the list.
    await arrivedAt(router, "/admin/labels")
    expect(api.saves.at(-1)?.body).toEqual({
      name: "Hírek ma",
      color: "#E53935",
      version: LABEL_VERSION,
      overwrite: true,
    })
    expect(api.stored(2)).toMatchObject({ name: "Hírek ma", color: "#E53935" })
  })

  it("stays based on the version that was typed into when the record is read again", async () => {
    const { api, queryClient } = await typedThenSavedElsewhere()
    await act(() => queryClient.invalidateQueries())
    // The newer colour fills the input that nobody typed into…
    await waitFor(() => expect(colourInput()).toHaveValue("#8E24AA"))
    expectLoggedRejection()
    await click(save_and_edit)
    // …but the save would replace the newer name: it is refused.
    await staleNotice()
    expect(api.saves.at(-1)?.body).toMatchObject({ version: LABEL_VERSION })
  })

  it("moves on to the version that was read again while nothing was typed", async () => {
    const { api, queryClient } = mount("/admin/labels/2")
    await nameInput()
    const other = api.changeElsewhere({ id: 2, name: "Más", color: "#8E24AA" })
    await act(() => queryClient.invalidateQueries())
    await waitFor(async () => expect(await nameInput()).toHaveValue("Más"))
    await userEvent.type(await nameInput(), " ma")
    await click(save_and_edit)
    await waitFor(() =>
      expect(api.saves.at(-1)?.body).toEqual({
        name: "Más ma",
        color: "#8E24AA",
        version: other.version,
      })
    )
    expect(screen.queryByTestId("stale-save")).toBeNull()
  })

  it("is not refused for the form's own earlier save", async () => {
    const { api } = mount("/admin/labels/2")
    await userEvent.type(await nameInput(), " ma")
    await click(save_and_edit)
    await waitFor(() => expect(api.stored(2)?.name).toBe("Hírek ma"))
    await userEvent.type(await nameInput(), "!")
    await click(save_and_edit)
    await waitFor(() => expect(api.stored(2)?.name).toBe("Hírek ma!"))
    expect(screen.queryByTestId("stale-save")).toBeNull()
  })
})

describe("a label that cannot be read", () => {
  it.each([
    ["is missing", refusal(404, "not_found"), hu.errors.not_found],
    [
      "is out of reach",
      () => {
        throw new TypeError("Failed to fetch")
      },
      hu.ra.notification.http_error,
    ],
  ])(
    "says so when it %s, and leads to the list",
    async (_w, answer, message) => {
      expectLoggedRejection()
      const { api, router } = mount("/admin")
      await screen.findByTestId("dashboard")
      api.refuseNext(answer)
      await router.navigate("/admin/labels/1")
      expect(await screen.findByText(message)).toBeInTheDocument()
      await arrivedAt(router, "/admin/labels")
      expect(
        screen.queryByText(hu.ra.notification.item_doesnt_exist)
      ).toBeNull()
    }
  )
})

describe("the save toolbar's access gates (ADR 0007 §7)", () => {
  it("hides „Mentés és új” from an account that may not create", async () => {
    const { queryClient } = mount("/admin/labels/2", ["list", "show", "edit"])
    await screen.findByRole("button", { name: save_and_back })
    await accessChecksAnswered(queryClient)
    expect(screen.getByRole("button", { name: save_and_edit })).toBeEnabled()
    expect(screen.queryByRole("button", { name: save_and_new })).toBeNull()
  })

  it("hides „Mentés és szerkesztés” from an account that may not edit", async () => {
    const { queryClient } = mount("/admin/labels/create", ["list", "create"])
    await screen.findByRole("button", { name: save_and_back })
    await accessChecksAnswered(queryClient)
    expect(screen.getByRole("button", { name: save_and_new })).toBeEnabled()
    expect(screen.queryByRole("button", { name: save_and_edit })).toBeNull()
  })
})
