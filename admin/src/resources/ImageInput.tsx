/**
 * The image of a record, in its form (parity AUT-03, POS-F02, POS-H13; ADR 0015
 * §6): shows the current image, and replaces or clears it. A required image,
 * one with `validate={required()}`, can only be replaced.
 *
 * The form's value is the image's address as the server sent it, `null` for
 * none, or the `File` that the editor chose. Nothing is sent before the form
 * is saved: the resource's `imageField`
 * (`src/data-provider/write-handlers.ts`) then uploads the file. So „Mégse”
 * drops a chosen image like any other change, and the history panel loads an
 * earlier image like any other value. A create page works the same way: its
 * save creates the record and then uploads the file, or sends both at once for
 * a required image (`createsWithImage`).
 *
 * A file that the server would refuse for its type or size is refused here at
 * once, and the form keeps the value it had. The message goes with the next
 * save or the next change of the value. What only the content tells, a
 * corrupt image for example, is the server's refusal after the save, shown at
 * this input, or, for a new record that was saved before its file, in a notice
 * on its edit page (`ResourceForms.tsx`).
 *
 * Why not the kit's `ImageInput`: it makes an object of the value, has no text
 * of its own for a refused file, and its remove button drops the saved image
 * together with a wrongly chosen one.
 */
import {
  FieldTitle,
  useInput,
  useRecordContext,
  useResourceContext,
  type InputProps,
} from "ra-core"
import { useCallback, useId, useRef, useState } from "react"
import { useFormContext, useFormState } from "react-hook-form"

import type { UiMessage } from "@/api/error-envelope"
import {
  FormControl,
  FormDescription,
  FormError,
  FormField,
  FormLabel,
} from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Button } from "@/components/ui/button"
import { useT, type MessageKey } from "@/i18n/keys"

import { IMAGE_ACCEPT, imageProblem } from "./media/upload-rules"

/** Props of {@link ImageInput}. */
export interface ImageInputProps extends Pick<
  InputProps,
  "label" | "validate"
> {
  /** The record's image field, the resource's `imageField`. */
  readonly source: string
  /**
   * The `hu.ts` key of the help text under the field. That of a required image
   * says that it is required: ARIA has no such state for the button, and the
   * marker is hidden from screen readers.
   */
  readonly helperText?: MessageKey
}

/**
 * Renders the image field of the surrounding form.
 *
 * @param props - see {@link ImageInputProps}.
 * @returns the labelled image with its buttons.
 */
export function ImageInput({
  source,
  label,
  validate,
  helperText,
}: ImageInputProps) {
  const t = useT()
  const resource = useResourceContext()
  const record = useRecordContext()
  const { setFocus } = useFormContext()
  const { isSubmitting } = useFormState()
  const {
    id,
    field: { ref, name, value: held, onChange, onBlur },
    isRequired,
  } = useInput({ source, label, validate })
  // Why a file was refused, with the value that the form kept then.
  const [problem, setProblem] = useState<{
    message: UiMessage
    kept: unknown
  }>()
  const fileInput = useRef<HTMLInputElement>(null)
  const labelId = useId()
  const buttonTextId = useId()

  // ra-core shows an input `""` for `null`.
  const value: string | File = held
  const isChosen = value instanceof File
  const saved: string | null = record?.[source] ?? null
  // A required image cannot be removed. But the history can load another one,
  // or none from before there was an image, and the saved one must be at hand.
  const canUndo = isChosen || (isRequired && saved !== null && value !== saved)
  const canRemove = !canUndo && !isRequired && value !== ""

  // Beside a saved form the message would read as the save's refusal. The
  // value also changes without this input, when the history loads a revision.
  if (problem !== undefined && (isSubmitting || problem.kept !== held)) {
    setProblem(undefined)
  }

  const takeFile = (file: File) => {
    const message = imageProblem(file)
    if (message === undefined) {
      onChange(file)
    } else {
      setProblem({ message, kept: held })
    }
  }

  return (
    <FormField id={id} name={name} aria-labelledby={labelId}>
      <FormLabel id={labelId}>
        <FieldTitle
          label={label}
          source={source}
          resource={resource}
          isRequired={isRequired}
        />
      </FormLabel>
      {value === "" ? null : (
        <Preview
          image={value}
          alt={t(isChosen ? "app.form.image.chosen" : "app.form.image.current")}
        />
      )}
      <div className="flex flex-wrap gap-2">
        <FormControl>
          <Button
            ref={ref}
            type="button"
            variant="outline"
            size="sm"
            // The field's label would be its whole name; the group has that.
            aria-labelledby={buttonTextId}
            onClick={() => fileInput.current?.click()}
            onBlur={onBlur}
          >
            <span id={buttonTextId}>
              {t(
                value === ""
                  ? "app.form.image.choose"
                  : "app.form.image.replace"
              )}
            </span>
          </Button>
        </FormControl>
        {canUndo || canRemove ? (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              // A wrongly chosen file must not take the saved image with it.
              onChange(canUndo ? saved : null)
              // This button may go away, and the focus with it.
              setFocus(source)
            }}
          >
            {t(canUndo ? "app.form.image.undo" : "app.form.image.remove")}
          </Button>
        ) : null}
        <input
          ref={fileInput}
          type="file"
          hidden
          accept={IMAGE_ACCEPT}
          aria-labelledby={labelId}
          onChange={({ target }) => {
            const file = target.files?.[0]
            if (file !== undefined) {
              takeFile(file)
            }
            // So that choosing the same file again is a change again.
            target.value = ""
          }}
        />
      </div>
      {isChosen ? (
        <FormDescription className="break-words">
          {t("app.form.image.pending", { name: value.name })}
        </FormDescription>
      ) : (
        <InputHelperText helperText={helperText} />
      )}
      {problem === undefined ? null : (
        <p role="alert" className="text-sm text-destructive">
          {problem.message.kind === "key"
            ? t(problem.message.key, problem.message.values)
            : problem.message.text}
        </p>
      )}
      <FormError />
    </FormField>
  )
}

/**
 * The image itself.
 *
 * @param props - `image`: its address, or the chosen file; `alt`: its
 *   alternative text.
 * @returns the image, scaled down to fit the form.
 */
function Preview({
  image,
  alt,
}: {
  readonly image: string | File
  readonly alt: string
}) {
  // A file has an address only while it is shown: it holds the file's memory
  // until it is revoked. The CSP allows `blob:` images.
  const showFile = useCallback(
    (element: HTMLImageElement | null) => {
      if (element === null || typeof image === "string") {
        return undefined
      }
      const address = URL.createObjectURL(image)
      element.src = address
      return () => URL.revokeObjectURL(address)
    },
    [image]
  )
  return (
    <img
      ref={showFile}
      src={typeof image === "string" ? image : undefined}
      alt={alt}
      className="max-h-48 max-w-full justify-self-start rounded-md border object-contain"
    />
  )
}
