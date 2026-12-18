/**
 * The list of a record's images in its form, a post's gallery (parity POS-F02,
 * SHR-16; ADR 0015 §6): shows the images in their order, takes one out, and
 * adds new ones to the end.
 *
 * The form's value is the list: the address of each saved image as the server
 * sent it, and the `File` of each that the editor chose. As with an
 * `ImageInput`, nothing is sent before the form is saved: the resource's
 * `galleryField` (`src/data-provider/write-handlers.ts`) then uploads the
 * files one by one. So „Mégse” drops what was chosen or taken out before a
 * save, and the history panel loads an earlier list like any other value.
 *
 * Each upload is a save of its own on the server, which a later refusal in
 * the same save does not undo: when one file or the other values are
 * refused, the files uploaded before are in the record already, and
 * „Mégse” leaves them there. The form still holds them as files, so each
 * says that it is saved (`src/data-provider/stored-files.ts`); the next save
 * sends its address, and taking it out and saving takes it out of the
 * record.
 *
 * - Only images are taken. A wrong type or size is refused at once, by the
 *   file's name, and the other chosen files are added. The message goes with
 *   the next save or the next change of the list.
 * - What only the content tells is the server's refusal after the save, shown
 *   at the file until it is taken out or the form is saved again.
 * - An old gallery can hold a file that is no image, a PDF for example. It is
 *   shown as a link, and every save keeps it until the editor takes it out.
 */
import isEqual from "lodash/isEqual"
import { XIcon } from "lucide-react"
import {
  FieldTitle,
  ValidationError,
  useInput,
  useRecordContext,
  useResourceContext,
  type InputProps,
} from "ra-core"
import { useId, useRef, useState } from "react"
import { get, useFormContext, useFormState } from "react-hook-form"

import type { UiMessage } from "@/api/error-envelope"
import {
  FormControl,
  FormError,
  FormField,
  FormLabel,
} from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Button } from "@/components/ui/button"
import { isStoredFor } from "@/data-provider/stored-files"
import { useT, type MessageKey } from "@/i18n/keys"

import { ImagePreview } from "./ImagePreview"
import {
  IMAGE_ACCEPT,
  imageProblem,
  isImageAddress,
} from "./media/upload-rules"

/** Props of {@link GalleryInput}. */
export interface GalleryInputProps extends Pick<InputProps, "label"> {
  /** The record's list of images, the resource's `galleryField`. */
  readonly source: string
  /** The `hu.ts` key of the help text under the field. */
  readonly helperText?: MessageKey
}

/** One entry of the list: a saved file's address, or a chosen file. */
type GalleryItem = string | File

/** A chosen file that was not added, and why. */
interface Problem {
  readonly name: string
  readonly message: UiMessage
}

/**
 * The React keys of the list's entries, which stay the same when another one
 * is taken out, so that no image is loaded again.
 *
 * @param items - the list.
 * @returns a key for each; an entry that is there twice has two.
 */
function itemKeys(items: readonly GalleryItem[]): string[] {
  const counts = new Map<string, number>()
  return items.map((item) => {
    const name =
      typeof item === "string"
        ? item
        : `${item.name}/${item.size}/${item.lastModified}`
    const count = counts.get(name) ?? 0
    counts.set(name, count + 1)
    return `${count}/${name}`
  })
}

/**
 * The name of a saved file.
 *
 * @param address - its address.
 * @returns the last part, decoded. The server encodes every address, so it
 *   can be decoded.
 */
function fileName(address: string): string {
  return decodeURIComponent(address.slice(address.lastIndexOf("/") + 1))
}

/**
 * Keeps the server's refusals with the files they are about.
 *
 * react-hook-form has them by the files' places in the list, and drops them
 * all when the list changes. The other files are refused ones still.
 *
 * @param source - the list's name in the form.
 * @param items - the list.
 * @returns the message of each refused file, for ra-core's `ValidationError`;
 *   empty while the form is saved again.
 */
function useRefusals(
  source: string,
  items: readonly GalleryItem[]
): ReadonlyMap<GalleryItem, string> {
  const { errors, isSubmitting } = useFormState()
  const reported: unknown = get(errors, source)
  const [refusals, setRefusals] = useState<{
    readonly reported: unknown
    readonly messages: ReadonlyMap<GalleryItem, string>
  }>({ reported: undefined, messages: new Map() })
  if (isSubmitting) {
    if (refusals.messages.size > 0) {
      setRefusals({ ...refusals, messages: new Map() })
    }
  } else if (reported !== undefined && reported !== refusals.reported) {
    const messages = new Map<GalleryItem, string>()
    for (const [index, item] of items.entries()) {
      const message: unknown = get(errors, `${source}.${index}.message`)
      if (typeof message === "string") {
        messages.set(item, message)
      }
    }
    setRefusals({ reported, messages })
  }
  return refusals.messages
}

/**
 * Renders the image list of the surrounding form.
 *
 * @param props - see {@link GalleryInputProps}.
 * @returns the labelled list with its buttons.
 */
export function GalleryInput({ source, label, helperText }: GalleryInputProps) {
  const t = useT()
  const resource = useResourceContext()
  const record = useRecordContext()
  const { setFocus } = useFormContext()
  // Also renders the list again when a save ends, which may have stored files.
  const { isSubmitting } = useFormState()
  const {
    id,
    field: { ref, name, value: held, onChange, onBlur },
  } = useInput({ source, label })
  const items: readonly GalleryItem[] = Array.isArray(held) ? held : []
  const refusals = useRefusals(source, items)
  // The files that were not added, with the list as it was then.
  const [problems, setProblems] = useState<{
    readonly files: readonly Problem[]
    readonly kept: readonly GalleryItem[]
  }>()
  const fileInput = useRef<HTMLInputElement>(null)
  const labelId = useId()
  const buttonTextId = useId()

  // As in `ImageInput`. The form gives a new array at every change of any
  // value, so the entries are compared.
  if (
    problems !== undefined &&
    (isSubmitting || !isEqual(problems.kept, items))
  ) {
    setProblems(undefined)
  }

  const addFiles = (files: readonly File[]) => {
    const refused = files.flatMap((file) => {
      const message = imageProblem(file)
      return message === undefined ? [] : [{ name: file.name, message }]
    })
    const kept = [
      ...items,
      ...files.filter((file) => imageProblem(file) === undefined),
    ]
    if (kept.length > items.length) {
      onChange(kept)
    }
    setProblems(refused.length === 0 ? undefined : { files: refused, kept })
  }

  const keys = itemKeys(items)
  return (
    <FormField id={id} name={name} aria-labelledby={labelId}>
      <FormLabel id={labelId}>
        <FieldTitle label={label} source={source} resource={resource} />
      </FormLabel>
      {items.length === 0 ? null : (
        <ul
          aria-labelledby={labelId}
          className="grid grid-cols-2 gap-3 sm:grid-cols-3"
        >
          {items.map((item, index) => {
            const isFile = typeof item === "string" && !isImageAddress(item)
            const itemName = isFile
              ? fileName(item)
              : t("app.form.gallery.item", { number: index + 1 })
            const refusal = refusals.get(item)
            return (
              <li
                key={keys[index]}
                className="flex min-w-0 flex-col gap-1 text-sm"
              >
                <div className="flex items-start gap-1">
                  <div className="min-w-0 grow">
                    {isFile ? (
                      <a
                        href={item}
                        target="_blank"
                        rel="noopener noreferrer"
                        className="wrap-anywhere underline"
                      >
                        {itemName}
                      </a>
                    ) : (
                      <ImagePreview
                        image={item}
                        alt={itemName}
                        className="h-28 w-full"
                      />
                    )}
                  </div>
                  <Button
                    type="button"
                    variant="outline"
                    size="icon-xs"
                    aria-label={t("app.form.gallery.remove", {
                      name: itemName,
                    })}
                    onClick={() => {
                      onChange(items.filter((_, other) => other !== index))
                      // This button goes away, and the focus with it.
                      setFocus(source)
                    }}
                  >
                    <XIcon />
                  </Button>
                </div>
                {typeof item === "string" ? null : (
                  <p className="wrap-anywhere text-muted-foreground">
                    {refusal !== undefined
                      ? item.name
                      : t(
                          isStoredFor(item, record?.id)
                            ? "app.form.image.stored"
                            : "app.form.image.pending",
                          { name: item.name }
                        )}
                  </p>
                )}
                {refusal === undefined ? null : (
                  <p role="alert" className="text-destructive">
                    <ValidationError error={refusal} />
                  </p>
                )}
              </li>
            )
          })}
        </ul>
      )}
      <div>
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
            <span id={buttonTextId}>{t("app.form.gallery.add")}</span>
          </Button>
        </FormControl>
        <input
          ref={fileInput}
          type="file"
          multiple
          hidden
          accept={IMAGE_ACCEPT}
          aria-labelledby={labelId}
          onChange={({ target }) => {
            addFiles([...(target.files ?? [])])
            // So that choosing the same files again is a change again.
            target.value = ""
          }}
        />
      </div>
      <InputHelperText helperText={helperText} />
      {problems === undefined ? null : (
        <ul role="alert" className="text-sm text-destructive">
          {problems.files.map(({ name, message }, index) => (
            <li key={index} className="wrap-anywhere">
              {t("app.form.gallery.refused", {
                name,
                reason:
                  message.kind === "key"
                    ? t(message.key, message.values)
                    : message.text,
              })}
            </li>
          ))}
        </ul>
      )}
      <FormError />
    </FormField>
  )
}
