/**
 * One button of the body editor's toolbar, forked from shadcn-admin-kit's
 * `rich-text-input/minimal-tiptap/components/toolbar-button.tsx` (v2.0.0,
 * MIT; see `LICENSE` here and `LOCAL_CHANGES.md`).
 *
 * The kit's button is the shadcn `Toggle`, which the admin does not have;
 * this one is the admin's `Button` (`ghost`, small icon size) with
 * `aria-pressed` for a toggle, which is what a screen reader needs of one.
 * The tooltip is the kit's, and the button's name is its Hungarian label
 * (ADR 0021): the tooltip shows the same text, so the name never differs
 * from what is seen. A button that opens a menu or a popover passes the
 * menu's trigger, which renders the tooltip's trigger, which renders the
 * button, as the kit's `columns-button.tsx` nests them.
 */
import { cloneElement, type ComponentProps, type ReactElement } from "react"

import { Button } from "@/components/ui/button"
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip"
import { cn } from "@/lib/utils"

/** The props of {@link ToolbarButton}. */
export interface ToolbarButtonProps extends Omit<
  ComponentProps<typeof Button>,
  "aria-label" | "children" | "render"
> {
  /** The translated label: the button's name and its tooltip. */
  readonly label: string
  /** The icon. */
  readonly children: ReactElement
  /**
   * For a toggle, whether it is on at the cursor (`aria-pressed`); left out
   * for a button that does something once or opens a menu.
   */
  readonly pressed?: boolean
  /**
   * The trigger of the menu or popover that the button opens, such as
   * `<DropdownMenuTrigger />`, without children; left out for a plain
   * button.
   */
  readonly menuTrigger?: ReactElement<{ render?: ReactElement }>
}

/**
 * A toolbar button with its tooltip.
 *
 * @param props - see {@link ToolbarButtonProps}; the rest goes to the
 *   button, such as `onClick` and `disabled`.
 * @returns the button.
 */
export function ToolbarButton({
  label,
  pressed,
  menuTrigger,
  className,
  children,
  ...props
}: ToolbarButtonProps) {
  const button = (
    <Button
      type="button"
      variant="ghost"
      size="icon-sm"
      aria-label={label}
      aria-pressed={pressed}
      className={cn(pressed === true && "bg-accent", className)}
      {...props}
    >
      {children}
    </Button>
  )
  const trigger = <TooltipTrigger render={button} />
  return (
    // Base UI defaults tooltips to a 600ms open delay; the provider keeps
    // them instant without app-level setup (the kit's comment).
    <TooltipProvider delay={0}>
      <Tooltip>
        {menuTrigger === undefined
          ? trigger
          : cloneElement(menuTrigger, { render: trigger })}
        <TooltipContent>{label}</TooltipContent>
      </Tooltip>
    </TooltipProvider>
  )
}
