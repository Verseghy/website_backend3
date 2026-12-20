/**
 * A toolbar menu that picks one value: the text colour, the highlight, the
 * font size, the list marker and the cell fill (editor.md §4.5).
 *
 * The kit's toolbar has no such menu (its colour picker is a free colour
 * input, which would let an editor store any colour); this one offers only
 * the values of `toolbar-values.ts`, as radio items that say which value the
 * cursor has, with a swatch for a colour.
 */
import type { ReactElement } from "react"

import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu"
import { useT } from "@/i18n/keys"

import { ToolbarButton } from "./toolbar-button"
import type { ToolbarValue } from "./toolbar-values"

/** The props of {@link ValueMenu}. */
export interface ValueMenuProps {
  /** The translated name of the menu: its button's name and heading. */
  readonly label: string
  /** The icon of its button. */
  readonly icon: ReactElement
  /** The values offered, in their order; `""` takes the value away. */
  readonly values: readonly ToolbarValue[]
  /** The value at the cursor, `""` for none. */
  readonly current: string
  /** Applies a value; `""` takes it away. */
  readonly onSelect: (value: string) => void
  /** Whether the menu is closed to the editor. */
  readonly disabled: boolean
  /** Whether each value is a colour, shown as a swatch beside its name. */
  readonly swatches?: boolean
}

/**
 * The menu and its toolbar button.
 *
 * @param props - see {@link ValueMenuProps}.
 * @returns the menu.
 */
export function ValueMenu({
  label,
  icon,
  values,
  current,
  onSelect,
  disabled,
  swatches = false,
}: ValueMenuProps) {
  const t = useT()
  return (
    <DropdownMenu>
      <ToolbarButton
        label={label}
        disabled={disabled}
        menuTrigger={<DropdownMenuTrigger />}
      >
        {icon}
      </ToolbarButton>
      <DropdownMenuContent align="start" className="w-56">
        <DropdownMenuGroup>
          <DropdownMenuLabel>{label}</DropdownMenuLabel>
          <DropdownMenuRadioGroup
            value={current}
            onValueChange={(value: unknown) => {
              if (typeof value === "string") {
                onSelect(value)
              }
            }}
          >
            {values.map(({ value, label: name }) => (
              <DropdownMenuRadioItem key={`${value}-${name}`} value={value}>
                {swatches ? (
                  <span
                    aria-hidden
                    data-swatch={value}
                    className="size-4 shrink-0 rounded-sm border border-foreground/20"
                    // A swatch shows the colour it applies; "" shows none.
                    style={value === "" ? undefined : { background: value }}
                  />
                ) : null}
                {t(name)}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
