/**
 * The notice forms (parity NEW-01, NEW-05; SHR-07, SHR-08, SHR-18; ADR 0010,
 * ADR 0019 §5, ADR 0021 §5) in the whole admin over one `fetch` stub: the
 * fields, what each save sends, the end of the visibility typed and picked
 * as Budapest's time and sent as that wall time, never converted
 * (ADR 0097 §3, which amends ADR 0010's "Wire formats" for it; research:
 * DECISIONS R62 (D279)), the server's refusal of a time that the spring
 * change skips and its other refusals at their inputs, a save refused for a
 * newer version, the edit page's „Törlés”, and the history with its
 * priorities and times and a revert that loads every field but the end of
 * the visibility, which the form keeps and the notice above it names
 * (ADR 0097, which amends ADR 0092; research: DECISIONS R62 (D280)). What
 * every resource form shares is tested with the labels
 * (`labels/LabelForm.test.tsx`, `history/`), and the date and time input
 * alone in `WallTimeInput.test.tsx`. The rules are the server's
 * (`tests/requests/admin_notices_write.rs`, and `e2e/notices.spec.ts`
 * against backend3).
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
import type { MeResponse } from "@/bindings/MeResponse"
import type { NoticeResponse } from "@/bindings/NoticeResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { AFTER_NAVIGATION, refusal } from "@/test/labels-admin"

/**
 * The admin's clock: 2026-12-21 in Budapest, the month that the calendar
 * opens on over an empty field.
 */
const NOW = Date.parse("2026-12-21T10:00:00Z")

/**
 * An invented notice, which the home page shows until 12:00 on Christmas
 * Eve, Budapest's time in winter.
 */
const NOTICE: NoticeResponse = {
  id: 4,
  message: "Téli szünet",
  link: "/pages/szunet",
  priority: "medium",
  visible_until: "2026-12-24 12:00:00",
  version: "2026-12-18T08:00:00.000001Z",
}

/**
 * An invented account with every notice action but the delete and the
 * permanent delete, so that the tests of the forms see no „Törlés”: an
 * extra grant of `edit notices`, which no role but `admin` holds.
 */
const ME: MeResponse = {
  pid: "5b1f3a2e-8c4d-4e6f-9a7b-1c2d3e4f5a6b",
  name: "Próba Szerkesztő",
  email: "ertesitesek@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit notices"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { notices: ["list", "show", "create", "edit", "history"] },
}

/** The notice's two revisions, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-10T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  actor: { kind: "user", name: ME.name, active: true },
}))

/**
 * The fields of revision 1, as the server sends them: the end as the
 * Budapest wall time of the stored instant, one of the repeated autumn hour.
 */
const FIRST_REVISION: RevisionFieldsResponse = {
  revision_no: 1,
  fields: [
    { name: "message", value: "Őszi szünet", purged_ids: [] },
    { name: "link", value: null, purged_ids: [] },
    { name: "priority", value: "high", purged_ids: [] },
    { name: "visible_until", value: "2026-10-25 02:30:00", purged_ids: [] },
  ],
}

/** The fields of revision 2: the stored notice. */
const SECOND_REVISION: RevisionFieldsResponse = {
  revision_no: 2,
  fields: (["message", "link", "priority", "visible_until"] as const).map(
    (name) => ({ name, value: NOTICE[name], purged_ids: [] })
  ),
}

const { save_and_back, save_and_edit } = hu.app.form
const { help, fields } = hu.resources.notices
const { notice_priority } = hu.enums

/**
 * Mounts the admin at `entry` over a stub that answers `notice` to every
 * read and save of a notice.
 *
 * @param entry - the initial path.
 * @param options - `notice`: the stored notice, {@link NOTICE} by default;
 *   `refuse`: the answer to the first save, if it is refused; `me`: the
 *   signed-in account, {@link ME} by default.
 * @returns the memory router, the query client, and the saves received so
 *   far, each as its method and path and its body, parsed (`null` for none).
 */
function mount(
  entry: string,
  {
    notice = NOTICE,
    refuse,
    me = ME,
  }: { notice?: NoticeResponse; refuse?: () => Response; me?: MeResponse } = {}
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
      return isFirst && refuse !== undefined
        ? refuse()
        : Response.json(notice, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/notices":
        return Response.json({ data: [notice], total: 1 })
      case "/notices/4":
        return Response.json(notice)
      case "/notices/4/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/notices/4/revisions/1":
        return Response.json(FIRST_REVISION)
      case "/notices/4/revisions/2":
        return Response.json(SECOND_REVISION)
      case "/notices/4/activity":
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

/** The message's textarea, once the form is on screen. */
const messageInput = () => screen.findByRole("textbox", { name: /^Üzenet/ })

/** The link's text input. */
const linkInput = () => screen.getByRole("textbox", { name: /^Link/ })

/** The end's date and time input. */
const endInput = () => screen.getByRole("textbox", { name: /^Látható eddig/ })

/** The priority's radio buttons. */
const priorityGroup = () =>
  screen.findByRole("radiogroup", { name: fields.priority })

/**
 * The radio button of a priority.
 *
 * @param name - the priority's Hungarian name.
 * @returns the button.
 */
const priorityButton = (name: string) => screen.getByRole("radio", { name })

/**
 * Picks a day in the calendar of the end.
 *
 * @param day - the day's name in the calendar, such as
 *   „2026. december 31., csütörtök”, in the month that it opens on.
 */
async function pickDay(day: string): Promise<void> {
  await userEvent.click(screen.getByRole("button", { name: /^Látható eddig/ }))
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

describe("creating a notice", () => {
  it("requires the message and the priority, starts with the lowest, and refuses an empty message without a request (SHR-07)", async () => {
    const { saves } = mount("/admin/notices/create")
    expect(
      await screen.findByRole("heading", { name: "Értesítés létrehozása" })
    ).toBeInTheDocument()
    expect(await messageInput()).toBeRequired()
    expect((await messageInput()).tagName).toBe("TEXTAREA")
    expect(linkInput()).not.toBeRequired()
    expect(endInput()).not.toBeRequired()
    const group = await priorityGroup()
    expect(group).toHaveAttribute("aria-required", "true")
    const radios = within(group).getAllByRole("radio")
    expect(
      [notice_priority.low, notice_priority.medium, notice_priority.high].map(
        (name) => radios.indexOf(priorityButton(name))
      )
    ).toEqual([0, 1, 2])
    expect(priorityButton(notice_priority.low)).toBeChecked()
    // The help texts (SHR-08).
    expect(await messageInput()).toHaveAccessibleDescription(help.message)
    expect(linkInput()).toHaveAccessibleDescription(help.link)
    expect(endInput()).toHaveAccessibleDescription(help.visible_until)
    // The kit's date and time input would follow the browser's language.
    expect(document.querySelector('input[type="datetime-local"]')).toBeNull()
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      1
    )
    expect(saves).toEqual([])
  })

  it("sends every field as typed, the end as the wall time of Budapest's clocks", async () => {
    const { router, saves } = mount("/admin/notices/create")
    await userEvent.type(await messageInput(), " Zárva{Enter}Holnap nyitva ")
    await userEvent.type(linkInput(), "https://example.org/hir")
    await userEvent.click(priorityButton(notice_priority.high))
    // The server converts it: the browser's own time zone moves nothing.
    await userEvent.type(endInput(), "2026. 07. 01. 08:00")
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/notices")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      [
        "POST /notices",
        {
          message: " Zárva\nHolnap nyitva ",
          link: "https://example.org/hir",
          priority: "high",
          visible_until: "2026-07-01 08:00:00",
        },
      ],
    ])
  })

  it("sends no link and no end for empty ones, and a picked day to its last minute", async () => {
    const { saves } = mount("/admin/notices/create")
    await userEvent.type(await messageInput(), "Szünet")
    await pickDay("2026. december 31., csütörtök")
    expect(endInput()).toHaveValue("2026. 12. 31. 23:59")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "POST /notices",
          {
            message: "Szünet",
            link: null,
            priority: "low",
            visible_until: "2026-12-31 23:59:00",
          },
        ],
      ])
    })
  })

  it("sends a time that the spring change skips as typed, and shows the server's refusal at its input", async () => {
    // ADR 0010 point 6: Budapest's clocks never show 02:30 on 2027-03-28;
    // the server answers as it does for an event's times.
    const { router, saves } = mount("/admin/notices/create", {
      refuse: refusal(422, "field_invalid_time", "visible_until"),
    })
    await userEvent.type(await messageInput(), "Szünet")
    await userEvent.type(endInput(), "2027. 03. 28. 02:30")
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(() => {
      expect(endInput()).toHaveAccessibleDescription(
        `${help.visible_until} ${hu.errors.field_invalid_time}`
      )
    })
    expect(saves).toEqual([
      [
        "POST /notices",
        {
          message: "Szünet",
          link: null,
          priority: "low",
          visible_until: "2027-03-28 02:30:00",
        },
      ],
    ])
    expect(router.state.location.pathname).toBe("/admin/notices/create")
    expect(endInput()).toHaveValue("2027. 03. 28. 02:30")
  })
})

describe("editing a notice", () => {
  it("shows the stored fields, the end as the wall time that the server sent, and sends them with the version", async () => {
    const { saves } = mount("/admin/notices/4")
    expect(await messageInput()).toHaveValue(NOTICE.message)
    expect(linkInput()).toHaveValue(NOTICE.link)
    expect(priorityButton(notice_priority.medium)).toBeChecked()
    expect(endInput()).toHaveValue("2026. 12. 24. 12:00")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /notices/4",
          {
            message: NOTICE.message,
            link: NOTICE.link,
            priority: NOTICE.priority,
            visible_until: NOTICE.visible_until,
            version: NOTICE.version,
          },
        ],
      ])
    })
  })

  it("sends an emptied link and end as none", async () => {
    const { saves } = mount("/admin/notices/4")
    await messageInput()
    await userEvent.clear(linkInput())
    await retype(endInput(), "")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /notices/4",
          expect.objectContaining({ link: null, visible_until: null }),
        ],
      ])
    })
  })

  it("offers „Törlés”, which asks first and then moves the notice to the trash and opens the list (NEW-05)", async () => {
    const me: MeResponse = {
      ...ME,
      access: { notices: [...(ME.access.notices ?? []), "delete", "restore"] },
    }
    const { router, saves } = mount("/admin/notices/4", { me })
    await messageInput()
    await click(hu.ra.action.delete)
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(
        hu.trash.delete.question.replace("%{name}", NOTICE.message)
      )
    ).toBeInTheDocument()
    expect(saves).toEqual([])
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/notices")
    })
    expect(saves).toEqual([["DELETE /notices/4", null]])
  })

  it("offers no „Törlés” to an account that may not delete notices", async () => {
    const { queryClient } = mount("/admin/notices/4")
    await messageInput()
    // A missing button proves nothing until the questions have their answers.
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("shows the revisions' priorities in words and ends as wall times, and loads every field but the end for a revert (ADR 0097, D280)", async () => {
    const { saves } = mount("/admin/notices/4")
    await messageInput()
    await click(hu.history.title)
    for (const text of [
      notice_priority.high,
      notice_priority.medium,
      "2026. 10. 25. 02:30",
      "2026. 12. 24. 12:00",
    ]) {
      expect(await screen.findByRole("cell", { name: text })).toBeVisible()
    }
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await messageInput()).toHaveValue("Őszi szünet")
    })
    expect(linkInput()).toHaveValue("")
    expect(priorityButton(notice_priority.high)).toBeChecked()
    // The end stays as the form held it: the revision's has passed, and an
    // old text brought back must not take the notice off the home page.
    expect(endInput()).toHaveValue("2026. 12. 24. 12:00")
    const kept = String(
      hu.history.revert.kept
        .split(" |||| ")[0]
        ?.replace("%{fields}", fields.visible_until)
    )
    expect(screen.getByText(kept)).toBeVisible()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /notices/4",
          {
            message: "Őszi szünet",
            link: null,
            priority: "high",
            visible_until: NOTICE.visible_until,
            revert_of: 1,
            version: NOTICE.version,
          },
        ],
      ])
    })
  })

  it("names the kept end only while it differs from the revision's", async () => {
    mount("/admin/notices/4")
    await messageInput()
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await messageInput()).toHaveValue("Őszi szünet")
    })
    const kept = String(
      hu.history.revert.kept
        .split(" |||| ")[0]
        ?.replace("%{fields}", fields.visible_until)
    )
    expect(screen.getByText(kept)).toBeVisible()
    // The editor types the revision's end: the form now holds what the
    // revision held, and the notice no longer names the field.
    await retype(endInput(), "2026. 10. 25. 02:30")
    await userEvent.tab()
    await waitFor(() => {
      expect(screen.queryByText(kept)).toBeNull()
    })
  })
})

describe("a refused notice", () => {
  it.each([
    [
      "a link that is neither a path of the site nor an address",
      refusal(422, "field_invalid_link", "link"),
      async () => linkInput(),
      hu.errors.field_invalid_link,
    ],
    [
      "a message that is too long",
      refusal(422, "field_too_long", "message", { max: 1024 }),
      messageInput,
      "Legfeljebb 1024 karakter lehet.",
    ],
    [
      "a link that is too long",
      refusal(422, "field_too_long", "link", { max: 2048 }),
      async () => linkInput(),
      "Legfeljebb 2048 karakter lehet.",
    ],
  ])("shows %s at its input", async (_what, refuse, input, message) => {
    const { router, saves } = mount("/admin/notices/create", { refuse })
    await userEvent.type(await messageInput(), "Zárva")
    await userEvent.type(linkInput(), "zarva")
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await input()).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(router.state.location.pathname).toBe("/admin/notices/create")
    expect(saves).toHaveLength(1)
  })

  it("keeps what was typed when the notice was saved elsewhere meanwhile, and saves it on purpose (ADR 0064)", async () => {
    const { saves } = mount("/admin/notices/4", {
      refuse: refusal(409, "record_changed"),
    })
    await messageInput()
    await retype(endInput(), "2026. 12. 24. 14:00")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(endInput()).toHaveValue("2026. 12. 24. 14:00")
    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual([
      "PUT /notices/4",
      expect.objectContaining({
        visible_until: "2026-12-24 14:00:00",
        version: NOTICE.version,
        overwrite: true,
      }),
    ])
  })
})
