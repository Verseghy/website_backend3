/**
 * The values that the body editor's toolbar offers (editor.md §4.5): the
 * colour palettes as literal hex values, the font size presets in `em`
 * (research: DECISIONS 15c), the list markers and the one table border.
 *
 * Every value is one that the server stores unchanged (content-v1, editor.md
 * §3.3): lower-case `#rrggbb` colours, `em` sizes from 0.5 to 3, `ol[type]`
 * of `a A i I`, `ul` `list-style-type` of `circle square`, and the border
 * side `1px solid #000000`. `toolbar-values.test.ts` checks each against the
 * policy, so a palette never offers what a save would lose. Each value has
 * the `hu.ts` key of its name; a swatch shows its colour, and the name is
 * what a screen reader reads.
 */
import type { MessageKey } from "@/i18n/keys"

/** One entry of a menu: the stored value and the key of its name. */
export interface ToolbarValue {
  /** The value as stored. */
  readonly value: string
  /** The `hu.ts` key of its name. */
  readonly label: MessageKey
}

/** The text colours (`span` `color`, opaque only). */
export const TEXT_COLOURS: readonly ToolbarValue[] = [
  { value: "#000000", label: "editor.palette.black" },
  { value: "#595959", label: "editor.palette.dark_grey" },
  { value: "#808080", label: "editor.palette.grey" },
  { value: "#c00000", label: "editor.palette.red" },
  { value: "#ed7d31", label: "editor.palette.orange" },
  { value: "#00b050", label: "editor.palette.green" },
  { value: "#00b0f0", label: "editor.palette.light_blue" },
  { value: "#0070c0", label: "editor.palette.blue" },
  { value: "#7030a0", label: "editor.palette.purple" },
]

/** The highlights (`span` `background-color`). */
export const HIGHLIGHTS: readonly ToolbarValue[] = [
  { value: "#ffff00", label: "editor.palette.yellow" },
  { value: "#d9d9d9", label: "editor.palette.light_grey" },
  { value: "#fff2cc", label: "editor.palette.pale_yellow" },
  { value: "#e2efda", label: "editor.palette.pale_green" },
  { value: "#ddebf7", label: "editor.palette.pale_blue" },
  { value: "#fce4d6", label: "editor.palette.pale_red" },
]

/** The cell fills (`td`, `th` `background-color`). */
export const CELL_FILLS: readonly ToolbarValue[] = [
  { value: "#d9d9d9", label: "editor.palette.light_grey" },
  { value: "#fff2cc", label: "editor.palette.pale_yellow" },
  { value: "#e2efda", label: "editor.palette.pale_green" },
  { value: "#ddebf7", label: "editor.palette.pale_blue" },
  { value: "#fce4d6", label: "editor.palette.pale_red" },
]

/**
 * The font sizes (`span` `font-size`, 15c). „Normál”, 1 em, is the size
 * without a declaration: a run never carries two sizes, so removing the size
 * gives 1 em, and the body keeps no `font-size: 1em` span.
 */
export const FONT_SIZES: readonly (ToolbarValue & { readonly em: number })[] = [
  { value: "0.85em", em: 0.85, label: "editor.size.small" },
  { value: "", em: 1, label: "editor.size.normal" },
  { value: "1.25em", em: 1.25, label: "editor.size.large" },
  { value: "1.5em", em: 1.5, label: "editor.size.larger" },
  { value: "2em", em: 2, label: "editor.size.largest" },
]

/** The markers of a numbered list: its `type`, `""` for the default `1`. */
export const ORDERED_MARKERS: readonly ToolbarValue[] = [
  { value: "", label: "editor.list.decimal" },
  { value: "a", label: "editor.list.lower_alpha" },
  { value: "A", label: "editor.list.upper_alpha" },
  { value: "i", label: "editor.list.lower_roman" },
  { value: "I", label: "editor.list.upper_roman" },
]

/**
 * The markers of a bulleted list: its `list-style-type`, `""` for the
 * default `disc`.
 */
export const BULLET_MARKERS: readonly ToolbarValue[] = [
  { value: "", label: "editor.list.disc" },
  { value: "circle", label: "editor.list.circle" },
  { value: "square", label: "editor.list.square" },
]

/** The one border of the table presets (editor.md §4.5). */
export const CELL_BORDER = "1px solid #000000"

/** A side without a border in the table presets. */
export const NO_BORDER = "none"

/** The highest start of a numbered list that the server keeps (`ol[start]`). */
export const MAX_LIST_START = 9999
