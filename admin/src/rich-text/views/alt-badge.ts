/**
 * How the body editor reaches the red „Alt szöveg hiányzik” badge of an image
 * (`SiteImageView.tsx`) after it refused a save (`requireImageAlt`, editor.md
 * §4.5): the badge is the button that opens the image's alt dialog, so the
 * focus on it is one key away from writing the text.
 *
 * A module of its own, so that the input does not import the node view, and
 * both name the badge with one constant.
 */
import type { Editor } from "@tiptap/core"

/** The attribute of the badge's button. */
export const ALT_BADGE_ATTRIBUTE = "data-vfg-alt-missing"

/**
 * Moves the focus to the badge of one image, which also scrolls it into
 * view. The selection of the text stays as it is: selecting the image would
 * let the next key typed into the text replace it.
 *
 * @param editor - the editor, shown on the page.
 * @param pos - the position of the image's node.
 * @returns whether the image has a badge; without one the focus stays.
 */
export function focusAltBadge(editor: Editor, pos: number): boolean {
  const image = editor.view.nodeDOM(pos)
  const badge =
    image instanceof Element
      ? image.querySelector<HTMLElement>(`[${ALT_BADGE_ATTRIBUTE}]`)
      : null
  badge?.focus()
  return badge !== null
}
