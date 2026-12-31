/**
 * The „Médiatár” screen (parity FILE-01, ADR 0015 §5) mounted as `main.tsx`
 * mounts the admin, over one `fetch` stub that plays `/api/admin/auth/me` and
 * the media library. Every file and account is invented.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { AccessAction } from "@/bindings/AccessAction"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { overtakenRead } from "@/test/overtaken-read"
import { settled } from "@/test/saved-form"

/** The address of the invented file. */
const FILE_URL =
  "https://verseghy-gimnazium.net/storage/uploads/posts/2026/Meghivo.pdf"

/** The folder at `id`. */
function folder(id: string): MediaEntryResponse {
  return {
    id,
    name: id.slice(id.lastIndexOf("/") + 1),
    kind: "folder",
    size: null,
    modified_at: "2026-10-24T12:05:00Z",
    src: null,
    public_url: null,
  }
}

/** An invented PDF at `id`. */
function pdf(id: string): MediaEntryResponse {
  return {
    ...folder(id),
    kind: "pdf",
    size: 1536,
    src: `/storage/${id}`,
    public_url: `https://verseghy-gimnazium.net/storage/${id}`,
  }
}

/** A JSON answer. */
function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status })
}

/** A refusal's envelope. */
function refusal(error: string, params: object = {}) {
  return { error, description: "d", field: null, params }
}

/**
 * Mounts the admin at `entry` for an account with `actions` on the library,
 * with the sign-in page a step back in the history.
 *
 * @returns the router, the query client, the server's folders by path, the
 *   paths that were listed, the files that were sent and those whose request
 *   was aborted so far, and what ends the session on the server.
 */
function mountAdmin(
  entry: string,
  actions: AccessAction[] = ["list", "create"]
) {
  const me: MeResponse = {
    pid: "5d0e6a3c-1f2b-4c3d-8e4f-5a6b7c8d9e0f",
    name: "Próba Szerkesztő",
    email: "proba@example.test",
    scope: "admin",
    roles: [],
    permissions: ["manage media"],
    is_admin: false,
    totp_enabled: false,
    version: "2026-12-09T08:00:00.000001Z",
    access: actions.length === 0 ? {} : { media: actions },
  }
  const folders = new Map<string, MediaEntryResponse[]>([
    ["uploads", [folder("uploads/docs"), folder("uploads/posts")]],
    ["uploads/docs", []],
    ["uploads/posts", [folder("uploads/posts/2026")]],
    ["uploads/posts/2026", [pdf("uploads/posts/2026/Meghivo.pdf")]],
  ])
  const listed: string[] = []
  const uploaded: { path: string; name: string; conflict: string | null }[] = []
  const aborted: string[] = []
  let hasSession = true
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    if (!hasSession) {
      return json(401, refusal("unauthorized"))
    }
    if (url.pathname === "/api/admin/auth/me") {
      return json(200, me)
    }
    if (url.pathname === "/api/admin/dashboard") {
      return json(200, {})
    }
    if (url.pathname === "/api/admin/media/folders") {
      const { parent, name } = JSON.parse(String(init?.body)) as {
        parent: string
        name: string
      }
      const siblings = folders.get(parent) ?? []
      if (siblings.some((entry) => entry.name === name)) {
        return json(409, {
          ...refusal("media.name_taken", { name }),
          field: "name",
        })
      }
      const created = folder(`${parent}/${name}`)
      folders.set(parent, [...siblings, created]).set(created.id, [])
      return json(201, created)
    }
    const path = url.searchParams.get("path") ?? ""
    if (url.pathname === "/api/admin/media/references") {
      return json(200, { data: [], total: 0 })
    }
    if (url.pathname === "/api/admin/media/files") {
      const { name } = (init?.body as FormData).get("file") as File
      const conflict = url.searchParams.get("conflict")
      uploaded.push({ path, name, conflict })
      if (name === "proxy.pdf") {
        // Refused before it reached the admin API, by a proxy's own `401`,
        // which waits for no sign-in in place.
        return new Response("", { status: 401 })
      }
      if (name === "lassu.pdf") {
        // Until the editor gives up.
        return new Promise((_resolve, reject) => {
          init?.signal?.addEventListener("abort", () => {
            aborted.push(name)
            reject(new DOMException("aborted", "AbortError"))
          })
        })
      }
      const files = folders.get(path) ?? []
      const exists = files.some((entry) => entry.name === name)
      if (exists && conflict === null) {
        return json(409, refusal("media.file_exists", { name }))
      }
      const stored = pdf(
        `${path}/${exists && conflict === "keep_both" ? name.replace(".", " (1).") : name}`
      )
      folders.set(path, [...files.filter(({ id }) => id !== stored.id), stored])
      return json(exists && conflict === "replace" ? 200 : 201, stored)
    }
    listed.push(path)
    const data = folders.get(path)
    return data === undefined
      ? json(404, refusal("not_found"))
      : json(200, { data, total: data.length })
  })
  const sessionExpiry = createSessionExpiry()
  const options = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const queryClient = createAdminQueryClient()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...options,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(options)}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: ["/admin/login", entry] }
  )
  render(<RouterProvider router={router} />)
  return {
    router,
    queryClient,
    folders,
    listed,
    uploaded,
    aborted,
    endSession: () => {
      hasSession = false
    },
  }
}

/** Chooses invented files called `names` in the „Feltöltés” dialog. */
async function choose(...names: string[]) {
  await screen.findByRole("button", { name: "Feltöltés" })
  await userEvent.upload(
    screen.getByLabelText(hu.media.upload.input),
    names.map((name) => new File(["invented"], name)),
    // A file dialog can be told to show every file.
    { applyAccept: false }
  )
}

/** Drags `data` over the page and drops it. */
function drop(data: { types: string[]; files: File[] }) {
  return ["dragover", "drop"].map((type) => {
    const event = new Event(type, { bubbles: true, cancelable: true })
    Object.assign(event, { dataTransfer: data })
    act(() => void document.body.dispatchEvent(event))
    return event.defaultPrevented
  })
}

/** The texts of the open notices, also of one that is not on the screen yet. */
const told = () =>
  toast.getToasts().map((notice) => "title" in notice && notice.title)

/** The folder tree. */
const tree = () => screen.findByRole("navigation", { name: "Mappák" })

beforeEach(() => {
  localStorage.clear()
  // sonner keeps its notifications outside React and shows those of the last
  // test again, where a test would find them in place of its own.
  toast.dismiss()
})

describe("the „Médiatár” screen", () => {
  it("opens on uploads and reads each folder once", async () => {
    const { listed } = mountAdmin("/admin/media")
    const table = await screen.findByRole("table")
    expect(
      await within(table).findByRole("link", { name: "posts" })
    ).toBeInTheDocument()
    expect(
      screen.getByRole("heading", { name: "Médiatár" })
    ).toBeInTheDocument()
    const top = within(await tree())
    expect(top.getByRole("link", { name: "uploads" })).toHaveAttribute(
      "aria-current",
      "page"
    )
    expect(top.getByRole("link", { name: "docs" })).toBeInTheDocument()
    // The table and the tree share one request, and no closed folder is
    // read.
    expect(listed).toEqual(["uploads"])
  })

  it("opens the folder of the address, with its ancestors open in the tree (ADR 0004 §3)", async () => {
    const { router } = mountAdmin("/admin/media?path=uploads/posts/2026")
    const row = await screen.findByRole("row", { name: /Meghivo\.pdf/ })
    expect(row).toHaveTextContent("PDF-dokumentum")
    expect(row).toHaveTextContent("1,5 kB")
    expect(row).toHaveTextContent("2026. 10. 24. 14:05")
    const nodes = within(await tree())
    expect(await nodes.findByRole("link", { name: "2026" })).toHaveAttribute(
      "aria-current",
      "page"
    )
    expect(await nodes.findByText("Nincs almappa")).toBeInTheDocument()
    // ra-core adds none of its own list parameters to the address.
    expect(router.state.location.pathname).toBe("/admin/media")
    expect(router.state.location.search).toBe("?path=uploads/posts/2026")
  })

  it("keeps the folder in the address, from the table and the tree", async () => {
    const { router } = mountAdmin("/admin/media")
    const table = await screen.findByRole("table")
    await userEvent.click(
      await within(table).findByRole("link", { name: "posts" })
    )
    expect(router.state.location.pathname).toBe("/admin/media")
    expect(router.state.location.search).toBe("?path=uploads/posts")
    const nodes = within(await tree())
    await userEvent.click(await nodes.findByRole("link", { name: "2026" }))
    expect(router.state.location.search).toBe("?path=uploads/posts/2026")
    expect(await screen.findByText("Meghivo.pdf")).toBeInTheDocument()
    await router.navigate(-1)
    await waitFor(() => {
      expect(screen.queryByText("Meghivo.pdf")).toBeNull()
    })
  })

  it("opens and closes a folder of the tree without leaving the page", async () => {
    const { router } = mountAdmin("/admin/media")
    const nodes = within(await tree())
    const toggle = await nodes.findByRole("button", { name: /„posts”/ })
    expect(toggle).toHaveAttribute("aria-expanded", "false")
    await userEvent.click(toggle)
    expect(toggle).toHaveAttribute("aria-expanded", "true")
    expect(await nodes.findByRole("link", { name: "2026" })).toBeInTheDocument()
    await userEvent.click(toggle)
    expect(nodes.queryByRole("link", { name: "2026" })).toBeNull()
    expect(router.state.location.search).toBe("")
  })

  it("says so when a folder does not exist", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {})
    mountAdmin("/admin/media?path=uploads/nincs")
    expect(await screen.findByText(hu.errors.not_found)).toBeInTheDocument()
    expect(
      await within(await tree()).findByRole("link", { name: "posts" })
    ).toBeInTheDocument()
  })

  it("says so at once when a folder of the tree is gone by now", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {})
    const { folders, listed } = mountAdmin("/admin/media")
    const link = await within(await tree()).findByRole("link", { name: "docs" })
    folders.delete("uploads/docs")
    await userEvent.click(link)
    expect(await screen.findByText(hu.errors.not_found)).toBeInTheDocument()
    // Without the rows of the folder before, and without a second try.
    expect(screen.queryByRole("row", { name: /posts/ })).toBeNull()
    expect(listed.filter((path) => path === "uploads/docs")).toHaveLength(1)
  })

  it("copies the public URL of a file", async () => {
    const user = userEvent.setup()
    mountAdmin("/admin/media?path=uploads/posts/2026")
    await user.click(
      await screen.findByRole("button", { name: "URL másolása: Meghivo.pdf" })
    )
    expect(await screen.findByText(hu.media.copy.copied)).toBeInTheDocument()
    await expect(navigator.clipboard.readText()).resolves.toBe(FILE_URL)
  })

  it("shows the URL until it is closed when the browser refuses the clipboard", async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime })
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(
      new Error("NotAllowedError")
    )
    mountAdmin("/admin/media?path=uploads/posts/2026")
    const copy = await screen.findByRole("button", {
      name: "URL másolása: Meghivo.pdf",
    })
    // Before the click, so that the notification's own timer is a fake one.
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      await user.click(copy)
      const message = await screen.findByText(
        new RegExp(`Másold ki innen: ${FILE_URL}`)
      )
      await act(() => vi.advanceTimersByTimeAsync(60_000))
      expect(message).toBeInTheDocument()
      expect(
        screen.getByRole("region", { name: /^Értesítések/ })
      ).toContainElement(message)
      // By keyboard: jsdom lacks the pointer capture that sonner asks for.
      screen.getByRole("button", { name: hu.ra.action.close }).focus()
      await user.keyboard("{Enter}")
      await waitFor(() => {
        expect(message).not.toBeInTheDocument()
      })
    } finally {
      vi.useRealTimers()
    }
  })

  it("creates a folder in the current one, and keeps the name after a refusal", async () => {
    // ra-core logs the refused request.
    const logged = vi.spyOn(console, "error").mockImplementation(() => {})
    const { listed } = mountAdmin("/admin/media?path=uploads/posts")
    await userEvent.click(
      await screen.findByRole("button", { name: "Új mappa" })
    )
    const dialog = await screen.findByRole("dialog")
    expect(dialog).toHaveTextContent("Az új mappa ide kerül: uploads/posts")
    const input = within(dialog).getByRole("textbox", { name: "A mappa neve" })
    // SHR-07: the marker for the eye, the state for a screen reader.
    expect(input).toBeRequired()
    expect(within(dialog).getByText("*")).toBeVisible()
    await userEvent.type(input, "2026")
    const read = [...listed]
    await userEvent.keyboard("{Enter}")
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "Ebben a mappában már van „2026” nevű elem."
    )
    expect(input).toHaveValue("2026")
    expect(input).toHaveAccessibleDescription(/már van „2026”/)
    expect(logged.mock.calls.map(([error]) => String(error))).toEqual([
      "HttpError: errors.media.name_taken",
    ])
    // Another person may have made that folder since this one was read.
    await waitFor(() => {
      expect(listed.slice(read.length)).toContain("uploads/posts")
    })

    await userEvent.type(input, " ősz{Enter}")
    expect(
      await screen.findByText(hu.media.new_folder.created)
    ).toBeInTheDocument()
    expect(screen.queryByRole("dialog")).toBeNull()
    // In the table and in the tree.
    await waitFor(() => {
      expect(screen.getAllByRole("link", { name: "2026 ősz" })).toHaveLength(2)
    })
  })

  it("uploads the chosen files to the current folder and shows them", async () => {
    const { uploaded } = mountAdmin("/admin/media?path=uploads/docs")
    await choose("a.pdf", "b.pdf")
    expect(await screen.findByText("2 fájl feltöltve.")).toBeInTheDocument()
    expect(screen.queryByRole("dialog")).toBeNull()
    expect(uploaded).toEqual([
      { path: "uploads/docs", name: "a.pdf", conflict: null },
      { path: "uploads/docs", name: "b.pdf", conflict: null },
    ])
    expect(await screen.findByRole("row", { name: /b\.pdf/ })).toBeVisible()
  })

  it("reads a folder that is on its way again after an upload and after a new folder", async () => {
    const { queryClient } = mountAdmin("/admin/media?path=uploads/docs")
    await screen.findByRole("button", { name: "Feltöltés" })
    const during = overtakenRead(queryClient, [
      "media",
      "getList",
      { filter: { path: "uploads/posts" } },
    ])
    await choose("a.pdf")
    expect(await screen.findByText("1 fájl feltöltve.")).toBeInTheDocument()
    await during.expectNewAnswer()

    const next = overtakenRead(queryClient, [
      "media",
      "getList",
      { filter: { path: "uploads/posts/2026" } },
    ])
    await userEvent.click(screen.getByRole("button", { name: "Új mappa" }))
    await userEvent.type(
      within(await screen.findByRole("dialog")).getByRole("textbox"),
      "2026{Enter}"
    )
    expect(
      await screen.findByText(hu.media.new_folder.created)
    ).toBeInTheDocument()
    await next.expectNewAnswer()
  })

  it("asks before it replaces a file or keeps both", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {})
    const { uploaded } = mountAdmin("/admin/media?path=uploads/posts/2026")
    await choose("Meghivo.pdf", "Meghivo.pdf", "Meghivo.pdf")
    for (const choice of ["Csere", "Mindkettő megtartása", "Kihagyás"]) {
      const dialog = await screen.findByRole("dialog")
      expect(await within(dialog).findByRole("alert")).toHaveTextContent(
        "Ebben a mappában már van „Meghivo.pdf” nevű fájl."
      )
      // A stray key answers nothing.
      await userEvent.keyboard("{Escape}")
      expect(
        within(dialog).getByRole("button", { name: "Mindkettő megtartása" })
      ).toHaveFocus()
      await userEvent.click(
        within(dialog).getByRole("button", { name: choice })
      )
    }
    // A file was left out, so the dialog stays and says what happened.
    const close = await screen.findByRole("button", { name: "Bezárás" })
    expect(
      within(screen.getByRole("dialog")).getAllByRole("listitem")
    ).toMatchObject(
      [
        "Meghivo.pdfFeltöltve",
        "Meghivo.pdfFeltöltve „Meghivo (1).pdf” néven",
        "Meghivo.pdfKihagyva",
      ].map((textContent) => ({ textContent }))
    )
    await userEvent.click(close)
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(uploaded.map(({ conflict }) => conflict)).toEqual([
      null,
      "replace",
      null,
      "keep_both",
      null,
    ])
    expect(
      await screen.findByRole("row", { name: /Meghivo \(1\)\.pdf/ })
    ).toBeVisible()
  })

  it("says why a file is refused and stores the others", async () => {
    const { uploaded } = mountAdmin("/admin/media?path=uploads/docs")
    await choose("rajz.svg", "a.pdf")
    await screen.findByRole("button", { name: "Bezárás" })
    const [refused, stored] = within(screen.getByRole("dialog")).getAllByRole(
      "listitem"
    )
    expect(screen.getByText("Kész: 2 / 2")).toBeVisible()
    expect(refused).toHaveTextContent(/A fájltípus nem engedélyezett\./)
    expect(stored).toHaveTextContent("Feltöltve")
    expect(uploaded.map(({ name }) => name)).toEqual(["a.pdf"])
  })

  it("stops when the editor gives up", async () => {
    const { uploaded } = mountAdmin("/admin/media?path=uploads/docs")
    await choose("a.pdf", "lassu.pdf", "b.pdf")
    await waitFor(() => {
      expect(uploaded).toHaveLength(2)
    })
    await userEvent.click(screen.getByRole("button", { name: "Megszakítás" }))
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    // What was stored before is there.
    expect(await screen.findByRole("row", { name: /a\.pdf/ })).toBeVisible()
    expect(uploaded).toHaveLength(2)
    expect(screen.queryByText(/fájl feltöltve/)).toBeNull()
  })

  it("stops when the editor leaves the screen", async () => {
    const { router, uploaded, aborted } = mountAdmin("/admin/media")
    await choose("lassu.pdf", "b.pdf")
    await waitFor(() => {
      expect(uploaded).toHaveLength(1)
    })
    await act(() => router.navigate("/admin"))
    await waitFor(() => {
      expect(aborted).toEqual(["lassu.pdf"])
    })
    expect(screen.queryByRole("dialog")).toBeNull()
    expect(uploaded).toHaveLength(1)
  })

  it.each([
    { files: ["proxy.pdf"], what: "a single file" },
    { files: ["proxy.pdf", "b.pdf"], what: "a file with another after it" },
  ])(
    "tells only of the sign-out, and sends nothing more, when the upload of $what ended in one",
    async ({ files }) => {
      // ra-core logs the refused request.
      vi.spyOn(console, "error").mockImplementation(() => {})
      const { uploaded } = mountAdmin("/admin/media?path=uploads/docs")
      const notices = new Set<unknown>()
      const observer = new MutationObserver(() => {
        told().forEach((notice) => notices.add(notice))
      })
      observer.observe(document.body, { childList: true, subtree: true })
      await choose(...files)
      await screen.findByTestId("sign-in-page")
      await settled()
      observer.disconnect()
      told().forEach((notice) => notices.add(notice))
      // ra-core's own notice of the sign-out goes away with the page, so it
      // may or may not have been seen here.
      notices.delete(hu.errors.unauthorized)
      expect([...notices]).toEqual([])
      expect(uploaded.map(({ name }) => name)).toEqual(["proxy.pdf"])
    }
  )

  it("takes dropped files, and leaves dragged text to the browser", async () => {
    const { uploaded } = mountAdmin("/admin/media?path=uploads/docs")
    await screen.findByText(hu.media.upload.hint)
    expect(drop({ types: ["text/plain"], files: [] })).toEqual([false, false])
    const files = [new File(["invented"], "a.pdf")]
    expect(drop({ types: ["Files"], files })).toEqual([true, true])
    expect(await screen.findByText("1 fájl feltöltve.")).toBeInTheDocument()
    expect(uploaded).toEqual([
      { path: "uploads/docs", name: "a.pdf", conflict: null },
    ])
  })

  it.each([
    {
      dialog: "„Új mappa”",
      opener: hu.media.new_folder.open,
      fill: () => userEvent.type(screen.getByRole("textbox"), "2026"),
      submit: hu.media.new_folder.submit,
    },
    {
      dialog: "„Átnevezés”",
      opener: "Átnevezés: posts",
      fill: () => userEvent.type(screen.getByRole("textbox"), "2026"),
      submit: hu.media.rename.submit,
    },
    {
      dialog: "„Áthelyezés”",
      opener: "Áthelyezés: posts",
      fill: async () =>
        userEvent.click(
          await within(screen.getByRole("dialog")).findByRole("button", {
            name: "docs",
          })
        ),
      submit: hu.media.move.submit,
    },
  ])(
    "tells nothing on the sign-in page of $dialog, whose request found the session ended",
    async ({ opener, fill, submit }) => {
      // ra-core logs the refused request.
      const logged = vi.spyOn(console, "error").mockImplementation(() => {})
      const { router, endSession } = mountAdmin("/admin/media", [
        "list",
        "create",
        "edit",
      ])
      await userEvent.click(await screen.findByRole("button", { name: opener }))
      await screen.findByRole("dialog")
      await fill()
      const button = screen.getByRole("button", { name: submit })
      await waitFor(() => {
        expect(button).toBeEnabled()
      })
      endSession()
      await userEvent.click(button)
      await screen.findByRole("dialog", { name: hu.auth.session_expired.title })
      expect(logged).not.toHaveBeenCalled()

      // Back, in place of the password: the request gets its `401`, ra-core
      // signs out on that, and the dialog's code gets an empty answer.
      const signInPages: string[] = []
      router.subscribe(({ location: { key, pathname } }) => {
        if (pathname === "/admin/login" && !signInPages.includes(key)) {
          signInPages.push(key)
        }
      })
      await act(() => router.navigate(-1))
      await waitFor(() => {
        expect(signInPages).toHaveLength(2)
      })
      await settled()
      expect(screen.getByTestId("sign-in-page")).toBeVisible()
      expect(logged.mock.calls.map(([error]) => String(error))).toEqual([
        "HttpError: errors.unauthorized",
      ])
      expect(told()).toEqual([])
    }
  )

  it("offers no new folder and no upload without the create action", async () => {
    mountAdmin("/admin/media", ["list"])
    await within(await tree()).findByRole("link", { name: "posts" })
    expect(screen.queryByRole("button", { name: "Új mappa" })).toBeNull()
    expect(screen.queryByRole("button", { name: "Feltöltés" })).toBeNull()
    expect(screen.queryByText(hu.media.upload.hint)).toBeNull()
  })

  it("is closed to an account without access", async () => {
    const { router } = mountAdmin("/admin/media", [])
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/access-denied")
    })
  })
})
