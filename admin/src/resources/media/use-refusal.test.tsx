/**
 * What the dialogs of the media library show of a refused request
 * (`use-refusal.ts`): „Új mappa”, „Átnevezés” and „Áthelyezés”. Each test holds
 * the server's answer back, and changes the name or the folder, or closes the
 * dialog, before it lets the answer go.
 *
 * How the dialogs work otherwise is in `MediaLibrary.test.tsx` and
 * `RelocateButtons.test.tsx`, and a second press in `../second-press.test.tsx`.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  ResourceContextProvider,
  testDataProvider,
  type DataProvider,
} from "ra-core"
import type { ReactNode } from "react"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { refusalError } from "@/api/error-envelope"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { Notification } from "@/components/admin/notification"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { held, settled } from "@/test/saved-form"

import { NewFolderButton } from "./NewFolderButton"
import { RelocateButtons } from "./RelocateButtons"

/** An invented folder at `id`. */
const folder = (id: string): MediaEntryResponse => ({
  id,
  name: id.slice(id.lastIndexOf("/") + 1),
  kind: "folder",
  size: null,
  modified_at: "2026-11-30T08:00:00Z",
  src: null,
  public_url: null,
})

/** The folder that is renamed and moved, two others beside it, and one below. */
const MOVED = folder("uploads/régi")
const FOLDERS: Readonly<Record<string, readonly MediaEntryResponse[]>> = {
  uploads: [folder("uploads/docs"), folder("uploads/posts"), MOVED],
  "uploads/docs": [],
  "uploads/posts": [],
}

/** The provider's method that writes; every answer is the test's. */
const write = vi.fn<(resource: string, params: unknown) => Promise<unknown>>()

/** The server's refusal of the name „foglalt”, at `field`. */
const taken = (field: string) =>
  refusalError(409, {
    error: "media.name_taken",
    description: "d",
    field,
    params: { name: "foglalt" },
  })

/** A refusal that is about no input. */
const refusedWhole = (error: ErrorCode, status: number) =>
  refusalError(status, { error, description: "d", field: null, params: {} })

/** What the server says about the name „foglalt”. */
const TAKEN = hu.errors["media.name_taken"].replace("%{name}", "foglalt")
const BUSY = hu.errors.server_busy
const GONE = hu.errors.not_found

/**
 * The whole text of a refusal that came after its input was changed.
 *
 * @param what - the input's name, or the refused folder.
 * @param reason - what the server says about it.
 */
const cameLate = (what: string, reason: string) =>
  `A művelet nem sikerült. ${what}: ${reason} Ha közben már javítottad, küldd el újra!`

/**
 * Mounts a button of the library and opens its dialog.
 *
 * @param opener - the button, on its own.
 * @param method - the provider's method that its dialog calls.
 * @param name - the button's name.
 * @returns the dialog.
 */
async function openDialog(opener: ReactNode, method: string, name: string) {
  const provider: object = {
    getList: (_resource: string, params: { filter: { path?: string } }) => {
      const data = FOLDERS[params.filter.path ?? "uploads"]
      return Promise.resolve({ data, total: data.length })
    },
    getMediaReferences: () => Promise.resolve({ data: [] }),
    [method]: write,
  }
  render(
    <CoreAdminContext
      dataProvider={testDataProvider(provider as Partial<DataProvider>)}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      queryClient={
        new QueryClient({ defaultOptions: { queries: { retry: false } } })
      }
    >
      <ResourceContextProvider value="media">{opener}</ResourceContextProvider>
      {/* On a slow computer, too, a notice is still there when it is read. */}
      <Notification duration={600_000} />
    </CoreAdminContext>
  )
  await userEvent.click(await screen.findByRole("button", { name }))
  return within(await screen.findByRole("dialog"))
}

type OpenedDialog = Awaited<ReturnType<typeof openDialog>>

/**
 * Presses a button of a dialog once it can be pressed.
 *
 * @param dialog - the dialog.
 * @param name - the button's name.
 */
async function press(dialog: OpenedDialog, name: string): Promise<void> {
  const button = dialog.getByRole("button", { name })
  await waitFor(() => {
    expect(button).toBeEnabled()
  })
  await userEvent.click(button)
}

beforeEach(() => {
  write.mockReset()
  toast.dismiss()
  // ra-core logs each refusal.
  vi.spyOn(console, "error").mockImplementation(() => undefined)
})

/** The dialogs that take a name. */
const NAMES: readonly {
  /** The dialog's title. */
  readonly title: string
  /** The input's name. */
  readonly label: string
  /** The name of the button that sends the request. */
  readonly submit: string
  /** Opens the dialog. */
  readonly open: () => Promise<OpenedDialog>
}[] = [
  {
    title: "„Új mappa”",
    label: hu.media.new_folder.name,
    submit: hu.media.new_folder.submit,
    open: () =>
      openDialog(
        <NewFolderButton parent="uploads" />,
        "create",
        hu.media.new_folder.open
      ),
  },
  {
    title: "„Átnevezés”",
    label: hu.media.rename.name,
    submit: hu.media.rename.submit,
    open: () =>
      openDialog(
        <RelocateButtons entry={MOVED} />,
        "renameMedia",
        "Átnevezés: régi"
      ),
  },
]

describe.each(NAMES)("a refused name: $title", ({ label, submit, open }) => {
  /**
   * Opens the dialog and sends the name „foglalt”.
   *
   * @returns the dialog, its input and its button, and what answers.
   */
  async function sendTaken() {
    const answer = held<unknown>()
    write.mockReturnValueOnce(answer.promise)
    const dialog = await open()
    const input = dialog.getByRole("textbox", { name: label })
    const button = dialog.getByRole("button", { name: submit })
    await userEvent.clear(input)
    await userEvent.type(input, "foglalt")
    await waitFor(() => {
      expect(button).toBeEnabled()
    })
    await userEvent.keyboard("{Enter}")
    await waitFor(() => {
      expect(write).toHaveBeenCalledOnce()
    })
    return {
      dialog,
      input,
      button,
      refuse: async (error: Error) => {
        // Under way until here: what was typed, was typed during the request.
        expect(button).toBeDisabled()
        answer.refuse(error)
        await waitFor(() => {
          expect(button).toBeEnabled()
        })
        await settled()
      },
    }
  }

  it("is shown at the input only while that holds it", async () => {
    const { dialog, input, refuse } = await sendTaken()
    await refuse(taken("name"))
    expect(dialog.getByRole("alert").textContent).toBe(TAKEN)
    expect(input).toBeInvalid()
    expect(input).toHaveAccessibleDescription(TAKEN)
    expect(input).toHaveValue("foglalt")

    await userEvent.type(input, "2")
    expect(dialog.queryByRole("alert")).toBeNull()
    expect(input).toBeValid()
    expect(input).not.toHaveAccessibleDescription()

    // It is as refused as before.
    await userEvent.type(input, "{Backspace}")
    expect(input).toHaveAccessibleDescription(TAKEN)
  })

  it("is told above the form when it was corrected meanwhile, and the correction goes out next", async () => {
    const { dialog, input, button, refuse } = await sendTaken()
    await userEvent.type(input, "2")
    await refuse(taken("name"))
    expect(dialog.getByRole("alert").textContent).toBe(cameLate(label, TAKEN))
    expect(input).toBeValid()
    expect(input).not.toHaveAccessibleDescription()
    expect(input).toHaveValue("foglalt2")
    expect(input).toHaveFocus()

    // It stays while the name is typed on, and goes with the next press.
    await userEvent.type(input, "6")
    expect(dialog.getByRole("alert").textContent).toBe(cameLate(label, TAKEN))
    write.mockReturnValueOnce(held().promise)
    await userEvent.click(button)
    await waitFor(() => {
      expect(write).toHaveBeenCalledTimes(2)
    })
    expect(write.mock.lastCall?.[1]).toMatchObject({
      data: { name: "foglalt26" },
    })
    expect(dialog.queryByRole("alert")).toBeNull()
  })

  it.each([
    ["server_busy", 503, "is as it was sent", "", BUSY],
    ["server_busy", 503, "was changed meanwhile", "2", BUSY],
    // The renamed entry is gone, or the folder that gets the new one.
    ["not_found", 404, "is as it was sent", "", GONE],
    ["not_found", 404, "was changed meanwhile", "2", GONE],
  ] as const)(
    "is not blamed for a refusal of the whole request, %s (%i): the name %s",
    async (error, status, _what, typed, reason) => {
      const { dialog, input, refuse } = await sendTaken()
      if (typed !== "") {
        await userEvent.type(input, typed)
      }
      await refuse(refusedWhole(error, status))
      expect(dialog.getByRole("alert").textContent).toBe(reason)
      expect(input).toBeValid()
      expect(input).not.toHaveAccessibleDescription()
      // No other name helps, so none takes the reason away.
      await userEvent.type(input, "3")
      expect(dialog.getByRole("alert").textContent).toBe(reason)
    }
  )
})

describe("a refused folder: „Áthelyezés”", () => {
  const { submit, up } = hu.media.move

  /**
   * Opens the dialog and sends the folder `uploads/docs`.
   *
   * @returns the dialog, its button, what opens the folder beside the refused
   *   one and goes back, and what answers.
   */
  async function sendDocs() {
    const answer = held<unknown>()
    write.mockReturnValueOnce(answer.promise)
    const dialog = await openDialog(
      <RelocateButtons entry={MOVED} />,
      "moveMedia",
      "Áthelyezés: régi"
    )
    const button = dialog.getByRole("button", { name: submit })
    const openBelow = async (name: string) => {
      await userEvent.click(await dialog.findByRole("button", { name }))
      await dialog.findByText(`Ide kerül: uploads/${name}`)
    }
    const goUp = () => userEvent.click(dialog.getByRole("button", { name: up }))
    await openBelow("docs")
    await waitFor(() => {
      expect(button).toBeEnabled()
    })
    await userEvent.click(button)
    await waitFor(() => {
      expect(write).toHaveBeenCalledOnce()
    })
    return { dialog, button, openBelow, goUp, answer }
  }

  describe.each([
    ["has the name already", () => taken("folder"), TAKEN],
    // On no field: the server gives the same answer when the entry is gone.
    ["is gone", () => refusedWhole("not_found", 404), GONE],
  ])("that %s", (_what, refusal, reason) => {
    it("is shown only while the dialog shows that folder", async () => {
      const { dialog, openBelow, goUp, answer } = await sendDocs()
      answer.refuse(refusal())
      expect((await dialog.findByRole("alert")).textContent).toBe(reason)
      await goUp()
      expect(dialog.queryByRole("alert")).toBeNull()
      await openBelow("posts")
      expect(dialog.queryByRole("alert")).toBeNull()
    })

    it("is told with its path when another folder was opened meanwhile", async () => {
      const { dialog, button, openBelow, goUp, answer } = await sendDocs()
      await goUp()
      await openBelow("posts")
      // The first request is under way still.
      expect(button).toBeDisabled()
      answer.refuse(refusal())
      expect((await dialog.findByRole("alert")).textContent).toBe(
        cameLate("uploads/docs", reason)
      )
      await waitFor(() => {
        expect(button).toBeEnabled()
      })
      write.mockReturnValueOnce(held().promise)
      await userEvent.click(button)
      await waitFor(() => {
        expect(write).toHaveBeenCalledTimes(2)
      })
      expect(write.mock.lastCall?.[1]).toMatchObject({
        data: { folder: "uploads/posts" },
      })
      expect(dialog.queryByRole("alert")).toBeNull()
    })
  })

  it("is not blamed for a refusal of the whole request", async () => {
    const { dialog, goUp, answer } = await sendDocs()
    answer.refuse(refusedWhole("server_busy", 503))
    expect((await dialog.findByRole("alert")).textContent).toBe(BUSY)
    await goUp()
    expect(dialog.getByRole("alert").textContent).toBe(BUSY)
  })
})

/** The ways to close a dialog. */
const CLOSINGS: readonly (readonly [string, () => Promise<unknown>])[] = [
  ["Escape", () => userEvent.keyboard("{Escape}")],
  [
    "„Bezárás”",
    () =>
      userEvent.click(screen.getByRole("button", { name: hu.ra.action.close })),
  ],
  [
    "a click beside it",
    () =>
      userEvent.click(
        document.querySelector<HTMLElement>("[data-slot=dialog-overlay]")!
      ),
  ],
]

/** The notices on the screen, each with its kind. */
const notices = () =>
  [...document.querySelectorAll<HTMLElement>("[data-sonner-toast]")].map(
    ({ dataset, textContent }) => [dataset.type, textContent]
  )

describe.each([
  {
    title: "„Új mappa”",
    field: "name",
    opener: hu.media.new_folder.open,
    done: hu.media.new_folder.created,
    send: async () => {
      await NAMES[0].open()
      await userEvent.type(screen.getByRole("textbox"), "foglalt{Enter}")
    },
  },
  {
    title: "„Átnevezés”",
    field: "name",
    opener: "Átnevezés: régi",
    done: hu.media.rename.done,
    send: async () => {
      const dialog = await NAMES[1].open()
      await userEvent.type(dialog.getByRole("textbox"), "foglalt")
      await press(dialog, hu.media.rename.submit)
    },
  },
  {
    title: "„Áthelyezés”",
    field: "folder",
    opener: "Áthelyezés: régi",
    done: hu.media.move.done,
    send: async () => {
      const dialog = await openDialog(
        <RelocateButtons entry={MOVED} />,
        "moveMedia",
        "Áthelyezés: régi"
      )
      await userEvent.click(await dialog.findByRole("button", { name: "docs" }))
      await press(dialog, hu.media.move.submit)
    },
  },
])("closed before the answer: $title", ({ field, opener, done, send }) => {
  /**
   * Sends the request, and closes the dialog while it is under way.
   *
   * @param close - what closes it; Escape by default.
   * @returns what answers.
   */
  async function sendAndClose(close = CLOSINGS[0][1]) {
    const answer = held<unknown>()
    write.mockReturnValueOnce(answer.promise)
    await send()
    await waitFor(() => {
      expect(write).toHaveBeenCalledOnce()
    })
    await close()
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(notices()).toEqual([])
    return answer
  }

  it.each(CLOSINGS)("tells a refusal in a notice: %s", async (_how, close) => {
    const answer = await sendAndClose(close)
    answer.refuse(taken(field))
    await waitFor(() => {
      expect(notices()).toEqual([["error", TAKEN]])
    })
    expect(screen.queryByRole("dialog")).toBeNull()
  })

  it("tells in a notice that it was done", async () => {
    const answer = await sendAndClose()
    answer.letGo({ data: folder("uploads/foglalt") })
    await waitFor(() => {
      expect(notices()).toEqual([["success", done]])
    })
  })

  it("tells nothing when the session had ended", async () => {
    const answer = await sendAndClose()
    // What ra-core makes of a refusal that signed the user out.
    answer.letGo({ data: {} })
    await settled()
    // Also none that is on its way to the screen.
    expect(toast.getToasts()).toEqual([])
  })

  it("leaves the dialog that was opened again to the next request", async () => {
    const answer = await sendAndClose()
    await userEvent.click(screen.getByRole("button", { name: opener }))
    const dialog = within(await screen.findByRole("dialog"))
    answer.refuse(taken(field))
    await waitFor(() => {
      expect(notices()).toEqual([["error", TAKEN]])
    })
    expect(dialog.queryByRole("alert")).toBeNull()
  })
})

it("a folder that was made late does not close „Új mappa”, open again for the next one", async () => {
  const answer = held<unknown>()
  write.mockReturnValueOnce(answer.promise)
  await NAMES[0].open()
  await userEvent.type(screen.getByRole("textbox"), "első{Enter}")
  await waitFor(() => {
    expect(write).toHaveBeenCalledOnce()
  })
  await userEvent.keyboard("{Escape}")
  await waitFor(() => {
    expect(screen.queryByRole("dialog")).toBeNull()
  })
  await userEvent.click(
    screen.getByRole("button", { name: hu.media.new_folder.open })
  )
  await userEvent.type(await screen.findByRole("textbox"), "második")
  answer.letGo({ data: folder("uploads/első") })
  await waitFor(() => {
    expect(notices()).toEqual([["success", hu.media.new_folder.created]])
  })
  await settled()
  expect(screen.getByRole("textbox")).toHaveValue("második")
})
