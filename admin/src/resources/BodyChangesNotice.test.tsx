/**
 * The notice of a save whose body the server changed (editor.md §7.7): one
 * for each save, with the record's name, the phrases and the number of the
 * others, as text; it stays until it is closed, in the region that a screen
 * reader reads out. `posts/PostForm.test.tsx` shows it from a real save.
 */
import { act, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { CoreAdminContext, ResourceDefinitionContextProvider } from "ra-core"
import { toast } from "sonner"
import { afterEach, describe, expect, it, vi } from "vitest"

import { Notification } from "@/components/admin/notification"
import {
  reportBodyChanges,
  type BodyChange,
} from "@/data-provider/body-changes"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { renderHungarian } from "@/test/render"

import { BodyChangesNotices } from "./BodyChangesNotice"

const T = hu.editor.changed

afterEach(() => {
  vi.useRealTimers()
  toast.dismiss()
})

/** Shows the part of the layout that the notices need. */
function mountNotices() {
  return renderHungarian(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <ResourceDefinitionContextProvider
        definitions={{
          posts: { name: "posts", recordRepresentation: "title" },
        }}
      >
        <BodyChangesNotices />
        <Notification />
      </ResourceDefinitionContextProvider>
    </CoreAdminContext>
  )
}

/** Reports a save of the post `title`. */
function report(title: string, changes: readonly BodyChange[]): void {
  act(() => {
    reportBodyChanges({
      resource: "posts",
      record: {
        id: 7,
        version: "2026-12-20T10:00:00.000001Z",
        title,
      } as never,
      changes,
    })
  })
}

/** The notice of the post `title`, once it shows. */
async function noticeOf(title: string): Promise<HTMLElement> {
  const text = await screen.findByText(T.title.replace("%{name}", title))
  const notice = text.closest<HTMLElement>("[data-sonner-toast]")
  expect(notice).not.toBeNull()
  return notice!
}

/** The lines of a notice's list. */
const lines = (notice: HTMLElement) =>
  within(notice)
    .getAllByRole("listitem")
    .map(({ textContent }) => textContent)

describe("BodyChangesNotices", () => {
  it("names the record, what was changed and what to do", async () => {
    mountNotices()
    report("Őszi koncert", [
      { rule: "style_rejected", count: 2 },
      { rule: "element_removed", count: 1 },
    ])
    const notice = await noticeOf("Őszi koncert")
    expect(lines(notice)).toEqual([
      T.rules.element_removed.replace("%{count}", "1"),
      T.rules.style_rejected.replace("%{count}", "2"),
    ])
    expect(notice).toHaveTextContent(T.check)
    // Read out when it comes, without taking the focus.
    expect(notice.closest("[aria-live]")).toHaveAttribute("aria-live", "polite")
    expect(document.body).toHaveFocus()
  })

  it("names a few changes and the number of the others", async () => {
    mountNotices()
    report("Hír", [
      { rule: "comment_removed", count: 1 },
      { rule: "style_rejected", count: 1 },
      { rule: "attribute_not_allowed", count: 1 },
      { rule: "element_unwrapped", count: 1 },
      { rule: "nested_font_size_removed", count: 4 },
      { rule: "a_new_rule", count: 3 },
    ])
    const named = lines(await noticeOf("Hír"))
    expect(named).toHaveLength(5)
    expect(named.at(-1)).toBe(T.others.replace("%{count}", "7"))
  })

  it("counts the changes of a newer server that it cannot name", async () => {
    mountNotices()
    report("Hír", [{ rule: "a_new_rule", count: 3 }])
    expect(lines(await noticeOf("Hír"))).toEqual([
      T.unnamed.replace("%{count}", "3"),
    ])
  })

  it("tells the light changes too: the same rule counts a new value and a new spelling", async () => {
    mountNotices()
    report("Hír", [
      { rule: "default_value_omitted", count: 1 },
      { rule: "value_canonicalised", count: 3 },
    ])
    expect(lines(await noticeOf("Hír"))).toEqual([
      T.rules.value_canonicalised.replace("%{count}", "3"),
      T.rules.default_value_omitted.replace("%{count}", "1"),
    ])
  })

  it("tells a change that no rule counted, without a list", async () => {
    mountNotices()
    report("Hír", [])
    const notice = await noticeOf("Hír")
    expect(within(notice).queryByRole("list")).toBeNull()
    expect(notice).toHaveTextContent(T.check)
  })

  it("shows the record's name as text, never as markup", async () => {
    mountNotices()
    const title = '<img src="x" alt="y"> & <b>hír</b>'
    report(title, [{ rule: "comment_removed", count: 1 }])
    const notice = await noticeOf(title)
    expect(notice.querySelector("img, b")).toBeNull()
  })

  it("keeps the notice of each save until it is closed", async () => {
    mountNotices()
    vi.useFakeTimers({ shouldAdvanceTime: true })
    report("Első", [{ rule: "comment_removed", count: 1 }])
    report("Második", [{ rule: "style_rejected", count: 1 }])
    const first = await noticeOf("Első")
    const second = await noticeOf("Második")
    await act(() => vi.advanceTimersByTimeAsync(600_000))
    expect(first).toBeInTheDocument()
    expect(second).toBeInTheDocument()
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime })
    // With the keyboard: jsdom has no pointer capture, which sonner uses.
    const close = within(second).getByRole("button", {
      name: hu.ra.action.close,
    })
    act(() => close.focus())
    await user.keyboard("{Enter}")
    await waitFor(() => expect(second).not.toBeInTheDocument())
    expect(first).toBeInTheDocument()
  })

  it("ends with the layout", async () => {
    const { unmount } = mountNotices()
    unmount()
    report("Hír", [{ rule: "comment_removed", count: 1 }])
    mountNotices()
    report("Másik", [{ rule: "comment_removed", count: 1 }])
    await noticeOf("Másik")
    expect(screen.queryByText(T.title.replace("%{name}", "Hír"))).toBeNull()
  })
})
