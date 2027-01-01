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
 *
 * The toolbar renders at every key press and every move of the cursor, with
 * about thirty buttons of a dozen components each, and after a letter they
 * nearly always look as before. So a button renders again only when something
 * of its look has changed ({@link looksTheSame}).
 */
import {
  cloneElement,
  isValidElement,
  memo,
  useCallback,
  useLayoutEffect,
  useRef,
  type ComponentProps,
  type ReactElement,
} from "react"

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
 * Whether a button with the new props looks as with the old ones. The icon and
 * the menu's trigger are made anew at each render, but an element of the same
 * component without props renders the same.
 */
function looksTheSame(
  before: ToolbarButtonProps,
  after: ToolbarButtonProps
): boolean {
  const names = Object.keys({ ...before, ...after }) as (keyof typeof after)[]
  return names.every((name) => {
    const [old, next]: unknown[] = [before[name], after[name]]
    return (
      Object.is(old, next) ||
      (isValidElement<object>(old) &&
        isValidElement<object>(next) &&
        old.type === next.type &&
        Object.keys({ ...old.props, ...next.props }).length === 0)
    )
  })
}

/**
 * A toolbar button with its tooltip.
 *
 * @param props - see {@link ToolbarButtonProps}; the rest goes to the
 *   button, such as `onClick` and `disabled`.
 * @returns the button, which calls the `onClick` of the last render.
 */
export function ToolbarButton({ onClick, ...look }: ToolbarButtonProps) {
  const latest = useRef(onClick)
  useLayoutEffect(() => {
    latest.current = onClick
  })
  const press = useCallback<NonNullable<typeof onClick>>((event) => {
    latest.current?.(event)
  }, [])
  return <ButtonLook {...look} onClick={press} />
}

/** What {@link ToolbarButton} shows. */
const ButtonLook = memo(function ButtonLook({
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
}, looksTheSame)
