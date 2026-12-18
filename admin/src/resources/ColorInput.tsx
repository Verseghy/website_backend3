/**
 * The colour input of the resource forms (parity LBL-02: `#rrggbb`, colour
 * picker): a text input for the `#rrggbb` value, with the browser's own
 * colour picker beside it. Both edit the one form value.
 *
 * Why two: `<input type="color">` cannot be empty, so alone it would save
 * black for a colour nobody chose, and it takes no pasted value. The text
 * input is the field: it has the label, the required marker and the error.
 * The server checks the form of the value (`errors.field_invalid_color`).
 */
import {
  FieldTitle,
  useInput,
  useResourceContext,
  type InputProps,
} from "ra-core"

import {
  FormControl,
  FormError,
  FormField,
  FormLabel,
} from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Input } from "@/components/ui/input"
import { useT, type MessageKey } from "@/i18n/keys"

import { isHexColour } from "./hex-colour"

/**
 * What the picker shows while the field holds no colour: the HTML input
 * must hold one, and white looks the most like none. It is one shade off
 * white, because a browser reports no change when the editor picks the
 * colour already shown, so white itself could not be picked.
 */
const NO_COLOUR = "#fefefe"

/** Props of {@link ColorInput}. */
export type ColorInputProps = Pick<
  InputProps,
  "source" | "label" | "validate" | "defaultValue" | "disabled"
> & {
  /** The `hu.ts` key of the help text under the field. */
  readonly helperText?: MessageKey
}

/**
 * Renders the colour field of the surrounding form.
 *
 * @param props - ra-core's input props: the field's `source`, its
 *   `validate` (`required()` adds the marker), and the optional `label`,
 *   `defaultValue`, `disabled` and `helperText`.
 * @returns the labelled text input and the picker.
 */
export function ColorInput(props: ColorInputProps) {
  const t = useT()
  const resource = useResourceContext()
  const { id, field, isRequired } = useInput(props)
  return (
    <FormField id={id} name={field.name}>
      <FormLabel>
        <FieldTitle
          label={props.label}
          source={props.source}
          resource={resource}
          isRequired={isRequired}
        />
      </FormLabel>
      <div className="flex items-center gap-2">
        <input
          type="color"
          aria-label={t("app.form.pick_color")}
          className="h-9 w-12 shrink-0 cursor-pointer rounded-md border border-input bg-transparent p-1 disabled:cursor-not-allowed disabled:opacity-50"
          value={isHexColour(field.value) ? field.value : NO_COLOUR}
          onChange={field.onChange}
          disabled={field.disabled}
        />
        <FormControl>
          <Input
            {...field}
            className="font-mono"
            autoComplete="off"
            spellCheck={false}
            aria-required={isRequired}
          />
        </FormControl>
      </div>
      <InputHelperText helperText={props.helperText} />
      <FormError />
    </FormField>
  )
}
