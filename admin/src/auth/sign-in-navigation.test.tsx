/**
 * The admin's router provider on its own: which navigations it treats as
 * the one to the sign-in page, that this one is on screen when the call
 * returns, and that every other one stays a React transition; which ones a
 * blocker can stop; and when it ends what the old page waits for.
 * `sign-out-flows.test.tsx` runs it through the whole admin.
 */
import { lazy, Suspense, type ReactNode } from "react"
import { act, render, screen } from "@testing-library/react"
import fc from "fast-check"
import {
  RouterProviderContext,
  useBlocker,
  useNavigate,
  type RouterNavigateFunction,
} from "ra-core"
import {
  Route,
  RouterProvider,
  Routes,
  createMemoryRouter,
} from "react-router-dom"
import { beforeEach, describe, expect, it } from "vitest"

import { adminRoutes } from "@/router"

import {
  isSignInTarget,
  SIGN_IN_PATH,
  useAdminRouterProvider,
} from "./sign-in-navigation"

/** The `navigate` that ra-core's hooks get, for the test to call. */
let navigate: RouterNavigateFunction

/** What was on screen each time the retry queue was told of a sign-out. */
let leftOver: (string | null)[] = []

/** The retry queue's part that the provider calls. */
const expiry = {
  leave: () => {
    leftOver.push(screen.getByRole("button").textContent)
  },
}

/**
 * Hands ra-core's `navigate` to the test, from inside the nested routes,
 * where ra-core calls it.
 */
function Page({ children }: { readonly children: ReactNode }) {
  const current = useNavigate()
  return (
    <button
      type="button"
      ref={() => {
        navigate = current
      }}
    >
      {children}
    </button>
  )
}

/** A page that blocks every navigation it is asked about. */
function BlockingPage() {
  useBlocker(true)
  return <Page>blocking page</Page>
}

/**
 * Mounts the provider as `AdminApp` does, in the data route's element, over
 * three pages in nested routes as ra-core has them.
 *
 * @param entry - the initial path.
 * @param lazyPage - the page at `/admin/lazy`.
 * @returns the memory router.
 */
function mount(entry: string, lazyPage: ReactNode = null) {
  function Root() {
    return (
      <RouterProviderContext.Provider value={useAdminRouterProvider(expiry)}>
        <Suspense fallback="loading">
          <Routes>
            <Route path="/login" element={<Page>sign-in page</Page>} />
            <Route path="/open" element={<Page>open page</Page>} />
            <Route path="/blocking" element={<BlockingPage />} />
            <Route path="/lazy" element={lazyPage} />
          </Routes>
        </Suspense>
      </RouterProviderContext.Provider>
    )
  }
  const router = createMemoryRouter(adminRoutes(<Root />), {
    initialEntries: [entry],
  })
  render(<RouterProvider router={router} />)
  return router
}

describe("isSignInTarget", () => {
  it.each([
    "/admin/login",
    "/admin/login?from=x",
    "/admin/login#top",
    { pathname: "/admin/login" },
    { pathname: "/admin/login", search: "?from=x" },
  ])("is true for %j", (to) => {
    expect(isSignInTarget(to)).toBe(true)
  })

  it.each([
    -1,
    0,
    "",
    "login",
    "/login",
    "/admin",
    "/admin/",
    "/admin/logins",
    "/admin/login/more",
    "/admin/labels?next=/admin/login",
    {},
    { pathname: "/admin/labels" },
    { search: "/admin/login" },
  ])("is false for %j", (to) => {
    expect(isSignInTarget(to)).toBe(false)
  })

  it("reads a path the same way as a string and as a location", () => {
    fc.assert(
      fc.property(
        fc.oneof(fc.constant(SIGN_IN_PATH), fc.webPath()),
        fc.webQueryParameters(),
        (pathname, query) => {
          const expected = pathname === SIGN_IN_PATH
          expect(isSignInTarget({ pathname })).toBe(expected)
          expect(isSignInTarget(`${pathname}?${query}`)).toBe(expected)
        }
      )
    )
  })
})

beforeEach(() => {
  leftOver = []
})

describe("useAdminRouterProvider", () => {
  it("has the sign-in page on screen when the call returns, with its state", async () => {
    const router = mount("/admin/open")
    // ra-core calls it from a timer, outside React's `act`.
    let shown: string | null = null
    await act(async () => {
      navigate({ pathname: SIGN_IN_PATH }, { state: { nextPathname: "/x" } })
      shown = screen.getByRole("button").textContent
    })
    expect(shown).toBe("sign-in page")
    expect(router.state.location).toMatchObject({
      pathname: SIGN_IN_PATH,
      state: { nextPathname: "/x" },
    })
  })

  it("tells the retry queue of a sign-out once the old page is gone, and of nothing else", async () => {
    mount("/admin/login")
    await act(async () => {
      navigate("/admin/open")
    })
    expect(leftOver).toEqual([])
    await act(async () => {
      navigate(SIGN_IN_PATH)
    })
    expect(leftOver).toEqual(["sign-in page"])
    await act(async () => {
      navigate(-1)
    })
    expect(screen.getByRole("button")).toHaveTextContent("open page")
    expect(leftOver).toEqual(["sign-in page"])
  })

  it("keeps the old page on screen while the next one loads", async () => {
    let load: () => void = () => undefined
    const Lazy = lazy(
      () =>
        new Promise<{ default: () => ReactNode }>((resolve) => {
          load = () => {
            resolve({ default: () => <Page>lazy page</Page> })
          }
        })
    )
    const router = mount("/admin/open", <Lazy />)
    await act(async () => {
      navigate("/admin/lazy")
    })
    expect(router.state.location.pathname).toBe("/admin/lazy")
    expect(screen.getByRole("button")).toHaveTextContent("open page")
    expect(screen.queryByText("loading")).not.toBeInTheDocument()

    await act(async () => {
      load()
    })
    expect(screen.getByRole("button")).toHaveTextContent("lazy page")
  })

  it("lets a blocker stop every navigation but ra-core's to the sign-in page", async () => {
    const router = mount("/admin/blocking")
    await act(async () => {
      navigate("/admin/open")
    })
    expect(router.state.location.pathname).toBe("/admin/blocking")
    expect(screen.getByRole("button")).toHaveTextContent("blocking page")

    await act(async () => {
      navigate(SIGN_IN_PATH)
    })
    expect(router.state.location.pathname).toBe(SIGN_IN_PATH)
    expect(screen.getByRole("button")).toHaveTextContent("sign-in page")
  })

  it("lets a blocker stop a step back to the sign-in page", async () => {
    const router = mount(SIGN_IN_PATH)
    await act(async () => {
      navigate("/admin/blocking")
    })
    await act(async () => {
      navigate(-1)
    })
    expect(router.state.location.pathname).toBe("/admin/blocking")
    expect(screen.getByRole("button")).toHaveTextContent("blocking page")
  })
})
