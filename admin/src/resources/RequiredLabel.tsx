/**
 * The label of a required field outside ra-core's forms, a dialog's input for
 * example, with the marker that ra-core's `FieldTitle` gives the others
 * (parity SHR-07). The input itself has `aria-required`: the marker is hidden
 * from screen readers.
 */
import type { ReactNode } from "react"

import { Label } from "@/components/ui/label"

/** Props of {@link RequiredLabel}. */
export interface RequiredLabelProps {
  /** The input's id. */
  readonly htmlFor: string
  /** The label's text. */
  readonly children: ReactNode
}

/**
 * Renders the label and the marker. The marker is beside the label and not in
 * it, so the input's name is the text alone.
 *
 * @param props - see {@link RequiredLabelProps}.
 * @returns both, in one line.
 */
export function RequiredLabel({ htmlFor, children }: RequiredLabelProps) {
  return (
    <div className="flex text-sm leading-none">
      <Label htmlFor={htmlFor}>{children}</Label>
      <span aria-hidden="true">{" *"}</span>
    </div>
  )
}
