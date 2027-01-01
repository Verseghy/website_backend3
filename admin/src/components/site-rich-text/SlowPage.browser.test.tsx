/**
 * Typing in the body editor of a form that takes long to render, with the
 * scheduling of real browsers (editor.md §4.5, "As built"). While somebody
 * types, a timer sends the form what waits, and the form renders and hands it
 * back. React runs the effects of such a render only when the page is free
 * again, so with a long body or on a slow machine the next letter is there
 * before them, and by then the form has been sent that letter too. The editor
 * once took the older text of the render for a body from elsewhere and loaded
 * it: the cursor went to the end of the body, and the next letters with it.
 *
 * jsdom's tests run every effect with its render (`act`), so they can only
 * act out this order; `use-site-editor.test.tsx` does, for each kind of
 * change. Here the order is React's and the engine's own.
 */
import { render, screen, waitFor } from "@testing-library/react"
import type { TiptapEditorHTMLElement } from "@tiptap/core"
import { undoDepth } from "@tiptap/pm/history"
import { CoreAdminContext, Form, ResourceContextProvider } from "ra-core"
import { useLayoutEffect } from "react"
import { useWatch } from "react-hook-form"
import { expect, it, vi } from "vitest"
import { userEvent } from "vitest/browser"

import { SidebarProvider } from "@/components/ui/sidebar"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"

import { SiteRichTextInput } from "./SiteRichTextInput"
import { SEND_DELAY_MS } from "./use-site-editor"

/** How long the test may take, in ms: longer than Vitest's 15 seconds. */
const TIMEOUT = 60_000

/** A table of two rows, with a paragraph after it. */
const STORED =
  "<table><tr><th></th><th></th></tr><tr><td></td><td></td></tr></table><p>vége</p>"

/**
 * A part of the form whose render takes longer than the editor waits between
 * two sends, once, and in which the next letter then comes. The engine writes
 * it into the page, as it does for a key, and the editor finds it there once
 * the render has ended; a key itself would come at a moment of its own.
 *
 * @param props - `body`: a part of the body whose render it is; `letter`: the
 *   letter; `onSlow`: called when the render was slow.
 * @returns nothing to show.
 */
function SlowOnce({
  body,
  letter,
  onSlow,
}: {
  readonly body: string
  readonly letter: string
  readonly onSlow: () => void
}) {
  const content: unknown = useWatch({ name: "content" })
  const isIt = typeof content === "string" && content.includes(body)
  useLayoutEffect(() => {
    if (!isIt) {
      return
    }
    const end = performance.now() + SEND_DELAY_MS + 50
    while (performance.now() < end) {
      // The page is busy.
    }
    document.execCommand("insertText", false, letter)
    onSlow()
  }, [isIt, letter, onSlow])
  return null
}

it(
  "keeps the cursor and every letter when one comes while the form renders the last ones",
  async () => {
    const onSlow = vi.fn()
    render(
      <CoreAdminContext
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      >
        <SidebarProvider>
          <ResourceContextProvider value="posts">
            <Form record={{ id: 7 }} onSubmit={vi.fn()}>
              <SiteRichTextInput
                source="content"
                label="resources.posts.fields.content"
                publicPage="post"
                stored={STORED}
              />
              <SlowOnce body=">Na<" letter="p" onSlow={onSlow} />
            </Form>
          </ResourceContextProvider>
        </SidebarProvider>
      </CoreAdminContext>
    )
    const content = await screen.findByRole("textbox", {
      name: hu.resources.posts.fields.content,
    })
    await waitFor(() => {
      expect(content.querySelectorAll("tr")).toHaveLength(2)
    })
    const { editor } = content as TiptapEditorHTMLElement
    await userEvent.click(content.querySelector("th")!)
    await waitFor(() => {
      expect(document.activeElement).toBe(content)
    })
    // Not left to the click: the editor reads its place some time after it, and
    // a key may come first. This is the text of the first cell.
    editor!.commands.setTextSelection(4)

    // The form gets the first letter at once and the second from the timer,
    // whose renders are the ones that leave their effects for later. Both in
    // one go, or a slow machine would take so long to render the first that
    // the second need not wait.
    editor!.commands.insertContent("N")
    editor!.commands.insertContent("a")
    await waitFor(() => {
      expect(onSlow).toHaveBeenCalled()
    })
    await userEvent.keyboard("{Tab}Ora")

    expect(
      [...content.querySelectorAll("tr")].map((row) =>
        [...row.cells].map((cell) => cell.textContent)
      )
    ).toEqual([
      ["Nap", "Ora"],
      ["", ""],
    ])
    expect(content.lastElementChild?.textContent).toBe("vége")
    expect(editor!.state.selection.$from.parent.textContent).toBe("Ora")
    expect(undoDepth(editor!.state)).toBeGreaterThan(0)
  },
  TIMEOUT
)
