/**
 * The event forms (parity EVT-02, EVT-03, EVT-04; SHR-07, SHR-08, SHR-18;
 * ADR 0010, ADR 0021 §5) in the whole admin over one `fetch` stub: the
 * fields, what each save sends, the start and the end as Budapest wall times
 * typed and picked on the 24-hour clock and sent unconverted, a whole-day
 * event, the refusals at their inputs, a save refused for a newer version,
 * the edit page's „Törlés”, and the history with its wall times and a
 * revert. What every resource form shares
 * is tested with the labels (`labels/LabelForm.test.tsx`, `history/`), and
 * the date and time input alone in `WallTimeInput.test.tsx`. The rules are
 * the server's (`tests/requests/admin_events_write.rs`, and
 * `e2e/event-forms.spec.ts` against backend3).
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { EventResponse } from "@/bindings/EventResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { AFTER_NAVIGATION, refusal } from "@/test/labels-admin"
import { held } from "@/test/saved-form"

/**
 * The admin's clock: 2026-12-21 in Budapest, the month that the calendar
 * opens on over an empty field.
 */
const NOW = Date.parse("2026-12-21T10:00:00Z")

/**
 * An invented event whose end has a legacy picker second (ADR 0010,
 * "Context").
 */
const EVENT: EventResponse = {
  id: 7,
  title: "Őszi próbatúra",
  description: "Háromnapos kirándulás",
  color: "#FDD835",
  starts_at: "2026-10-24 19:00:00",
  ends_at: "2026-10-26 18:00:52",
  version: "2026-12-11T08:00:00.000001Z",
}

/**
 * An invented account with every event action but the delete and the
 * permanent delete, so that the tests of the forms see no „Törlés”.
 */
const ME: MeResponse = {
  pid: "3e7a1c95-2b4d-4f08-a6c3-9d1e5f7b2a40",
  name: "Próba Titkár",
  email: "titkar@example.test",
  scope: "admin",
  roles: ["secretary"],
  permissions: ["edit events", "edit canteens", "edit colleagues"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { events: ["list", "show", "create", "edit", "history"] },
}

/** The event's two revisions, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-10T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  actor: { kind: "user", name: ME.name, active: true },
}))

/**
 * The fields of revision 1, as the server sends them: the start and the end
 * as wall times. It started an hour earlier, in the repeated autumn hour.
 */
const FIRST_REVISION: RevisionFieldsResponse = {
  revision_no: 1,
  fields: [
    { name: "title", value: "Próbatúra", purged_ids: [] },
    { name: "description", value: null, purged_ids: [] },
    { name: "color", value: "#43A047", purged_ids: [] },
    { name: "starts_at", value: "2026-10-25 02:30:00", purged_ids: [] },
    { name: "ends_at", value: "2026-10-26 18:00:52", purged_ids: [] },
  ],
}

/** The fields of revision 2: the stored event. */
const SECOND_REVISION: RevisionFieldsResponse = {
  revision_no: 2,
  fields: (
    ["title", "description", "color", "starts_at", "ends_at"] as const
  ).map((name) => ({ name, value: EVENT[name], purged_ids: [] })),
}

const { save_and_back, save_and_edit } = hu.app.form
const { fields, help } = hu.resources.events

/**
 * Mounts the admin at `entry` over a stub that answers `event` to every read
 * and save of an event.
 *
 * @param entry - the initial path.
 * @param options - `event`: the stored event, {@link EVENT} by default;
 *   `refuse`: the answer to the first save, if it is refused; `release`:
 *   what that answer waits for, nothing by default; `me`: the signed-in
 *   account, {@link ME} by default.
 * @returns the memory router, the query client, and the saves received so
 *   far, each as its method and path and its body, parsed (`null` for none).
 */
function mount(
  entry: string,
  {
    event = EVENT,
    refuse,
    release,
    me = ME,
  }: {
    event?: EventResponse
    refuse?: () => Response
    release?: Promise<void>
    me?: MeResponse
  } = {}
) {
  const saves: [string, unknown][] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const isFirst = saves.length === 0
      // A delete sends no body.
      const body = init?.body == null ? null : JSON.parse(String(init.body))
      saves.push([`${method} ${path}`, body])
      if (isFirst && refuse !== undefined) {
        await release
        return refuse()
      }
      return Response.json(event, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/events":
        return Response.json({ data: [event], total: 1 })
      case "/events/7":
        return Response.json(event)
      case "/events/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/events/7/revisions/1":
        return Response.json(FIRST_REVISION)
      case "/events/7/revisions/2":
        return Response.json(SECOND_REVISION)
      case "/events/7/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const queryClient = new QueryClient()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...providers,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(providers)}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => NOW}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return { router, queryClient, saves }
}

/** The title input, once the form is on screen. */
const titleInput = () => screen.findByRole("textbox", { name: /^Cím/ })

/** The description's textarea. */
const descriptionInput = () => screen.getByRole("textbox", { name: /^Leírás/ })

/** The colour's text input. */
const colourInput = () => screen.getByRole("textbox", { name: /^Szín/ })

/** The start's date and time input. */
const startInput = () => screen.getByRole("textbox", { name: /^Kezdete/ })

/** The end's date and time input. */
const endInput = () => screen.getByRole("textbox", { name: /^Vége/ })

/**
 * Picks a day in the calendar of the start or the end.
 *
 * @param field - the start of the field's label, which names its calendar
 *   button too.
 * @param day - the day's name in the calendar, such as
 *   „2026. december 1., kedd”, in the month that it opens on.
 */
async function pickDay(field: RegExp, day: string): Promise<void> {
  await userEvent.click(screen.getByRole("button", { name: field }))
  await userEvent.click(await screen.findByRole("button", { name: day }))
  await waitFor(() => {
    expect(screen.queryByRole("grid")).toBeNull()
  })
}

/**
 * Clicks a button of the page.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

/**
 * Replaces the text of an input.
 *
 * @param input - the input.
 * @param text - what to type; empty to leave it empty.
 */
async function retype(input: HTMLElement, text: string): Promise<void> {
  await userEvent.clear(input)
  if (text !== "") {
    await userEvent.type(input, text)
  }
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("creating an event", () => {
  it("requires the title, the colour, the start and the end, and refuses empty ones without a request (SHR-07)", async () => {
    const { saves } = mount("/admin/events/create")
    expect(
      await screen.findByRole("heading", { name: "Esemény létrehozása" })
    ).toBeInTheDocument()
    for (const input of [
      await titleInput(),
      colourInput(),
      startInput(),
      endInput(),
    ]) {
      expect(input).toBeRequired()
    }
    expect(descriptionInput()).not.toBeRequired()
    expect(descriptionInput().tagName).toBe("TEXTAREA")
    // The help texts under the times (SHR-08, EVT-03).
    expect(startInput()).toHaveAccessibleDescription(help.starts_at)
    expect(endInput()).toHaveAccessibleDescription(help.ends_at)
    // The kit's date and time input would follow the browser's language.
    expect(document.querySelector('input[type="datetime-local"]')).toBeNull()
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      4
    )
    expect(saves).toEqual([])
  })

  it("sends every field as typed, the times as Budapest wall times, unconverted", async () => {
    const { router, saves } = mount("/admin/events/create")
    await userEvent.type(await titleInput(), " Őszi próbatúra ")
    await userEvent.type(descriptionInput(), "Első nap{Enter}Második nap")
    await userEvent.type(colourInput(), "#FDD835")
    await userEvent.type(startInput(), "2026. 10. 24. 19:00")
    await userEvent.type(endInput(), "2026.10.26. 18:00")
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/events")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      [
        "POST /events",
        {
          title: " Őszi próbatúra ",
          description: "Első nap\nMásodik nap",
          color: "#FDD835",
          starts_at: "2026-10-24 19:00:00",
          ends_at: "2026-10-26 18:00:00",
        },
      ],
    ])
  })

  it("makes a whole-day event of two picked days, 00:00 to 23:59 (EVT-03)", async () => {
    const { saves } = mount("/admin/events/create")
    await userEvent.type(await titleInput(), "Cukrászati próbanap")
    await userEvent.type(colourInput(), "#43A047")
    await pickDay(/^Kezdete/, "2026. december 1., kedd")
    await pickDay(/^Vége/, "2026. december 1., kedd")
    expect(startInput()).toHaveValue("2026. 12. 01. 00:00")
    expect(endInput()).toHaveValue("2026. 12. 01. 23:59")
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "POST /events",
          {
            title: "Cukrászati próbanap",
            description: null,
            color: "#43A047",
            starts_at: "2026-12-01 00:00:00",
            ends_at: "2026-12-01 23:59:00",
          },
        ],
      ])
    })
  })

  it("refuses a text that names no time without a request", async () => {
    const { saves } = mount("/admin/events/create")
    await userEvent.type(await titleInput(), "Túra")
    await userEvent.type(colourInput(), "#43A047")
    await userEvent.type(startInput(), "holnap 9-kor")
    await userEvent.type(endInput(), "2026. 10. 24. 25:00")
    await click(save_and_back)
    await waitFor(() => {
      expect(startInput()).toHaveAccessibleDescription(
        `${help.starts_at} ${hu.app.form.invalid_wall_time}`
      )
    })
    expect(endInput()).toHaveAccessibleDescription(
      `${help.ends_at} ${hu.app.form.invalid_wall_time}`
    )
    expect(saves).toEqual([])
  })
})

describe("editing an event", () => {
  it("shows the stored fields, the times as typed in Budapest, and sends them with the version", async () => {
    const { saves } = mount("/admin/events/7")
    expect(await titleInput()).toHaveValue(EVENT.title)
    expect(descriptionInput()).toHaveValue(EVENT.description)
    expect(colourInput()).toHaveValue(EVENT.color)
    expect(startInput()).toHaveValue("2026. 10. 24. 19:00")
    // The legacy second stays in sight, and so in the save.
    expect(endInput()).toHaveValue("2026. 10. 26. 18:00:52")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /events/7",
          {
            title: EVENT.title,
            description: EVENT.description,
            color: EVENT.color,
            starts_at: EVENT.starts_at,
            ends_at: EVENT.ends_at,
            version: EVENT.version,
          },
        ],
      ])
    })
  })

  it("sends a retyped time and an emptied description as none", async () => {
    const { saves } = mount("/admin/events/7")
    await titleInput()
    await userEvent.clear(descriptionInput())
    await retype(endInput(), "2026. 10. 26. 18:00")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /events/7",
          expect.objectContaining({
            description: null,
            starts_at: EVENT.starts_at,
            ends_at: "2026-10-26 18:00:00",
          }),
        ],
      ])
    })
  })

  it("keeps the time of a newly picked day", async () => {
    const { saves } = mount("/admin/events/7")
    await titleInput()
    await pickDay(/^Kezdete/, "2026. október 23., péntek")
    expect(startInput()).toHaveValue("2026. 10. 23. 19:00")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /events/7",
          expect.objectContaining({ starts_at: "2026-10-23 19:00:00" }),
        ],
      ])
    })
  })

  it("offers „Törlés”, which asks first and then moves the event to the trash and opens the list (EVT-04)", async () => {
    const me: MeResponse = {
      ...ME,
      access: { events: [...(ME.access.events ?? []), "delete", "restore"] },
    }
    const { router, saves } = mount("/admin/events/7", { me })
    await titleInput()
    await click(hu.ra.action.delete)
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(hu.trash.delete.question.replace("%{name}", EVENT.title))
    ).toBeInTheDocument()
    expect(saves).toEqual([])
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/events")
    })
    expect(saves).toEqual([["DELETE /events/7", null]])
    expect(
      await screen.findByText(
        hu.trash.delete.done.replace("%{name}", EVENT.title)
      )
    ).toBeInTheDocument()
  })

  it("offers no „Törlés” to an account that may not delete events", async () => {
    const { queryClient } = mount("/admin/events/7")
    await titleInput()
    // A missing button proves nothing until the questions have their answers.
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("shows the revisions' times as Budapest wall times, and loads one into the form for a revert", async () => {
    const { saves } = mount("/admin/events/7")
    await titleInput()
    await click(hu.history.title)
    // The comparison writes the times as the form does, the legacy second
    // included, never converted.
    for (const time of ["2026. 10. 25. 02:30", "2026. 10. 24. 19:00"]) {
      expect(await screen.findByRole("cell", { name: time })).toBeVisible()
    }
    expect(
      screen.getAllByRole("cell", { name: "2026. 10. 26. 18:00:52" })
    ).toHaveLength(2)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue("Próbatúra")
    })
    expect(descriptionInput()).toHaveValue("")
    expect(colourInput()).toHaveValue("#43A047")
    expect(startInput()).toHaveValue("2026. 10. 25. 02:30")
    expect(endInput()).toHaveValue("2026. 10. 26. 18:00:52")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /events/7",
          {
            title: "Próbatúra",
            description: null,
            color: "#43A047",
            starts_at: "2026-10-25 02:30:00",
            ends_at: "2026-10-26 18:00:52",
            revert_of: 1,
            version: EVENT.version,
          },
        ],
      ])
    })
  })
})

describe("a refused event", () => {
  it.each([
    [
      "a start that the clocks skip when summer time starts",
      refusal(422, "field_invalid_time", "starts_at"),
      startInput,
      `${help.starts_at} ${hu.errors.field_invalid_time}`,
    ],
    [
      "an end before the start",
      refusal(422, "event.ends_before_start", "ends_at"),
      endInput,
      `${help.ends_at} ${hu.errors["event.ends_before_start"]}`,
    ],
    [
      "a title that is too long",
      refusal(422, "field_too_long", "title", { max: 255 }),
      titleInput,
      "Legfeljebb 255 karakter lehet.",
    ],
    [
      "a description that is too long",
      refusal(422, "field_too_long", "description", { max: 1024 }),
      descriptionInput,
      "Legfeljebb 1024 karakter lehet.",
    ],
    [
      "a colour of another form",
      refusal(422, "field_invalid_color", "color"),
      colourInput,
      hu.errors.field_invalid_color,
    ],
  ])("shows %s at its input", async (_what, refuse, input, message) => {
    const { router, saves } = mount("/admin/events/create", { refuse })
    await userEvent.type(await titleInput(), "Túra")
    await userEvent.type(colourInput(), "#43A047")
    await userEvent.type(startInput(), "2026. 03. 29. 02:30")
    await userEvent.type(endInput(), "2026. 03. 29. 01:00")
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await input()).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(router.state.location.pathname).toBe("/admin/events/create")
    expect(saves).toHaveLength(1)
  })

  it("tells in a notice of an end before the start, when the start was corrected during the save", async () => {
    const { promise: release, letGo } = held<void>()
    const { saves } = mount("/admin/events/7", {
      event: { ...EVENT, starts_at: "2026-10-27 19:00:00" },
      refuse: refusal(422, "event.ends_before_start", "ends_at"),
      release,
    })
    await titleInput()
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    await retype(startInput(), "2026. 10. 24. 19:00")
    letGo()
    expect(
      await screen.findByText(
        `A mentés nem sikerült. ${fields.ends_at}: ${hu.errors["event.ends_before_start"]} Ha közben már javítottad, mentsd el újra!`
      )
    ).toBeVisible()
    expect(endInput()).toHaveAccessibleDescription(help.ends_at)
    expect(endInput()).not.toHaveAttribute("aria-invalid", "true")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).toMatchObject({
      starts_at: "2026-10-24 19:00:00",
      ends_at: EVENT.ends_at,
    })
  })

  it("keeps what was typed when the event was saved elsewhere meanwhile, and saves it on purpose (ADR 0064)", async () => {
    const { saves } = mount("/admin/events/7", {
      refuse: refusal(409, "record_changed"),
    })
    await titleInput()
    await retype(startInput(), "2026. 10. 24. 20:00")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(startInput()).toHaveValue("2026. 10. 24. 20:00")
    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual([
      "PUT /events/7",
      expect.objectContaining({
        starts_at: "2026-10-24 20:00:00",
        version: EVENT.version,
        overwrite: true,
      }),
    ])
  })
})
