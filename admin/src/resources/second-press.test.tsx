/**
 * The actions outside a form, pressed twice (`use-press-once.ts`): each sends
 * its request once, and the editor gets the one notice of success, without
 * the refusal of a second request beside it.
 *
 * Two moments let a second press through, and no test here waits for a slow
 * computer to meet them:
 *
 * - **Before React has heard of the first press.** Both come in one go, as a
 *   browser delivers the two that queued up while the page was busy.
 * - **After the answer, while the button is still there.** The test holds back
 *   what is read again, or what react-query tells the page, or lets the dialog
 *   fade out without an end.
 *
 * The provider plays the server: it does the first request and refuses each
 * later one, as the server refuses a step that is done already. The page copy,
 * which leads to another page, is in `pages/ClonePageButton.test.tsx`, and a dish
 * made in the picker in `dishes/DishPicker.test.tsx`.
 */
import { QueryClient } from "@tanstack/react-query"
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  RecordContextProvider,
  ResourceContextProvider,
  TestMemoryRouter,
  testDataProvider,
  useGetList,
  useGetOne,
  useRecordContext,
  type DataProvider,
  type Identifier,
  type RaRecord,
} from "ra-core"
import type { ReactNode } from "react"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { refusalError } from "@/api/error-envelope"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { PostResponse } from "@/bindings/PostResponse"
import type { UserResponse } from "@/bindings/UserResponse"
import { Notification } from "@/components/admin/notification"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { fadePopupsForever } from "@/test/fading-popups"
import { holdBackQueryNews } from "@/test/query-news"

import { DeleteMediaButton } from "./media/DeleteMediaButtons"
import { NewFolderButton } from "./media/NewFolderButton"
import { RelocateButtons } from "./media/RelocateButtons"
import { PostLink } from "./posts/PostLink"
import { showBulkDeleteOutcome } from "./trash/DeleteSelectedButton"
import { GlobalTrashButtons } from "./trash/GlobalTrashButtons"
import {
  MoveToTrashButton,
  PurgeButton,
  RestoreButton,
} from "./trash/TrashButtons"
import { showUndoNotice } from "./trash/UndoNotice"
import type { TrashRow } from "./trash/global-trash-handlers"
import { AccountStateButton } from "./users/AccountStateButtons"
import {
  ResetLinkButton,
  TemporaryPasswordButton,
} from "./users/CredentialButtons"
import { SignInLockField } from "./users/SignInLock"
import { TwoFactorResetButton } from "./users/TwoFactorReset"

/** Invented records. */
const LABEL = { id: 2, name: "Sport" }
const USER: UserResponse = {
  id: 7,
  version: "2026-11-30T08:00:00.000001Z",
  name: "Próba Anna",
  email: "anna@example.test",
  roles: ["writer"],
  extra_permissions: [],
  active: true,
  totp_enabled: true,
  last_login_at: null,
  deleted_at: null,
}
const DRAFT: PostResponse = {
  id: 9,
  version: "2026-11-30T08:00:00.000001Z",
  title: "Őszi hír",
  description: null,
  color: "#1E88E5",
  index_image: "/storage/posts_images/index/2a3b.png",
  images: [],
  label_ids: [],
  author_id: 8,
  author_name: "Alma szakkör",
  featured: false,
  date: "2026-10-24",
  published: false,
}
const PICTURE: MediaEntryResponse = {
  id: "uploads/kep.png",
  name: "kep.png",
  kind: "image",
  size: 10,
  modified_at: "2026-11-30T08:00:00Z",
  src: "/storage/uploads/kep.png",
  public_url: null,
}
/** The folder that {@link PICTURE} is moved to. */
const FOLDER: MediaEntryResponse = {
  ...PICTURE,
  id: "uploads/regi",
  name: "regi",
  kind: "folder",
  size: null,
  src: null,
}
/** {@link LABEL} as a row of the global trash. */
const TRASHED: TrashRow = {
  id: "labels/2",
  resource: "labels",
  recordId: 2,
  label: "Sport",
  deleted: { at: "2026-12-01T08:00:00Z", by: { kind: "system" } },
}

const { deactivate, activate } = hu.trash
const { two_factor, reset_link, temporary_password, sign_in_lock } =
  hu.resources.users
const { regenerate } = hu.resources.posts.link
const { new_folder, rename, move } = hu.media

/** A method of the data provider that writes, as the tests watch it. */
type Write = ReturnType<typeof vi.fn<() => Promise<unknown>>>

/**
 * A write that the server does once.
 *
 * @param answer - what it answers to the first request.
 * @param code - the refusal of each later one.
 * @param status - that refusal's status.
 * @returns the provider's method.
 */
function doneOnce(
  answer: unknown,
  code: ErrorCode = "not_found",
  status = 404
): Write {
  let isDone = false
  return vi.fn(async () => {
    if (isDone) {
      throw refusalError(status, {
        error: code,
        description: "already done",
        field: null,
        params: { name: "uj" },
      })
    }
    isDone = true
    return Promise.resolve({ data: answer })
  })
}

/**
 * The same for a write that answers record by record.
 *
 * @param record - what names the record in the answer.
 * @returns the provider's method.
 */
function doneOnceEach(record: object): Write {
  let isDone = false
  return vi.fn(async () => {
    const refusal = isDone
      ? { error: "not_found", description: "gone", field: null, params: {} }
      : null
    isDone = true
    return Promise.resolve({ data: [{ ...record, refusal }] })
  })
}

/**
 * A read that answers at once the first time, and after that only when the
 * test lets it.
 *
 * @param first - what it answers first.
 * @param later - what it answers after that.
 * @returns the provider's method, and what lets it answer again.
 */
function heldRead(first: unknown, later: unknown) {
  let show: () => void = () => undefined
  const isShown = new Promise<void>((resolve) => {
    show = resolve
  })
  let isRead = false
  const read = vi.fn(async () => {
    if (!isRead) {
      isRead = true
      return first
    }
    await isShown
    return later
  })
  return {
    read,
    show: () => {
      act(show)
    },
  }
}

/** What a list of `rows` answers. */
const listOf = (...rows: readonly RaRecord[]) => ({
  data: rows,
  total: rows.length,
})

/**
 * The rows of a list, each with the button of the test. The list is read
 * again by a step that moves its records.
 *
 * @param props.resource - the list's resource.
 * @param props.children - the button.
 * @returns the rows.
 */
function Rows({
  resource,
  children,
}: {
  readonly resource: string
  readonly children: ReactNode
}) {
  const { data = [] } = useGetList(resource)
  return data.map((record) => (
    <RecordContextProvider key={record.id} value={record}>
      {children}
    </RecordContextProvider>
  ))
}

/**
 * The page of one record, with the button of the test. The record is read
 * again by a step that changes it.
 *
 * @param props.resource - the record's resource.
 * @param props.id - its id.
 * @param props.children - the button.
 * @returns the page, once the record was read.
 */
function RecordPage({
  resource,
  id,
  children,
}: {
  readonly resource: string
  readonly id: Identifier
  readonly children: ReactNode
}) {
  const { data } = useGetOne(resource, { id })
  return data === undefined ? null : (
    <RecordContextProvider value={data}>{children}</RecordContextProvider>
  )
}

/**
 * Mounts a button for an account that may do everything.
 *
 * @param button - the button, or a list of rows with it.
 * @param resource - the surrounding resource.
 * @param record - the surrounding record.
 * @param provider - the methods that the button needs.
 */
function mount(
  button: ReactNode,
  resource: string,
  record: RaRecord,
  provider: Readonly<Record<string, unknown>>
): void {
  render(
    <TestMemoryRouter>
      <CoreAdminContext
        dataProvider={testDataProvider(provider as Partial<DataProvider>)}
        authProvider={{
          login: () => Promise.resolve(),
          logout: () => Promise.resolve(),
          checkAuth: () => Promise.resolve(),
          checkError: () => Promise.resolve(),
          getPermissions: () => Promise.resolve(),
          canAccess: () => Promise.resolve(true),
        }}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={
          new QueryClient({ defaultOptions: { queries: { retry: false } } })
        }
      >
        <ResourceContextProvider value={resource}>
          <RecordContextProvider value={record}>{button}</RecordContextProvider>
        </ResourceContextProvider>
        {/* On a slow computer, too, a notice is still there when it is read. */}
        <Notification duration={600_000} />
      </CoreAdminContext>
    </TestMemoryRouter>
  )
}

const button = (name: string | RegExp) => screen.findByRole("button", { name })

/**
 * Opens a button's dialog.
 *
 * @param opener - the button's name.
 * @param confirm - the name of the dialog's button that sends the request.
 * @param change - what the dialog waits for before it sends anything, if it
 *   does.
 * @returns that button, once it can be pressed.
 */
async function openDialog(
  opener: string | RegExp,
  confirm: string,
  change?: () => Promise<void>
): Promise<HTMLElement> {
  await userEvent.click(await button(opener))
  const found = within(await screen.findByRole("dialog")).getByRole("button", {
    name: confirm,
  })
  await change?.()
  await waitFor(() => {
    expect(found).toBeEnabled()
  })
  return found
}

/**
 * Leaves time for a second request, which must not come. What must come is
 * waited for by itself, however long it takes.
 */
const settled = () =>
  act(
    () =>
      new Promise<void>((resolve) => {
        setTimeout(resolve, 20)
      })
  )

/** Presses a button twice before React hears of the first press. */
async function pressTwice(pressed: HTMLElement): Promise<void> {
  act(() => {
    pressed.click()
    pressed.click()
  })
  await settled()
}

/** Presses a button again, in every way that a person has. */
async function pressAgain(pressed: HTMLElement): Promise<void> {
  // Without the check of `pointer-events`: a dialog that fades out has it on
  // what lies behind it, not on itself.
  await userEvent.click(pressed, { pointerEventsCheck: 0 })
  act(() => {
    pressed.focus()
  })
  await userEvent.keyboard("{Enter}")
  act(() => {
    pressed.click()
  })
  await settled()
}

/**
 * Waits for the notices of an action.
 *
 * @param kinds - their kinds: „success”, „error”, …
 */
const expectNotices = (...kinds: readonly string[]) =>
  waitFor(() => {
    expect(
      [...document.querySelectorAll<HTMLElement>("[data-sonner-toast]")].map(
        ({ dataset }) => dataset.type
      )
    ).toEqual(kinds)
  })

beforeEach(() => {
  toast.dismiss()
  // ra-core logs the refusals that a second request would get.
  vi.spyOn(console, "error").mockImplementation(() => undefined)
})

/** An action whose button sends its request. */
interface Action {
  /** What the editor does. */
  readonly what: string
  /** The provider's method that writes, and what it does. */
  readonly write: readonly [string, () => Write]
  /**
   * Mounts the button.
   *
   * @param writes - the provider's method, by its name.
   */
  readonly mount: (writes: Readonly<Record<string, Write>>) => void
  /** Gives the button that sends the request, and answers what it asks. */
  readonly sends: () => Promise<HTMLElement>
  /** The notices of a request that was done; one of success by default. */
  readonly leaves?: readonly string[]
}

/** A write that the server does each time, such as the issue of a password. */
const doneAlways = (answer: unknown): Write =>
  vi.fn(() => Promise.resolve({ data: answer }))

/**
 * A write that the server refuses each time.
 *
 * @param code - the refusal.
 * @param status - its status.
 * @returns the provider's method.
 */
const refused = (code: ErrorCode, status: number): Write =>
  vi.fn(() =>
    Promise.reject(
      refusalError(status, {
        error: code,
        description: "refused",
        field: null,
        params: {},
      })
    )
  )

/** A draft's link. */
const LINK = { kind: "preview", url: "https://www.example.test/uj" }

/** Mounts the link of {@link DRAFT} in its form. */
const mountPostLink = (writes: Readonly<Record<string, Write>>) => {
  mount(
    <Form>
      <PostLink />
    </Form>,
    "posts",
    DRAFT,
    { getPostLink: () => Promise.resolve({ data: LINK }), ...writes }
  )
}

/** Mounts „Átnevezés” and „Áthelyezés” of {@link PICTURE}. */
const mountRelocateButtons = (writes: Readonly<Record<string, Write>>) => {
  mount(<RelocateButtons entry={PICTURE} />, "media", LABEL, {
    getMediaReferences: () => Promise.resolve({ data: [] }),
    getList: () => Promise.resolve(listOf(FOLDER)),
    ...writes,
  })
}

const ACTIONS: readonly Action[] = [
  {
    what: "„Törlés” of a record",
    write: ["delete", () => doneOnce(LABEL)],
    mount: (writes) => {
      mount(<MoveToTrashButton />, "labels", LABEL, writes)
    },
    sends: () => openDialog(hu.ra.action.delete, hu.ra.action.delete),
  },
  {
    what: "„Visszaállítás” of a record",
    write: ["restore", () => doneOnce(LABEL)],
    mount: (writes) => {
      mount(<RestoreButton />, "labels", LABEL, writes)
    },
    sends: () => button(hu.trash.restore.action),
  },
  {
    what: "„Végleges törlés” of a record",
    write: ["purge", () => doneOnce(LABEL)],
    mount: (writes) => {
      mount(<PurgeButton />, "labels", LABEL, writes)
    },
    sends: () => openDialog(hu.trash.purge.action, hu.trash.purge.action),
  },
  {
    what: "„Visszaállítás” in the global trash",
    write: ["restoreMany", () => doneOnceEach(TRASHED)],
    mount: (writes) => {
      mount(<GlobalTrashButtons rows={[TRASHED]} />, "trash", TRASHED, writes)
    },
    sends: () => button(hu.trash.restore.action),
  },
  {
    what: "„Végleges törlés” in the global trash",
    write: ["purgeMany", () => doneOnceEach(TRASHED)],
    mount: (writes) => {
      mount(<GlobalTrashButtons rows={[TRASHED]} />, "trash", TRASHED, writes)
    },
    sends: () => openDialog(hu.trash.purge.action, hu.trash.purge.action),
  },
  {
    what: "„Deaktiválás” of an account",
    write: ["deactivate", () => doneOnce(USER, "record_changed", 409)],
    mount: (writes) => {
      mount(<AccountStateButton />, "users", USER, writes)
    },
    sends: () => openDialog(deactivate.action, deactivate.action),
  },
  {
    what: "„Aktiválás” of an account",
    write: ["activate", () => doneOnce(USER, "record_changed", 409)],
    mount: (writes) => {
      const user = { ...USER, active: false }
      mount(<AccountStateButton />, "users", user, writes)
    },
    sends: () => button(activate.action),
  },
  {
    what: "the reset of an account's two-factor sign-in",
    write: ["resetTwoFactor", () => doneOnce(USER, "totp.not_enabled", 409)],
    mount: (writes) => {
      mount(<TwoFactorResetButton />, "users", USER, writes)
    },
    sends: () => openDialog(two_factor.reset, two_factor.reset),
  },
  {
    // Each one writes an entry of the account's activity.
    what: "„Zárolás feloldása” of an account",
    write: ["unlock", () => doneAlways({ locked_until: null })],
    mount: (writes) => {
      mount(<SignInLockField />, "users", USER, {
        getSignInLock: () =>
          Promise.resolve({ data: { locked_until: "2026-12-24T10:00:00Z" } }),
        ...writes,
      })
    },
    sends: () => button(sign_in_lock.unlock),
  },
  {
    // Each one ends the password before it.
    what: "the issue of a temporary password",
    write: [
      "issueTemporaryPassword",
      () =>
        doneAlways({
          password: "ABCDEFGHJKLMNPQR",
          expires_at: "2026-12-27T10:00:00Z",
        }),
    ],
    mount: (writes) => {
      mount(<TemporaryPasswordButton />, "users", USER, writes)
    },
    sends: () => openDialog(temporary_password.title, temporary_password.issue),
    leaves: [],
  },
  {
    // Each one ends the link before it.
    what: "a new preview link",
    write: ["regeneratePreviewToken", () => doneAlways(LINK)],
    mount: mountPostLink,
    sends: () => openDialog(regenerate, regenerate),
  },
  {
    what: "„Új mappa” of the media library",
    write: [
      "create",
      () => doneOnce({ id: "uploads/uj" }, "media.name_taken", 409),
    ],
    mount: (writes) => {
      mount(<NewFolderButton parent="uploads" />, "media", LABEL, writes)
    },
    sends: async () => {
      const submit = await openDialog(new_folder.open, new_folder.submit)
      await userEvent.type(screen.getByRole("textbox"), "uj")
      return submit
    },
  },
  {
    what: "„Átnevezés” of a file",
    write: ["renameMedia", () => doneOnce(PICTURE)],
    mount: mountRelocateButtons,
    sends: () =>
      openDialog(
        rename.open_for.replace("%{name}", PICTURE.name),
        rename.submit,
        () => userEvent.type(screen.getByRole("textbox"), "{Home}uj-")
      ),
  },
  {
    what: "„Áthelyezés” of a file",
    write: ["moveMedia", () => doneOnce(PICTURE)],
    mount: mountRelocateButtons,
    sends: () =>
      openDialog(
        move.open_for.replace("%{name}", PICTURE.name),
        move.submit,
        async () => userEvent.click(await button(FOLDER.name))
      ),
  },
  {
    what: "„Törlés” of a file",
    write: ["deleteMedia", () => doneOnceEach({ path: PICTURE.id, id: 5 })],
    mount: (writes) => {
      mount(<DeleteMediaButton entry={PICTURE} />, "media", LABEL, {
        getMediaReferences: () => Promise.resolve({ data: [] }),
        ...writes,
      })
    },
    sends: () =>
      openDialog(
        hu.media.delete.open_for.replace("%{name}", PICTURE.name),
        hu.media.delete.submit
      ),
  },
]

describe("two presses, before React hears of the first", () => {
  it.each(ACTIONS)(
    "send one request: $what",
    async ({
      write: [method, does],
      mount: show,
      sends,
      leaves = ["success"],
    }) => {
      const write = does()
      show({ [method]: write })
      await pressTwice(await sends())
      expect(write).toHaveBeenCalledOnce()
      await expectNotices(...leaves)
    }
  )
})

it.each(ACTIONS)(
  "works again after a refusal: $what",
  async ({ write: [method], mount: show, sends }) => {
    const write = refused("server_busy", 503)
    show({ [method]: write })
    const pressed = await sends()
    await userEvent.click(pressed)
    await waitFor(() => {
      expect(write).toHaveBeenCalledOnce()
    })
    await settled()
    // The dialog is closed, or it is still there and says what is wrong.
    const again = pressed.isConnected ? pressed : await sends()
    await waitFor(() => {
      expect(again).toBeEnabled()
    })
    await userEvent.click(again)
    await waitFor(() => {
      expect(write).toHaveBeenCalledTimes(2)
    })
  }
)

/** An action whose record stays on the screen until it was read again. */
interface ReadAgainAction {
  /** What the editor does. */
  readonly what: string
  /** The record's resource. */
  readonly resource: string
  /** The record, as it was. */
  readonly record: RaRecord
  /** The record after the step, unless it leaves its list. */
  readonly then?: RaRecord
  /** Whether the record's own page is on the screen, and not its list. */
  readonly onItsPage?: true
  /** The button. */
  readonly children: ReactNode
  /** The provider's method, and what it does. */
  readonly write: readonly [string, () => Write]
  /** The name of the button. */
  readonly name: string
  /** Whether it asks first, in a dialog whose button has the same name. */
  readonly asks?: true
  /** The name of the button that takes its place, if there is one. */
  readonly opposite?: string
}

/** The buttons of a row of the global trash. */
function TrashedButtons() {
  const row = useRecordContext<TrashRow>()
  return row === undefined ? null : <GlobalTrashButtons rows={[row]} />
}

/** „Deaktiválás”, which is in the list and on the account's page. */
const DEACTIVATE = {
  resource: "users",
  record: USER,
  then: { ...USER, active: false },
  children: <AccountStateButton />,
  write: ["deactivate", () => doneOnce(USER, "record_changed", 409)],
  name: deactivate.action,
  asks: true,
  opposite: activate.action,
} as const

const READ_AGAIN: readonly ReadAgainAction[] = [
  {
    what: "„Törlés” of a record",
    resource: "labels",
    record: LABEL,
    children: <MoveToTrashButton />,
    write: ["delete", () => doneOnce(LABEL)],
    name: hu.ra.action.delete,
    asks: true,
  },
  {
    what: "„Visszaállítás” of a record",
    resource: "labels",
    record: LABEL,
    children: <RestoreButton />,
    write: ["restore", () => doneOnce(LABEL)],
    name: hu.trash.restore.action,
  },
  {
    what: "„Végleges törlés” of a record",
    resource: "labels",
    record: LABEL,
    children: <PurgeButton />,
    write: ["purge", () => doneOnce(LABEL)],
    name: hu.trash.purge.action,
    asks: true,
  },
  {
    what: "„Visszaállítás” in the global trash",
    resource: "trash",
    record: TRASHED,
    children: <TrashedButtons />,
    write: ["restoreMany", () => doneOnceEach(TRASHED)],
    name: hu.trash.restore.action,
  },
  {
    what: "„Végleges törlés” in the global trash",
    resource: "trash",
    record: TRASHED,
    children: <TrashedButtons />,
    write: ["purgeMany", () => doneOnceEach(TRASHED)],
    name: hu.trash.purge.action,
    asks: true,
  },
  { what: "„Deaktiválás” of an account", ...DEACTIVATE },
  {
    what: "„Deaktiválás” on the account's page",
    ...DEACTIVATE,
    onItsPage: true,
  },
  {
    what: "„Aktiválás” of an account",
    resource: "users",
    record: { ...USER, active: false },
    then: USER,
    children: <AccountStateButton />,
    write: ["activate", () => doneOnce(USER, "record_changed", 409)],
    name: activate.action,
    opposite: deactivate.action,
  },
  {
    what: "the reset of an account's two-factor sign-in",
    resource: "users",
    record: USER,
    then: { ...USER, totp_enabled: false },
    onItsPage: true,
    children: <TwoFactorResetButton />,
    write: ["resetTwoFactor", () => doneOnce(USER, "totp.not_enabled", 409)],
    name: two_factor.reset,
    asks: true,
  },
]

describe("a press after the answer, while the record is read again", () => {
  it.each(READ_AGAIN)(
    "sends nothing: $what",
    async ({
      resource,
      record,
      then,
      onItsPage,
      children,
      write: [method, does],
      name,
      asks,
      opposite,
    }) => {
      fadePopupsForever()
      const write = does()
      const list = heldRead(
        listOf(record),
        then === undefined ? listOf() : listOf(then)
      )
      const page = heldRead({ data: record }, { data: then })
      mount(
        onItsPage === true ? (
          <RecordPage resource={resource} id={record.id}>
            {children}
          </RecordPage>
        ) : (
          <Rows resource={resource}>{children}</Rows>
        ),
        resource,
        record,
        { getList: list.read, getOne: page.read, [method]: write }
      )
      const opener = await button(name)
      const pressed = asks === true ? await openDialog(name, name) : opener
      await userEvent.click(pressed)
      await expectNotices("success")
      await settled()
      // Else the test would press a button that is gone.
      expect(pressed).toBeInTheDocument()
      await pressAgain(pressed)
      if (asks === true) {
        // It asks once more, and the dialog waits for what will be shown.
        act(() => {
          opener.click()
        })
        await waitFor(() => {
          expect(pressed.closest('[role="dialog"]')).toHaveAttribute(
            "data-open"
          )
        })
        await pressAgain(pressed)
      }
      expect(pressed).toBeDisabled()
      expect(write).toHaveBeenCalledOnce()

      // What was read takes the button away, or puts the opposite one there.
      list.show()
      page.show()
      await waitFor(() => {
        expect(pressed).not.toBeInTheDocument()
      })
      expect(write).toHaveBeenCalledOnce()
      await expectNotices("success")
      if (opposite !== undefined) {
        await waitFor(async () => {
          expect(await button(opposite)).toBeEnabled()
        })
      }
    }
  )
})

it("does not give „Zárolás feloldása” back before the page hears that the lock is over", async () => {
  const write = doneAlways({ locked_until: null })
  mount(<SignInLockField />, "users", USER, {
    unlock: write,
    getSignInLock: () =>
      Promise.resolve({ data: { locked_until: "2026-12-24T10:00:00Z" } }),
  })
  const pressed = await button(sign_in_lock.unlock)
  const tell = holdBackQueryNews()
  await userEvent.click(pressed)
  await expectNotices("success")
  await settled()
  expect(pressed).toBeInTheDocument()
  await pressAgain(pressed)
  expect(pressed).toBeDisabled()
  expect(write).toHaveBeenCalledOnce()

  tell()
  await waitFor(() => {
    expect(pressed).not.toBeInTheDocument()
  })
  await expectNotices("success")
})

it("gives the focus back to the button that asked, while the list is still read again", async () => {
  const list = heldRead(listOf(LABEL), listOf())
  mount(
    <Rows resource="labels">
      <MoveToTrashButton />
    </Rows>,
    "labels",
    LABEL,
    { getList: list.read, delete: doneOnce(LABEL) }
  )
  const { delete: remove } = hu.ra.action
  const opener = await button(remove)
  await userEvent.click(await openDialog(remove, remove))
  await waitFor(() => {
    expect(screen.queryByRole("dialog")).toBeNull()
  })
  await waitFor(() => {
    expect(opener).toHaveFocus()
  })
  expect(list.read).toHaveBeenCalledTimes(2)
})

it("lets a button work again when its list could not be read again", async () => {
  const write = doneOnce(LABEL)
  let reads = 0
  mount(
    <Rows resource="labels">
      <RestoreButton />
    </Rows>,
    "labels",
    LABEL,
    {
      getList: () => {
        reads += 1
        return reads === 1
          ? Promise.resolve({ data: [LABEL], total: 1 })
          : Promise.reject(new Error("no network"))
      },
      restore: write,
    }
  )
  const pressed = await button(hu.trash.restore.action)
  await userEvent.click(pressed)
  await waitFor(() => {
    expect(reads).toBe(2)
  })
  await waitFor(() => {
    expect(pressed).toBeEnabled()
  })
  expect(write).toHaveBeenCalledOnce()
})

/** An action whose dialog the server's refusal closes. */
interface RefusedAction {
  /** What the editor does. */
  readonly what: string
  /** The name of the button that asks. */
  readonly asks: string
  /** The name of the dialog's button that sends the request. */
  readonly sends: string
  /** Mounts it, and gives the write, which is refused each time. */
  readonly open: () => Write
}

const REFUSED: readonly RefusedAction[] = [
  {
    what: "a record's permanent delete",
    asks: hu.trash.purge.action,
    sends: hu.trash.purge.action,
    open: () => {
      const write = refused("not_found", 404)
      mount(<PurgeButton />, "labels", LABEL, { purge: write })
      return write
    },
  },
  {
    // The record that was refused stays, whatever the list will show, so the
    // button does not wait for it: the test never lets it be read again.
    what: "one of the records of a permanent delete",
    asks: hu.trash.purge.action,
    sends: hu.trash.purge.action,
    open: () => {
      const refusal = {
        error: "not_found",
        description: "gone",
        field: null,
        params: {},
      }
      const write: Write = vi.fn(() =>
        Promise.resolve({
          data: [
            { ...TRASHED, refusal: null },
            { ...TRASHED, id: 3, refusal },
          ],
        })
      )
      const rows = [TRASHED, { ...TRASHED, id: "labels/3", recordId: 3 }]
      const list = heldRead(listOf(...rows), listOf(rows[1]))
      mount(<SelectedRows />, "trash", TRASHED, {
        getList: list.read,
        purgeMany: write,
      })
      return write
    },
  },
  {
    what: "a new preview link",
    asks: regenerate,
    sends: regenerate,
    open: () => {
      const write = refused("not_found", 404)
      mountPostLink({ regeneratePreviewToken: write })
      return write
    },
  },
  {
    what: "a temporary password",
    asks: temporary_password.title,
    sends: temporary_password.issue,
    open: () => {
      const write = refused("server_busy", 503)
      mount(<TemporaryPasswordButton />, "users", USER, {
        issueTemporaryPassword: write,
      })
      return write
    },
  },
  {
    what: "a reset link",
    asks: reset_link.title,
    sends: reset_link.issue,
    open: () => {
      const write = refused("server_busy", 503)
      mount(<ResetLinkButton />, "users", USER, { issueResetLink: write })
      return write
    },
  },
]

/** Every row of the global trash as one selection, with its buttons. */
function SelectedRows() {
  const { data } = useGetList<TrashRow>("trash")
  return data === undefined ? null : <GlobalTrashButtons rows={data} />
}

/** Waits until the dialog of a button is closed, and still there. */
const expectFading = (inside: HTMLElement) =>
  waitFor(() => {
    expect(inside.closest('[role="dialog"]')).toHaveAttribute("data-closed")
  })

it.each(REFUSED)(
  "asks again after a refusal, and sends nothing from the dialog that fades out: $what",
  async ({ asks, sends, open }) => {
    fadePopupsForever()
    const write = open()
    const opener = await button(asks)
    const confirm = await openDialog(asks, sends)
    await userEvent.click(confirm)
    // The dialog is closed and still there, and the button opens it again.
    await expectFading(confirm)
    await waitFor(() => {
      expect(opener).toBeEnabled()
    })
    await pressAgain(confirm)
    expect(write).toHaveBeenCalledOnce()

    act(() => {
      opener.click()
    })
    await waitFor(() => {
      expect(confirm).toBeEnabled()
    })
    await userEvent.click(confirm, { pointerEventsCheck: 0 })
    await settled()
    expect(write).toHaveBeenCalledTimes(2)
  }
)

it.each(REFUSED)(
  "sends nothing from the dialog that „Mégse” closed: $what",
  async ({ asks, sends, open }) => {
    fadePopupsForever()
    const write = open()
    const confirm = await openDialog(asks, sends)
    await userEvent.click(await button(hu.ra.action.cancel))
    await expectFading(confirm)
    await pressAgain(confirm)
    expect(write).not.toHaveBeenCalled()
  }
)

/** The two notices with „Visszavonás”. */
const UNDO_NOTICES: readonly [string, string, () => Write, () => void][] = [
  [
    "of a delete",
    "restore",
    () => doneOnce(LABEL),
    () => {
      showUndoNotice("labels", LABEL)
    },
  ],
  [
    "of several",
    "restoreMany",
    () => doneOnceEach(LABEL),
    () => {
      showBulkDeleteOutcome("labels", {
        done: [{ resource: "labels", recordId: 2, label: "Sport" }],
        refused: [],
      })
    },
  ],
]

it.each(UNDO_NOTICES)(
  "restores once from the notice %s, also while the notice fades out",
  async (_whose, method, does, show) => {
    const write = does()
    // The notice itself, outside sonner, which takes a closed one away after
    // a moment: here it stays as long as the test needs it.
    const shown = vi.spyOn(toast, "success").mockReturnValueOnce("notice")
    show()
    mount(shown.mock.calls[0][0] as ReactNode, "labels", LABEL, {
      [method]: write,
    })
    const undo = await button(hu.ra.action.undo)
    await pressTwice(undo)
    expect(write).toHaveBeenCalledOnce()
    await expectNotices("success")
    await pressAgain(undo)
    expect(write).toHaveBeenCalledOnce()
    await expectNotices("success")
  }
)
