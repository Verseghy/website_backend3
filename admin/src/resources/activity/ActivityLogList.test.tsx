/**
 * The „Tevékenységnapló” screen (parity NEW-07; ADR 0011 §8) in the whole
 * admin over the fake admin API of `src/test/labels-admin.tsx`: what it lists,
 * its filters, and where an entry leads for whom.
 */
import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { beforeEach, describe, expect, it, vi } from "vitest"

import type { LogEntryResponse } from "@/bindings/LogEntryResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { hu } from "@/i18n/hu"
import { filterSearch } from "@/resources/list-link"
import { accessChecksAnswered } from "@/test/access-checks"
import { LABEL_EDITOR, mountLabelsAdmin } from "@/test/labels-admin"

/** What an admin may do with the records of these tests. */
const ADMIN: MeResponse["access"] = {
  activity: ["list"],
  trash: ["list", "restore", "purge"],
  labels: ["list", "show", "create", "edit", "history"],
  users: ["list", "show", "create", "edit", "history"],
}

/** A changed label; every other entry differs from it. */
const UPDATED: LogEntryResponse = {
  id: 9,
  occurred_at: "2026-11-15T08:30:00Z",
  action: "update",
  actor: { kind: "user", name: "Volt Író", active: false },
  changed_fields: ["name", "color"],
  revision_no: 3,
  parent_change: null,
  entity_type: "labels",
  entity_id: 1,
  label: "Hírek",
  record_state: "live",
  old_path: null,
  new_path: null,
  client_address: null,
}

/** The name of the field that filters by a record's id. */
const ENTITY_ID = hu.resources.activity.fields.entity_id

/** What an entry without changed fields and a revision has instead. */
const PLAIN = { changed_fields: [], revision_no: null }

/** What a media entry has instead of a record. */
const MEDIA = {
  ...PLAIN,
  entity_type: null,
  entity_id: null,
  label: null,
  record_state: null,
}

/** Entries of every kind. */
const ENTRIES: readonly LogEntryResponse[] = [
  UPDATED,
  { ...UPDATED, id: 8, action: "create", revision_no: 1, changed_fields: [] },
  {
    ...UPDATED,
    ...PLAIN,
    id: 7,
    action: "login",
    entity_type: "users",
    entity_id: 5,
    label: null,
    client_address: "2001:db8::7",
  },
  {
    ...UPDATED,
    id: 6,
    entity_id: 2,
    label: "Törölt",
    record_state: "trashed",
  },
  {
    ...UPDATED,
    ...PLAIN,
    id: 5,
    action: "delete",
    entity_id: 3,
    label: "Végleg törölt",
    record_state: "purged",
  },
  {
    ...UPDATED,
    ...PLAIN,
    id: 4,
    action: "purge",
    entity_id: 4,
    label: "Törlés maga",
    record_state: "purged",
  },
  {
    ...UPDATED,
    ...MEDIA,
    id: 3,
    action: "media_move",
    actor: { kind: "system" },
    old_path: "a/x.pdf",
    new_path: "b/x.pdf",
  },
  { ...UPDATED, ...MEDIA, id: 2, action: "media_purge", old_path: "a/y.pdf" },
  {
    ...UPDATED,
    ...MEDIA,
    id: 1,
    action: "import",
    actor: { kind: "import" },
    entity_type: "labels",
  },
  {
    ...UPDATED,
    ...MEDIA,
    id: 10,
    action: "import",
    actor: { kind: "import" },
    entity_type: "post_labels",
  },
]

/**
 * Mounts the admin on the screen.
 *
 * @param access - the account's access map.
 * @param entries - the log.
 * @param query - the query of the screen's address.
 * @returns as `mountLabelsAdmin`.
 */
function mount(access = ADMIN, entries = ENTRIES, query = "") {
  const mounted = mountLabelsAdmin(
    `/admin/activity${query}`,
    [{ id: 1, name: "Hírek", color: "#1E88E5" }],
    { ...LABEL_EDITOR, access }
  )
  mounted.api.log.push(...entries)
  mounted.api.logActors = [
    { id: 5, name: "Próba Szerkesztő", active: true },
    { id: 6, name: "Volt Író", active: false },
  ]
  return mounted
}

/**
 * The rows of the table.
 *
 * @returns the rows, without the header, once they are there.
 */
async function rows(): Promise<HTMLElement[]> {
  const table = await screen.findByRole("table")
  return within(table).getAllByRole("row").slice(1)
}

/**
 * Picks a choice of a select.
 *
 * @param label - the select's label.
 * @param choice - the choice.
 */
async function pick(label: string, choice: string): Promise<void> {
  await userEvent.click(await screen.findByRole("combobox", { name: label }))
  await userEvent.click(await screen.findByRole("option", { name: choice }))
}

beforeEach(() => {
  localStorage.clear()
})

describe("the „Tevékenységnapló” screen", () => {
  it("lists the entries with their time in Budapest, people by their id, and the address of a sign-in", async () => {
    const { api } = mount()
    const texts = (await rows()).map((row) =>
      within(row)
        .getAllByRole("cell")
        .map((cell) => cell.textContent)
    )
    const time = "2026. 11. 15. 09:30"
    const person = `Volt Író${hu.history.actor.inactive}`
    const { action } = hu.activity
    expect(texts).toEqual([
      [
        time,
        person,
        action.update,
        "Címke",
        "Hírek",
        "Név, Szín",
        "3. változat",
        "",
      ],
      [time, person, action.create, "Címke", "Hírek", "", "1. változat", ""],
      [time, person, action.login, "Felhasználó", "#5", "", "", "2001:db8::7"],
      [
        time,
        person,
        action.update,
        "Címke",
        "Törölt",
        "Név, Szín",
        "3. változat",
        "",
      ],
      [time, person, action.delete, "Címke", "Végleg törölt", "", "", ""],
      [time, person, action.purge, "Címke", "Törlés maga", "", "", ""],
      [
        time,
        "Rendszer",
        action.media_move,
        "",
        "a/x.pdf → b/x.pdf",
        "",
        "",
        "",
      ],
      [time, person, action.media_purge, "", "a/y.pdf", "", "", ""],
      // A whole table, and one that has no screen.
      [time, "Importálás", action.import, "Címkék", "", "", "", ""],
      [time, "Importálás", action.import, "post_labels", "", "", "", ""],
    ])
    expect(api.listQueries("activity")).toEqual([
      "page=1&perPage=25&sort=occurred_at&order=DESC",
    ])
    for (const header of screen.getAllByRole("columnheader")) {
      expect(within(header).queryAllByRole("button")).toHaveLength(
        header.textContent === hu.resources.activity.fields.occurred_at ? 1 : 0
      )
    }
  })

  it("links an entry to its record, its trash entry or its permanent delete, and to the diff", async () => {
    mount()
    const links = async () =>
      (await rows()).map((row) =>
        within(row)
          .queryAllByRole("link")
          .map((link) => link.getAttribute("href"))
      )
    const expected = [
      ["/admin/labels/1", "/admin/labels/1?revision=3"],
      // The first revision changed nothing.
      ["/admin/labels/1"],
      ["/admin/users/5"],
      [`/admin/trash${filterSearch({ resource: "labels", id: 2 })}`],
      [
        `/admin/activity${filterSearch({
          entity_type: "labels",
          entity_id: 3,
          action: "purge",
        })}`,
      ],
      [],
      [],
      [],
      [],
      [],
    ]
    await waitFor(async () => {
      expect(await links()).toEqual(expected)
    })
  })

  it("names every field of an account's change and links to its form and the diff", async () => {
    mount(ADMIN, [
      {
        ...UPDATED,
        entity_type: "users",
        entity_id: 5,
        label: null,
        // Every field of `domain::users::UserRevision`.
        changed_fields: ["active", "email", "grants", "name", "roles"],
        revision_no: 2,
      },
    ])
    expect(await screen.findByRole("link", { name: "#5" })).toHaveAttribute(
      "href",
      "/admin/users/5"
    )
    expect(
      screen.getByRole("cell", {
        name: "Aktív, E-mail-cím, Egyéni jogosultságok, Név, Szerepkörök",
      })
    ).toBeInTheDocument()
    expect(
      await screen.findByRole("link", { name: "2. változat" })
    ).toHaveAttribute("href", "/admin/users/5?revision=2")
  })

  it("names an item of the media trash by its path, and links it to the trash or to its permanent delete", async () => {
    const item = {
      ...UPDATED,
      ...PLAIN,
      entity_type: "media",
      label: null,
      old_path: "uploads/terv.pdf",
    }
    mount(ADMIN, [
      {
        ...item,
        id: 3,
        action: "media_delete",
        entity_id: 42,
        record_state: "trashed",
      },
      {
        ...item,
        id: 2,
        action: "media_restore",
        entity_id: 41,
        record_state: "live",
      },
      {
        ...item,
        id: 1,
        action: "media_delete",
        entity_id: 40,
        record_state: "purged",
      },
    ])
    const items = await screen.findAllByText("uploads/terv.pdf")
    expect(items).toHaveLength(3)
    await waitFor(async () => {
      expect(
        (await rows()).map((row) =>
          within(row)
            .queryAllByRole("link")
            .map((link) => link.getAttribute("href"))
        )
      ).toEqual([
        [`/admin/trash${filterSearch({ resource: "media", id: 42 })}`],
        // Back in the library: the item has no page of its own.
        [],
        [
          `/admin/activity${filterSearch({
            entity_type: "media",
            entity_id: 40,
            action: "media_purge",
          })}`,
        ],
      ])
    })
  })

  it("names an item of the media trash by its trash id when its permanent delete tells no path", async () => {
    // The 30-day clean-up deletes such an item, whose delete was cut off
    // before its entry (ADR 0111).
    mount(ADMIN, [
      {
        ...UPDATED,
        ...MEDIA,
        action: "media_purge",
        actor: { kind: "system" },
        entity_type: "media",
        entity_id: 71,
        record_state: "purged",
      },
    ])
    const [row] = await rows()
    expect(within(row).getAllByRole("cell")[4]).toHaveTextContent(/^#71$/)
    expect(within(row).queryAllByRole("link")).toEqual([])
  })

  it("says where a menu item's move to another parent took it, and nothing for a move among the siblings", async () => {
    const moved: LogEntryResponse = {
      ...UPDATED,
      ...PLAIN,
      action: "reorder",
      entity_type: "menu_items",
      entity_id: 3,
      label: "Történet",
    }
    mount(ADMIN, [
      {
        ...moved,
        parent_change: {
          old_parent: { id: 4, name: "Rólunk" },
          new_parent: null,
        },
      },
      {
        ...moved,
        id: 8,
        parent_change: {
          old_parent: null,
          new_parent: { id: 12, name: null },
        },
      },
      { ...moved, id: 7 },
    ])
    const changed = (await rows()).map(
      (row) => within(row).getAllByRole("cell")[5].textContent
    )
    expect(changed).toEqual([
      "Áthelyezve: Rólunk → felső szint",
      "Áthelyezve: felső szint → #12",
      "",
    ])
  })

  it("names a canteen day by its day as ADR 0021 §5 writes it, also after its permanent delete (D304)", async () => {
    // The server labels a canteen day's entries with `YYYY-MM-DD`
    // (research: DECISIONS R65 (D291)); the screen shows the day as the
    // canteen day screens do (research: DECISIONS R66 (D304)).
    const day: LogEntryResponse = {
      ...UPDATED,
      entity_type: "canteen_days",
      entity_id: 5,
      label: "2026-09-01",
      changed_fields: ["dish_ids"],
    }
    mount({ ...ADMIN, canteen_days: ["list", "edit", "history"] }, [
      day,
      {
        ...day,
        ...PLAIN,
        id: 8,
        action: "delete",
        entity_id: 6,
        label: "2026-09-02",
        record_state: "trashed",
      },
      {
        ...day,
        ...PLAIN,
        id: 7,
        action: "purge",
        entity_id: 7,
        label: "2026-08-31",
        record_state: "purged",
      },
      {
        ...day,
        ...PLAIN,
        id: 6,
        action: "delete",
        entity_id: 7,
        label: "2026-08-31",
        record_state: "purged",
      },
      // Another type's label stays as the server sent it.
      { ...UPDATED, id: 5, label: "2026-09-03" },
    ])
    const subjects = (await rows()).map(
      (row) => within(row).getAllByRole("cell")[4].textContent
    )
    expect(subjects).toEqual([
      "2026. 09. 01.",
      "2026. 09. 02.",
      "2026. 08. 31.",
      "2026. 08. 31.",
      "2026-09-03",
    ])
    // The link of a purged day's entry still filters by the day's id.
    expect(
      await screen.findAllByRole("link", { name: "2026. 08. 31." })
    ).toHaveLength(1)
  })

  it("shows the same texts without the links that the account may not follow", async () => {
    const { queryClient } = mount({ activity: ["list"] })
    await rows()
    await accessChecksAnswered(queryClient)
    const links = screen
      .getAllByRole("row")
      .flatMap((row) => within(row).queryAllByRole("link"))
    // Only the log itself is open to it.
    expect(links.map((link) => link.textContent)).toEqual(["Végleg törölt"])
    expect(screen.getByRole("cell", { name: "Törölt" })).toBeInTheDocument()
    expect(screen.getByRole("cell", { name: "#5" })).toBeInTheDocument()
    expect(screen.getAllByText("3. változat")).toHaveLength(2)
  })

  it("links to the record but not to the diff without the history", async () => {
    const access = { ...ADMIN, labels: ["list", "show", "edit"] as const }
    const { queryClient } = mount(access as unknown as MeResponse["access"], [
      UPDATED,
    ])
    expect(
      await screen.findByRole("link", { name: "Hírek" })
    ).toBeInTheDocument()
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("link", { name: "3. változat" })).toBeNull()
    expect(screen.getByText("3. változat")).toBeInTheDocument()
  })
})

describe("the filters of the log", () => {
  it("send who acted, the type, the action and the days", async () => {
    const { api } = mount()
    const { fields } = hu.resources.activity
    const asked = async (query: string) => {
      await waitFor(() => {
        expect(api.listQueries("activity").at(-1)).toBe(
          `page=1&perPage=25&sort=occurred_at&order=DESC&${query}`
        )
      })
    }
    await rows()
    await pick(fields.actor, "Volt Író (inaktív)")
    await asked("actor=6")
    await pick(fields.entity_type, "Címke")
    await asked("actor=6&entity_type=labels")
    await pick(fields.action, hu.activity.action.update)
    await asked("actor=6&entity_type=labels&action=update")
    await userEvent.type(
      screen.getByRole("textbox", { name: fields.occurred_from }),
      "2026. 11. 01."
    )
    await userEvent.type(
      screen.getByRole("textbox", { name: fields.occurred_until }),
      "2026. 11. 15."
    )
    await asked(
      "actor=6&entity_type=labels&action=update&occurred_from=2026-11-01&occurred_until=2026-11-15"
    )
  })

  it("offer the types that have records", async () => {
    mount()
    await userEvent.click(
      await screen.findByRole("combobox", {
        name: hu.resources.activity.fields.entity_type,
      })
    )
    const options = await screen.findAllByRole("option")
    // The site settings are one record without a name field: their
    // representation is a function, which makes them a type too. „Fájl” is
    // an item of the media trash (ADR 0111 §2).
    expect(options.map((option) => option.textContent)).toEqual([
      "Bejegyzés",
      "Címke",
      "Diáktoll-szám",
      "Értesítés",
      "Esemény",
      "Étel",
      "Fájl",
      "Felhasználó",
      "Menüpont",
      "Menzanap",
      "Munkatárs",
      "Oldal",
      "Oldalbeállítások",
      "Partnerbanner",
      "Szerző",
    ])
  })

  it("send the site settings' type, which their entries carry", async () => {
    const { api } = mount()
    await rows()
    await pick(hu.resources.activity.fields.entity_type, "Oldalbeállítások")
    await waitFor(() => {
      expect(api.listQueries("activity").at(-1)).toBe(
        "page=1&perPage=25&sort=occurred_at&order=DESC&entity_type=site_settings"
      )
    })
  })

  it("still offer the system and the importer when the accounts cannot be read", async () => {
    // ra-core logs the rejection.
    const error = vi.spyOn(console, "error").mockImplementation(() => {})
    const { api } = mount()
    api.logActors = undefined
    await pick(hu.resources.activity.fields.actor, hu.history.actor.system)
    await waitFor(() => {
      expect(api.listQueries("activity").at(-1)).toContain("actor=system")
    })
    expect(error).toHaveBeenCalledTimes(1)
  })

  it("show a linked record's id, which stays when it is emptied and only takes digits", async () => {
    const { api } = mount(
      ADMIN,
      ENTRIES,
      filterSearch({ entity_type: "labels", entity_id: 3 })
    )
    const id = await screen.findByRole("textbox", { name: ENTITY_ID })
    expect(id).toHaveValue("3")
    expect(api.listQueries("activity")[0]).toContain(
      "entity_type=labels&entity_id=3"
    )
    await userEvent.clear(id)
    await waitFor(() => {
      expect(api.listQueries("activity").at(-1)).toMatch(/entity_type=labels$/)
    })
    // The list without the id is on screen, and the same field still is.
    await rows()
    expect(id).toBeInTheDocument()
    await userEvent.type(id, "0x12")
    expect(id).toHaveValue("12")
    await waitFor(() => {
      expect(api.listQueries("activity").at(-1)).toContain("entity_id=12")
    })
  })

  it.each(["5368709120112233", String(Number.MAX_SAFE_INTEGER)])(
    "take the id of an item of the media trash, typed and pasted: %s",
    async (long) => {
      const { api } = mount(ADMIN, ENTRIES, filterSearch({ entity_id: 3 }))
      const id = await screen.findByRole("textbox", { name: ENTITY_ID })
      for (const enter of [
        () => userEvent.type(id, long),
        () => userEvent.paste(long),
      ]) {
        await userEvent.clear(id)
        await waitFor(() => {
          expect(api.listQueries("activity").at(-1)).not.toContain("entity_id")
        })
        await enter()
        expect(id).toHaveValue(long)
        expect(id).toBeValid()
        await waitFor(() => {
          expect(api.listQueries("activity").at(-1)).toMatch(
            new RegExp(`entity_id=${long}$`)
          )
        })
      }
    }
  )

  it("keep a number that is no id in view, say why, and never send it", async () => {
    const { api } = mount(ADMIN, ENTRIES, filterSearch({ entity_id: 3 }))
    const id = await screen.findByRole("textbox", { name: ENTITY_ID })
    await userEvent.clear(id)
    await userEvent.paste("9007199254740992")
    const reason = "Legfeljebb 9007199254740991 lehet"
    // Whole, not cut to the id of another record.
    expect(id).toHaveValue("9007199254740992")
    expect(id).toBeInvalid()
    expect(id).toHaveAccessibleDescription(reason)
    // The list of the emptied field; the number stays beside it.
    await waitFor(() => {
      expect(api.listQueries("activity").at(-1)).not.toContain("entity_id")
    })
    await rows()
    expect(id).toHaveValue("9007199254740992")
    expect(screen.getByText(reason)).toBeVisible()

    await userEvent.type(id, "{Backspace}")
    expect(id).toHaveValue("900719925474099")
    expect(id).toBeValid()
    expect(screen.queryByText(reason)).toBeNull()
    await waitFor(() => {
      expect(api.listQueries("activity").at(-1)).toMatch(
        /entity_id=900719925474099$/
      )
    })
    expect(api.listQueries("activity").join()).not.toContain("9007199254740992")
  })

  it("mark a number of the address that is no id", async () => {
    mount(ADMIN, ENTRIES, filterSearch({ entity_id: "9007199254740992" }))
    const id = await screen.findByRole("textbox", { name: ENTITY_ID })
    expect(id).toHaveValue("9007199254740992")
    expect(id).toBeInvalid()
  })
})
