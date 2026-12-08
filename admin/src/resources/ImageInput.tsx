/**
 * The image of a record, in its form (parity AUT-03; ADR 0015 §6): shows the
 * current image, and replaces or clears it.
 *
 * The form's value is the image's address as the server sent it, `null` for
 * none, or the `File` that the editor chose. Nothing is sent before the form
 * is saved: the resource's `imageField`
 * (`src/data-provider/write-handlers.ts`) then uploads the file. So „Mégse”
 * drops a chosen image like any other change, and the history panel loads an
 * earlier image like any other value.
 *
 * A file that the server would refuse for its type or size is refused here at
 * once, and the form keeps the value it had. The message goes with the next
 * save or the next change of the value. What only the content tells, a
 * corrupt image for example, is the server's refusal after the save, shown at
 * this input.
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
import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"

import { IMAGE_ACCEPT, imageProblem } from "./media/upload-rules"

/** Props of {@link ImageInput}. */
export interface ImageInputProps extends Pick<InputProps, "label"> {
  /** The record's image field, the resource's `imageField`. */
  readonly source: string
}

/**
 * Renders the image field of the surrounding form.
 *
 * @param props - see {@link ImageInputProps}.
 * @returns the labelled image with its buttons. On a create page, whose record
 *   has no id to upload for, the button is disabled and a hint says why.
 */
export function ImageInput({ source, label }: ImageInputProps) {
  const t = useT()
  const resource = useResourceContext()
  const record = useRecordContext()
  const { setFocus } = useFormContext()
  const { isSubmitting } = useFormState()
  const {
    id,
    field: { ref, name, value: held, onChange, onBlur },
  } = useInput({ source, label })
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
  const isNew = record?.id === undefined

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
        <FieldTitle label={label} source={source} resource={resource} />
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
            disabled={isNew}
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
        {value === "" ? null : (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              // A wrongly chosen file must not take the saved image with it.
              onChange(isChosen ? (record?.[source] ?? null) : null)
              // This button may go away, and the focus with it.
              setFocus(source)
            }}
          >
            {t(isChosen ? "app.form.image.undo" : "app.form.image.remove")}
          </Button>
        )}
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
      {isNew || isChosen ? (
        <FormDescription className="break-words">
          {isChosen
            ? t("app.form.image.pending", { name: value.name })
            : t("app.form.image.after_first_save")}
        </FormDescription>
      ) : null}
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
