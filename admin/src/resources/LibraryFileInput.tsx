/**
 * A file of the media library in a record's form, named by its path, such as
 * a Diáktoll issue's PDF and its cover image (parity NEW-04; ADR 0015 §5,
 * ADR 0019 §5): shows the chosen file and picks another one with the media
 * library's picker (`src/resources/media/MediaLibraryPicker.tsx`), which
 * offers the files of one kind only.
 *
 * The form's value is the file's path in the library, `uploads/...`: the
 * picked entry's `id`, which the record's request sends as it is (the server
 * keeps the path byte for byte and checks it). An image is shown, and a PDF
 * linked, from the admin's own host, `/storage/uploads/...`
 * ({@link libraryFileSrc}), which the admin's CSP allows; the path is
 * computed here rather than taken from the record, because a revision loaded
 * from the history brings back a path without its address. Nothing is
 * uploaded here: a new file goes into the library first („Médiatár”).
 *
 * The picker reads the library, which asks for `manage media` (ADR 0007 §4).
 * An account without it sees the file and a help text that says so, and no
 * picker: it may still save the record with its file, and a revision may
 * still put an earlier file into the form. An empty field, as on a create
 * page, may have a help text of its own for it, since such an account can
 * give it no file at all. An optional file has „Eltávolítás”, which empties
 * the field; it reads nothing of the library, so it is offered without the
 * permission too. A required file has no removal, and its button takes no
 * `aria-required`, so its help text says that it is required
 * (`admin/CLAUDE.md`, "Forms").
 */
import { FileText } from "lucide-react"
import {
  FieldTitle,
  useCanAccess,
  useInput,
  useResourceContext,
  type InputProps,
} from "ra-core"
import { useId, useState, type ReactElement } from "react"
import { useFormContext } from "react-hook-form"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import {
  FormControl,
  FormError,
  FormField,
  FormLabel,
} from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Button } from "@/components/ui/button"
import { useT, type MessageKey } from "@/i18n/keys"

import { ImagePreview } from "./ImagePreview"
import { libraryFileSrc } from "./library-files"
import { MediaLibraryPicker } from "./media/MediaLibraryPicker"
import { MEDIA_RESOURCE } from "./media/media-handlers"

/** Props of {@link LibraryFileInput}. */
export interface LibraryFileInputProps extends Pick<
  InputProps,
  "label" | "validate"
> {
  /** The record's field that holds the path. */
  readonly source: string
  /**
   * The kind of file that the field takes, the only kind the picker offers:
   * an image is shown, a PDF linked.
   */
  readonly kind: "image" | "pdf"
  /**
   * The `hu.ts` key of the help text under the field, for an account that
   * may pick a file. That of a required file says that it is required.
   */
  readonly helperText: MessageKey
  /** The help text for an account without `manage media`. */
  readonly noPickerHelperText: MessageKey
  /**
   * The help text for an account without `manage media` while the field is
   * empty, as on a create page: it can get no file there, so a required
   * file's text says that such an account cannot add the record. By default
   * {@link LibraryFileInputProps.noPickerHelperText}.
   */
  readonly noPickerEmptyHelperText?: MessageKey
  /** The folder the picker opens on; by default `uploads`. */
  readonly initialFolder?: string
  /**
   * Judges a picked file, for a field that takes only some files of its
   * kind, such as the PDFs of one folder: the picker shows what it returns
   * and stays open; `undefined` lets the file be picked.
   */
  readonly refuse?: (file: MediaEntryResponse) => ReactElement | undefined
}

/**
 * Renders the file field of the surrounding form.
 *
 * @param props - see {@link LibraryFileInputProps}.
 * @returns the labelled file with its buttons.
 */
export function LibraryFileInput({
  source,
  label,
  validate,
  kind,
  helperText,
  noPickerHelperText,
  noPickerEmptyHelperText = noPickerHelperText,
  initialFolder,
  refuse,
}: LibraryFileInputProps) {
  const t = useT()
  const resource = useResourceContext()
  const { setFocus } = useFormContext()
  const {
    id,
    field: { ref, name, value, onChange, onBlur },
    isRequired,
  } = useInput({ source, label, validate })
  const { canAccess: mayPick } = useCanAccess({
    resource: MEDIA_RESOURCE,
    action: "list",
  })
  const [open, setOpen] = useState(false)
  const labelId = useId()
  const buttonTextId = useId()
  // ra-core shows an input `""` for `null`.
  const path = typeof value === "string" ? value : ""
  const src = path === "" ? undefined : libraryFileSrc(path)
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
      {src !== undefined && kind === "image" ? (
        <ImagePreview
          image={src}
          alt={t("app.form.library_file.image")}
          className="max-h-48 justify-self-start"
        />
      ) : null}
      {path === "" ? null : (
        <p className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
          <span className="break-all">
            {t("app.form.library_file.path", { path })}
          </span>
          {src !== undefined && kind === "pdf" ? (
            <a
              href={src}
              // A tab of its own: the form may hold what the editor typed.
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 underline"
            >
              <FileText aria-hidden className="size-4" />
              {t("app.form.library_file.open")}
            </a>
          ) : null}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {mayPick === true ? (
          <FormControl>
            <Button
              ref={ref}
              type="button"
              variant="outline"
              size="sm"
              // The field's label would be its whole name; the group has it.
              aria-labelledby={buttonTextId}
              onClick={() => setOpen(true)}
              onBlur={onBlur}
            >
              <span id={buttonTextId}>
                {t(
                  path === ""
                    ? "app.form.library_file.choose"
                    : "app.form.library_file.replace"
                )}
              </span>
            </Button>
          </FormControl>
        ) : null}
        {!isRequired && path !== "" ? (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              onChange(null)
              // This button goes away, and the focus would go with it.
              if (mayPick === true) {
                setFocus(source)
              }
            }}
          >
            {t("app.form.library_file.remove")}
          </Button>
        ) : null}
      </div>
      {mayPick === true ? (
        <MediaLibraryPicker
          open={open}
          onOpenChange={setOpen}
          kinds={[kind]}
          initialFolder={initialFolder}
          refuse={refuse}
          // The dialog closes itself after a pick.
          onPick={(file) => onChange(file.id)}
        />
      ) : null}
      <InputHelperText
        helperText={
          mayPick === true
            ? helperText
            : path === ""
              ? noPickerEmptyHelperText
              : noPickerHelperText
        }
      />
      <FormError />
    </FormField>
  )
}
