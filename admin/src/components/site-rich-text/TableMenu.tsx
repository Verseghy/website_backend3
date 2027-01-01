/**
 * The toolbar's table menu (editor.md §4.5, "table"): insert a table, add
 * and delete rows and columns, merge and split cells, header cells, the cell
 * fill, the border presets, the vertical alignment, the wrap toggle and the
 * table's delete.
 *
 * The kit's toolbar has no table menu; this one is backend3's. Each item is
 * enabled only where its command can run (`editor.can()`), so a menu opened
 * outside a table offers only the insert. While cells are selected, the insert
 * is off, because it would delete their text; with a cursor in a cell, it puts
 * the table there. With every row selected, or every column, the item that
 * deletes them is off, and the table's own delete is there for it
 * (`site-table.ts`). The cell commands that TipTap lacks are
 * `table-commands.ts`.
 */
import type { Editor } from "@tiptap/core"
import { Table } from "lucide-react"

import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu"
import { useT, type MessageKey } from "@/i18n/keys"

import {
  cellsHave,
  selectedCells,
  setCellBorders,
  setCellsAttribute,
  toggleCellAttribute,
} from "./table-commands"
import { ToolbarButton } from "./toolbar-button"
import { CELL_FILLS } from "./toolbar-values"

/**
 * A new table: three rows of three cells, the first a header row, as the
 * E1 golden file `command-table-insert` stores it.
 */
export const NEW_TABLE = { rows: 3, cols: 3, withHeaderRow: true } as const

/** The props of {@link TableMenu}. */
export interface TableMenuProps {
  /** The editor. */
  readonly editor: Editor
  /** Whether the menu is closed to the editor. */
  readonly disabled: boolean
}

/** One plain item of the menu. */
interface TableItem {
  readonly label: MessageKey
  /** Whether it can run at the selection. */
  readonly enabled: boolean
  readonly run: () => void
}

/**
 * What the open menu holds. It is a component of its own so that its commands
 * are asked only while somebody sees the answers: the toolbar renders at every
 * key press and at every move of the cursor.
 *
 * @param props - `editor`: the editor; `inTable`: whether the selection is in
 *   a table.
 * @returns the menu's groups.
 */
function TableMenuItems({
  editor,
  inTable,
}: {
  readonly editor: Editor
  readonly inTable: boolean
}) {
  const t = useT()
  const item = ({ label, enabled, run }: TableItem) => (
    <DropdownMenuItem key={label} disabled={!enabled} onClick={run}>
      {t(label)}
    </DropdownMenuItem>
  )
  const fill = (() => {
    const cells = selectedCells(editor.state)
    const first: unknown = cells[0]?.node.attrs.backgroundColor
    return typeof first === "string" &&
      cells.every((cell) => cell.node.attrs.backgroundColor === first)
      ? first
      : ""
  })()
  return (
    <>
      <DropdownMenuGroup>
        <DropdownMenuLabel>{t("editor.toolbar.table")}</DropdownMenuLabel>
        {item({
          label: "editor.table.insert",
          enabled: editor.can().insertTable(NEW_TABLE),
          run: () => editor.chain().focus().insertTable(NEW_TABLE).run(),
        })}
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
      <DropdownMenuGroup>
        {[
          {
            label: "editor.table.row_before",
            enabled: editor.can().addRowBefore(),
            run: () => editor.chain().focus().addRowBefore().run(),
          },
          {
            label: "editor.table.row_after",
            enabled: editor.can().addRowAfter(),
            run: () => editor.chain().focus().addRowAfter().run(),
          },
          {
            label: "editor.table.row_delete",
            enabled: editor.can().deleteRow(),
            run: () => editor.chain().focus().deleteRow().run(),
          },
          {
            label: "editor.table.column_before",
            enabled: editor.can().addColumnBefore(),
            run: () => editor.chain().focus().addColumnBefore().run(),
          },
          {
            label: "editor.table.column_after",
            enabled: editor.can().addColumnAfter(),
            run: () => editor.chain().focus().addColumnAfter().run(),
          },
          {
            label: "editor.table.column_delete",
            enabled: editor.can().deleteColumn(),
            run: () => editor.chain().focus().deleteColumn().run(),
          },
        ].map((entry) => item(entry as TableItem))}
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
      <DropdownMenuGroup>
        {[
          {
            label: "editor.table.merge",
            enabled: editor.can().mergeCells(),
            run: () => editor.chain().focus().mergeCells().run(),
          },
          {
            label: "editor.table.split",
            enabled: editor.can().splitCell(),
            run: () => editor.chain().focus().splitCell().run(),
          },
          {
            label: "editor.table.header",
            enabled: editor.can().toggleHeaderCell(),
            run: () => editor.chain().focus().toggleHeaderCell().run(),
          },
        ].map((entry) => item(entry as TableItem))}
        <DropdownMenuSub>
          <DropdownMenuSubTrigger disabled={!inTable}>
            {t("editor.table.fill")}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuRadioGroup
              value={fill}
              onValueChange={(value: unknown) => {
                if (typeof value === "string") {
                  setCellsAttribute(
                    editor,
                    "backgroundColor",
                    value === "" ? null : value
                  )
                }
              }}
            >
              {[
                { value: "", label: "editor.palette.none_fill" as const },
                ...CELL_FILLS,
              ].map(({ value, label }) => (
                <DropdownMenuRadioItem key={value} value={value}>
                  <span
                    aria-hidden
                    data-swatch={value}
                    className="size-4 shrink-0 rounded-sm border border-foreground/20"
                    style={value === "" ? undefined : { background: value }}
                  />
                  {t(label)}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
      <DropdownMenuGroup>
        {(
          [
            ["editor.table.borders_all", "all"],
            ["editor.table.borders_outer", "outer"],
            ["editor.table.borders_none", "none"],
          ] as const
        ).map(([label, preset]) =>
          item({
            label,
            enabled: inTable,
            run: () => setCellBorders(editor, preset),
          })
        )}
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
      <DropdownMenuGroup>
        {(
          [
            ["editor.table.valign_top", "top"],
            ["editor.table.valign_middle", "middle"],
            ["editor.table.valign_bottom", "bottom"],
          ] as const
        ).map(([label, value]) =>
          item({
            label,
            enabled: inTable,
            run: () =>
              setCellsAttribute(
                editor,
                "verticalAlign",
                // A second press of the cells' own alignment takes it away.
                cellsHave(editor.state, "verticalAlign", value) ? null : value
              ),
          })
        )}
        {item({
          label: "editor.table.wrap",
          enabled: inTable,
          run: () => toggleCellAttribute(editor, "whiteSpace", "nowrap"),
        })}
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
      <DropdownMenuGroup>
        <DropdownMenuItem
          variant="destructive"
          disabled={!editor.can().deleteTable()}
          onClick={() => editor.chain().focus().deleteTable().run()}
        >
          {t("editor.table.delete")}
        </DropdownMenuItem>
      </DropdownMenuGroup>
    </>
  )
}

/**
 * The menu and its toolbar button.
 *
 * @param props - see {@link TableMenuProps}.
 * @returns the menu.
 */
export function TableMenu({ editor, disabled }: TableMenuProps) {
  const t = useT()
  const inTable = selectedCells(editor.state).length > 0
  return (
    <DropdownMenu>
      <ToolbarButton
        label={t("editor.toolbar.table")}
        pressed={inTable}
        disabled={disabled}
        menuTrigger={<DropdownMenuTrigger />}
      >
        <Table />
      </ToolbarButton>
      <DropdownMenuContent align="start" className="w-64">
        <TableMenuItems editor={editor} inTable={inTable} />
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
