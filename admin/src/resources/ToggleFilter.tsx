/**
 * A list filter that is on or off: a button that is pressed while the list
 * is filtered, such as the posts' „Piszkozat” and every trash's „Lomtár”.
 *
 * Not the kit's `ToggleFilterButton`: that is a submit button, so its click
 * would also submit the filter form that it stands in, with the filters of
 * before the click, and it does not tell a screen reader that it is pressed.
 */
import { useListContext } from "ra-core"

import { Button } from "@/components/ui/button"
import { useT, type MessageKey } from "@/i18n/keys"

/** Props of {@link ToggleFilter}. */
export interface ToggleFilterProps {
  /** The filter's name, its query parameter. */
  readonly source: string
  /** The value that the pressed button filters by. */
  readonly value: boolean
  /** The button's text. */
  readonly label: MessageKey
  /** Read by the kit's filter form, from the element: always in view. */
  readonly alwaysOn: true
}

/**
 * The button of one on-or-off filter, for a list's `filters`.
 *
 * @param props - see {@link ToggleFilterProps}.
 * @returns the button.
 */
export function ToggleFilter({ source, value, label }: ToggleFilterProps) {
  const t = useT()
  const { filterValues, setFilters } = useListContext()
  const { [source]: current, ...others } = filterValues as Record<
    string,
    unknown
  >
  const pressed = current === value
  return (
    <Button
      type="button"
      variant={pressed ? "default" : "outline"}
      aria-pressed={pressed}
      onClick={() => {
        setFilters(pressed ? others : { ...others, [source]: value })
      }}
    >
      {t(label)}
    </Button>
  )
}
