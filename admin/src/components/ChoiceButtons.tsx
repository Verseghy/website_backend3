/**
 * A row of buttons of which exactly one is pressed: the choice between a few
 * views of the same thing, such as the sites of the body editor's preview and
 * the views of the history panel's comparison.
 */
import type { ReactNode } from "react"

import { Button } from "@/components/ui/button"

/** The props of {@link ChoiceButtons}. */
export interface ChoiceButtonsProps<Value extends string | boolean> {
  /** What a screen reader calls the group, translated. */
  readonly label: string
  /** The choices in their order. */
  readonly choices: readonly {
    /** What the button chooses. */
    readonly value: Value
    /** Its text, translated. */
    readonly label: string
    /** An icon in front of the text. */
    readonly icon?: ReactNode
  }[]
  /** The value of the pressed button. */
  readonly chosen: Value
  /** Called with the value of the button that was pressed. */
  readonly onChoose: (value: Value) => void
}

/**
 * The group of buttons.
 *
 * @param props - see {@link ChoiceButtonsProps}.
 * @returns the group.
 */
export function ChoiceButtons<Value extends string | boolean>({
  label,
  choices,
  chosen,
  onChoose,
}: ChoiceButtonsProps<Value>) {
  return (
    <div role="group" aria-label={label} className="flex flex-wrap gap-0.5">
      {choices.map(({ value, label: text, icon }) => (
        <Button
          key={String(value)}
          type="button"
          variant={value === chosen ? "secondary" : "ghost"}
          size="sm"
          aria-pressed={value === chosen}
          onClick={() => onChoose(value)}
        >
          {icon}
          {text}
        </Button>
      ))}
    </div>
  )
}
