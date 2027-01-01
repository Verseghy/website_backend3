/**
 * The marker and the start of the selected list (editor.md §4.5:
 * "bullet and numbered lists with type and start").
 *
 * The kit's toolbar has no list options; this popover is backend3's. A
 * numbered list takes the markers of `ol[type]` and a start of 0 to 9999
 * (`ol[start]`), a bulleted list the markers of `ul` `list-style-type`; the
 * defaults (`1`, `disc`, start 1) store no attribute. Each change applies at
 * once to every list of that kind in the selection, and to the innermost one
 * around its start.
 */
import type { ChainedCommands, Editor } from "@tiptap/core"
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import { NodeSelection } from "@tiptap/pm/state"
import { ListChecks } from "lucide-react"
import { useId, useState } from "react"

import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import { useT } from "@/i18n/keys"

import { ToolbarButton } from "./toolbar-button"
import {
  BULLET_MARKERS,
  MAX_LIST_START,
  ORDERED_MARKERS,
} from "./toolbar-values"

/** The node names of the two lists. */
const ORDERED = "orderedList"
const BULLET = "bulletList"

/** Whether a node is one of the two lists. */
const isList = (node: ProseMirrorNode): boolean =>
  node.type.name === ORDERED || node.type.name === BULLET

/**
 * The list whose options are shown: the innermost one around the start of the
 * selection, otherwise the first one in it. So the options are open with the
 * list, or everything, selected, and from a text before the list into it.
 *
 * @param editor - the editor.
 * @returns the list, or `null` when the selection is in none and holds none.
 */
function selectedList(editor: Editor): ProseMirrorNode | null {
  const { doc, selection } = editor.state
  const { $from, ranges } = selection
  for (let depth = $from.depth; depth > 0; depth -= 1) {
    if (isList($from.node(depth))) {
      return $from.node(depth)
    }
  }
  let first = null as ProseMirrorNode | null
  // Selected cells have a range each, and that of the cell in which the drag
  // ended is the first.
  const inOrder = [...ranges].sort((a, b) => a.$from.pos - b.$from.pos)
  for (const range of inOrder) {
    doc.nodesBetween(range.$from.pos, range.$to.pos, (node) => {
      if (first === null && isList(node)) {
        first = node
      }
      return first === null
    })
  }
  return first
}

/**
 * Reads a typed start: an integer from 0 to {@link MAX_LIST_START}.
 *
 * @param text - the input's text.
 * @returns the start, or `null` for any other text.
 */
export function readListStart(text: string): number | null {
  const trimmed = text.trim()
  if (!/^\d{1,4}$/.test(trimmed)) {
    return null
  }
  const value = Number(trimmed)
  return value <= MAX_LIST_START ? value : null
}

/** The props of {@link ListOptions}. */
export interface ListOptionsProps {
  /** The editor. */
  readonly editor: Editor
  /** Whether the button is closed to the editor. */
  readonly disabled: boolean
}

/** The options of one list, mounted anew at each opening. */
function ListForm({
  editor,
  name,
  attrs,
}: {
  readonly editor: Editor
  readonly name: string
  readonly attrs: Record<string, unknown>
}) {
  const t = useT()
  const groupId = useId()
  const startId = useId()
  const ordered = name === ORDERED
  const markers = ordered ? ORDERED_MARKERS : BULLET_MARKERS
  const attribute = ordered ? "type" : "listStyleType"
  const marker = typeof attrs[attribute] === "string" ? attrs[attribute] : ""
  const [start, setStart] = useState(
    typeof attrs.start === "number" ? String(attrs.start) : "1"
  )
  const change = (chain: ChainedCommands, values: Record<string, unknown>) => {
    const { selection } = editor.state
    chain.updateAttributes(name, values)
    // The change replaces a list that is selected as a whole, and the cursor
    // would go into its first item. The next change, such as the second digit
    // of a start, would then miss the lists inside it.
    if (selection instanceof NodeSelection) {
      chain.setNodeSelection(selection.from)
    }
    chain.run()
  }
  return (
    <div className="grid gap-3">
      <fieldset className="grid gap-1.5">
        <legend className="mb-1 text-sm font-medium">
          {t("editor.toolbar.list_style")}
        </legend>
        {markers.map(({ value, label }) => (
          <label key={value} className="flex items-center gap-2 text-sm">
            <input
              type="radio"
              name={groupId}
              value={value}
              checked={marker === value}
              onChange={() =>
                change(editor.chain().focus(), {
                  [attribute]: value === "" ? null : value,
                })
              }
            />
            {t(label)}
          </label>
        ))}
      </fieldset>
      {ordered ? (
        <div className="grid gap-1.5">
          <Label htmlFor={startId}>{t("editor.toolbar.list_start")}</Label>
          <Input
            id={startId}
            inputMode="numeric"
            value={start}
            aria-invalid={readListStart(start) === null}
            onChange={(event) => {
              setStart(event.target.value)
              const value = readListStart(event.target.value)
              if (value !== null) {
                // Not focused: the editor would take the focus from the
                // input while the number is typed.
                change(editor.chain(), { start: value })
              }
            }}
          />
        </div>
      ) : null}
    </div>
  )
}

/**
 * The list options button with its popover, closed without a list.
 *
 * @param props - see {@link ListOptionsProps}.
 * @returns the button.
 */
export function ListOptions({ editor, disabled }: ListOptionsProps) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const list = selectedList(editor)
  return (
    <Popover open={open && list !== null} onOpenChange={setOpen}>
      <ToolbarButton
        label={t("editor.toolbar.list_style")}
        disabled={disabled || list === null}
        menuTrigger={<PopoverTrigger />}
      >
        <ListChecks />
      </ToolbarButton>
      <PopoverContent align="start" aria-label={t("editor.toolbar.list_style")}>
        {list === null ? null : (
          <ListForm
            key={list.type.name}
            editor={editor}
            name={list.type.name}
            attrs={list.attrs}
          />
        )}
      </PopoverContent>
    </Popover>
  )
}
