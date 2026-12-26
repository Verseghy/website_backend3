/**
 * What a page may have open when the session ends, but for a dialog: the three
 * components of `src/components/ui/` that Base UI closes when the focus leaves
 * them or a press lands beside them. The tests of the in-place sign-in
 * (`src/auth/SessionExpiryDialog.test.tsx` and its browser test) open each and
 * expect it open after the sign-in.
 */
import { screen, waitFor } from "@testing-library/react"
import { expect } from "vitest"

import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu"
import { Input } from "@/components/ui/input"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
} from "@/components/ui/select"

/** The text of the button that opens each of {@link PAGE_POPUPS}. */
export const POPUP_BUTTON = "Szerző"

/** The label of the input in the popover, the one popup that takes a text. */
export const POPUP_INPUT = "Keresés"

/** Each kind of popup, closed, under what a test's title calls it. */
export const PAGE_POPUPS = {
  popover: (
    <Popover>
      <PopoverTrigger>{POPUP_BUTTON}</PopoverTrigger>
      <PopoverContent>
        <Input aria-label={POPUP_INPUT} />
      </PopoverContent>
    </Popover>
  ),
  menu: (
    <DropdownMenu>
      <DropdownMenuTrigger>{POPUP_BUTTON}</DropdownMenuTrigger>
      <DropdownMenuContent>
        <DropdownMenuItem>Próba Szerző</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  ),
  select: (
    <Select>
      <SelectTrigger>{POPUP_BUTTON}</SelectTrigger>
      <SelectContent>
        <SelectItem value="proba">Próba Szerző</SelectItem>
      </SelectContent>
    </Select>
  ),
} as const

/** An open popup of {@link PAGE_POPUPS}. */
export interface OpenPagePopup {
  /** The button that opened it, whose `aria-expanded` tells that it is open. */
  readonly button: HTMLElement
  /** The popup itself, which holds the focus. */
  readonly content: HTMLElement
}

/**
 * Opens the one popup of {@link PAGE_POPUPS} that is mounted, and waits until
 * Base UI has moved the focus into it, which it does in an animation frame:
 * before that, a key would go to the button, and only a popup that holds the
 * focus closes when a press takes the focus away.
 *
 * @param click - clicks the button that it gets; user-event's or the
 *   browser's.
 * @returns the popup and its button.
 */
export async function openPagePopup(
  click: (button: HTMLElement) => Promise<void>
): Promise<OpenPagePopup> {
  // A select's button is a `combobox`, so the role does not find all three.
  const button = screen.getByText(POPUP_BUTTON)
  await click(button)
  const content = await waitFor(() => {
    const focused = document.activeElement?.closest<HTMLElement>(
      '[data-slot$="-content"]'
    )
    if (!focused) {
      throw new Error("The focus is not in the popup yet.")
    }
    return focused
  })
  expect(button).toHaveAttribute("aria-expanded", "true")
  return { button, content }
}
