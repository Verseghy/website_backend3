/**
 * What react-query does with a request that nobody on the page follows any
 * more and that has no answer yet (`mutation-gc-time.ts`): it looks now and
 * then whether it may forget it, and does so soon after the answer. With a
 * `gcTime` of 0 it looked again and again without a pause.
 *
 * Every button of the admin that sends such a request with a `gcTime` of its
 * own is pressed here, and its screen left, while the test holds the answer
 * back. The clock is a fake one, which counts the timers: no test waits for
 * time.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  ListContextProvider,
  RecordContextProvider,
  ResourceContextProvider,
  TestMemoryRouter,
  testDataProvider,
  type DataProvider,
  type ListControllerResult,
  type RaRecord,
} from "ra-core"
import type { ReactNode } from "react"
import { Route, Routes } from "react-router-dom"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { PageResponse } from "@/bindings/PageResponse"
import type { PostResponse } from "@/bindings/PostResponse"
import type { UserResponse } from "@/bindings/UserResponse"
import { TreeWithDetails } from "@/components/tree/TreeWithDetails"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { held } from "@/test/saved-form"

import { ListOrderButtons } from "./ListOrderButtons"
import { DeleteMediaButton } from "./media/DeleteMediaButtons"
import { RelocateButtons } from "./media/RelocateButtons"
import { MUTATION_GC_TIME } from "./mutation-gc-time"
import { ClonePageButton } from "./pages/ClonePageButton"
import { PostLink } from "./posts/PostLink"
import {
  ResetLinkButton,
  TemporaryPasswordButton,
} from "./users/CredentialButtons"

/** Invented records. */
const USER: UserResponse = {
  id: 7,
  version: "2026-11-30T08:00:00.000001Z",
  name: "Próba Anna",
  email: "anna@example.test",
  roles: ["writer"],
  extra_permissions: [],
  active: true,
  totp_enabled: false,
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
const PAGE: PageResponse = {
  id: 4,
  title: "Az iskola története",
  slug: "tortenet",
  internal_note: null,
  seo_description: null,
  published: true,
  public_url: "http://localhost:5150/information/tortenet",
  version: "2026-12-01T08:00:00Z",
  updated_at: "2026-12-01T08:00:00Z",
  has_menu_item: false,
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
/** Two records of a hand-ordered list, or of a tree's top level. */
const ROWS = [
  { id: 1, parent_id: null, position: 0, name: "Első" },
  { id: 2, parent_id: null, position: 1, name: "Második" },
]

const { reset_link, temporary_password } = hu.resources.users
const { regenerate } = hu.resources.posts.link
const { move_up, move_down } = hu.tree

/** A tree screen with the second of {@link ROWS} selected. */
const TREE = (
  <Routes>
    <Route
      path="/menu_items/*"
      element={
        <TreeWithDetails<(typeof ROWS)[number]>
          resource="menu_items"
          messages={{
            label: "resources.menu_items.tree.label",
            newTopLevel: "resources.menu_items.tree.new_top_level",
            newChild: "resources.menu_items.tree.new_child",
            pick: "resources.menu_items.tree.pick",
            empty: "resources.menu_items.tree.empty",
            failed: "resources.menu_items.tree.failed",
          }}
          nodeName={({ name }) => name}
          create={() => null}
          edit={() => null}
        />
      }
    />
  </Routes>
)

/** One button that sends a request. */
interface Action {
  /** What the editor does. */
  readonly what: string
  /** The provider's method that writes. */
  readonly write: string
  /** The button's resource, and the record around it. */
  readonly of: readonly [string, RaRecord]
  /** The screen with the button. */
  readonly screen: ReactNode
  /** The provider's reads that the screen needs. */
  readonly reads?: Readonly<Record<string, unknown>>
  /** Presses the button, and answers what it asks. */
  readonly press: () => Promise<void>
}

/**
 * Presses a button once it can be pressed.
 *
 * @param name - its name.
 */
async function press(name: string): Promise<void> {
  const button = await screen.findByRole("button", { name })
  await waitFor(() => {
    expect(button).toBeEnabled()
  })
  await userEvent.click(button)
}

/**
 * Presses a button of the open dialog once it can be pressed.
 *
 * @param name - its name.
 */
async function confirm(name: string): Promise<void> {
  const button = within(await screen.findByRole("dialog")).getByRole("button", {
    name,
  })
  await waitFor(() => {
    expect(button).toBeEnabled()
  })
  await userEvent.click(button)
}

const noReferences = () => Promise.resolve({ data: [] })

const ACTIONS: readonly Action[] = [
  {
    what: "a move in a tree",
    write: "moveInTree",
    of: ["menu_items", ROWS[1]],
    screen: TREE,
    reads: { getTree: () => Promise.resolve({ data: ROWS }) },
    press: () => press(move_up),
  },
  {
    what: "a move in a list",
    write: "moveInList",
    of: ["banners", ROWS[1]],
    screen: (
      <ListContextProvider
        value={
          {
            sort: { field: "position", order: "ASC" },
            filterValues: {},
            total: ROWS.length,
          } as unknown as ListControllerResult
        }
      >
        <ListOrderButtons
          source="position"
          nameSource="name"
          labels={{
            up: "resources.banners.order.up",
            upHelp: "resources.banners.order.up_help",
            down: "resources.banners.order.down",
            downHelp: "resources.banners.order.down_help",
            place: "resources.banners.order.place",
          }}
        />
      </ListContextProvider>
    ),
    press: () => press(hu.resources.banners.order.up),
  },
  {
    what: "the delete of a file",
    write: "deleteMedia",
    of: ["media", PICTURE],
    screen: <DeleteMediaButton entry={PICTURE} />,
    reads: { getMediaReferences: noReferences },
    press: async () => {
      await press(hu.media.delete.open_for.replace("%{name}", PICTURE.name))
      await confirm(hu.media.delete.submit)
    },
  },
  {
    what: "the rename of a file",
    write: "renameMedia",
    of: ["media", PICTURE],
    screen: <RelocateButtons entry={PICTURE} />,
    reads: { getMediaReferences: noReferences },
    press: async () => {
      await press(hu.media.rename.open_for.replace("%{name}", PICTURE.name))
      await userEvent.type(await screen.findByRole("textbox"), "x", {
        initialSelectionStart: 0,
        initialSelectionEnd: 0,
      })
      await confirm(hu.media.rename.submit)
    },
  },
  {
    what: "the copy of a page",
    write: "clone",
    of: ["pages", PAGE],
    screen: <ClonePageButton />,
    press: () => press(hu.ra.action.clone),
  },
  {
    what: "a new preview link",
    write: "regeneratePreviewToken",
    of: ["posts", DRAFT],
    screen: (
      <Form>
        <PostLink />
      </Form>
    ),
    reads: {
      getPostLink: () =>
        Promise.resolve({
          data: { kind: "preview", url: "https://www.example.test/regi" },
        }),
    },
    press: async () => {
      await press(regenerate)
      await confirm(regenerate)
    },
  },
  {
    what: "a reset link",
    write: "issueResetLink",
    of: ["users", USER],
    screen: <ResetLinkButton />,
    press: async () => {
      await press(reset_link.title)
      await confirm(reset_link.issue)
    },
  },
  {
    what: "a temporary password",
    write: "issueTemporaryPassword",
    of: ["users", USER],
    screen: <TemporaryPasswordButton />,
    press: async () => {
      await press(temporary_password.title)
      await confirm(temporary_password.issue)
    },
  },
]

/**
 * Mounts the screen of an action, for an account that may do everything,
 * over a server that answers the writes when the test lets it.
 *
 * @param action - the action.
 * @returns the provider's method that writes, what refuses its held answers,
 *   react-query's mutations, and what leaves the screen.
 */
function mount({
  write,
  of: [resource, record],
  screen: shown,
  reads,
}: Action) {
  const answer = held<unknown>()
  const send = vi.fn(() => answer.promise)
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const { unmount } = render(
    <TestMemoryRouter initialEntries={[`/${resource}/${String(record.id)}`]}>
      <CoreAdminContext
        dataProvider={testDataProvider({
          ...reads,
          [write]: send,
        } as Partial<DataProvider>)}
        authProvider={{
          login: () => Promise.resolve(),
          logout: () => Promise.resolve(),
          checkAuth: () => Promise.resolve(),
          checkError: () => Promise.resolve(),
          canAccess: () => Promise.resolve(true),
        }}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
      >
        <ResourceContextProvider value={resource}>
          <RecordContextProvider value={record}>{shown}</RecordContextProvider>
        </ResourceContextProvider>
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  return {
    send,
    refuse: () => {
      answer.refuse(new Error("no network"))
    },
    mutations: () => queryClient.getMutationCache().getAll(),
    leave: unmount,
  }
}

/** How long the tests watch on the fake clock, while the answer is held. */
const WATCHED = 10 * MUTATION_GC_TIME

/**
 * Stops the clock, does something, and counts the timers that are set while
 * {@link WATCHED} goes by on the stopped clock.
 *
 * @param letGo - what leaves a request without a follower.
 * @returns the number of timers.
 */
function timersAfter(letGo: () => void): number {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] })
  const timers = vi.spyOn(globalThis, "setTimeout")
  letGo()
  vi.advanceTimersByTime(0)
  timers.mockClear()
  vi.advanceTimersByTime(WATCHED)
  return timers.mock.calls.length
}

beforeEach(() => {
  // ra-core logs the refusal that ends each test.
  vi.spyOn(console, "error").mockImplementation(() => undefined)
})

afterEach(() => {
  // The spy of the fake clock's timers first, or it would stay.
  vi.restoreAllMocks()
  vi.useRealTimers()
})

describe("a request without an answer", () => {
  it.each(ACTIONS)(
    "is looked after with pauses once its screen was left, and forgotten soon after the answer: $what",
    async (action) => {
      const { send, refuse, mutations, leave } = mount(action)
      await action.press()
      await waitFor(() => {
        expect(send).toHaveBeenCalledOnce()
      })
      expect(timersAfter(leave)).toBe(WATCHED / MUTATION_GC_TIME)
      expect(mutations()).toHaveLength(1)

      refuse()
      await vi.advanceTimersByTimeAsync(MUTATION_GC_TIME)
      expect(mutations()).toEqual([])
    }
  )

  it("is looked after with pauses once the tree, whose screen is still there, got a later press", async () => {
    const [move] = ACTIONS
    const { send, mutations } = mount(move)
    await move.press()
    await waitFor(() => {
      expect(send).toHaveBeenCalledOnce()
    })
    const down = await screen.findByRole("button", { name: move_down })
    expect(down).toBeEnabled()
    expect(
      timersAfter(() => {
        down.click()
      })
    ).toBe(WATCHED / MUTATION_GC_TIME)
    // The second waits for the answer to the first, which the page has let go.
    expect(mutations()).toHaveLength(2)
    expect(send).toHaveBeenCalledOnce()
  })
})
