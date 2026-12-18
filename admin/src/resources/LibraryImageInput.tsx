/**
 * An image of the media library in a record's form, such as a partner
 * banner's (parity NEW-02; ADR 0015 §5): shows the chosen image and picks
 * another one with the media library's picker
 * (`src/resources/media/MediaLibraryPicker.tsx`), which offers images only.
 *
 * The form's value is the image's path in the library, `uploads/...`: the
 * picked entry's `id`, which the record's request sends as it is (the
 * server keeps the path byte for byte and checks that it is an image path
 * of the library). The preview loads the image from the admin's own host,
 * `/storage/uploads/...` ({@link libraryFileSrc}), as the picker shows it:
 * the admin's CSP allows images from there only. Nothing is uploaded here;
 * a new image goes into the library first („Médiatár”).
 *
 * The picker reads the library, which asks for `manage media` (ADR 0007
 * §4). An account without it sees the image and the help text that says
 * so, and no button: it may save the record with its image, and a revision
 * loaded from the history may still put an earlier image into the form. A
 * form that holds no image yet, such as a create page, gets a help text of
 * its own: there is no other image to choose, and the record cannot be saved
 * without one.
 * An image is required here, so the input offers no removal; the button
 * takes no `aria-required`, so the help text says that it is required
 * (`admin/CLAUDE.md`, "Forms").
 */
import {
  FieldTitle,
  useCanAccess,
  useInput,
  useResourceContext,
  type InputProps,
} from "ra-core"
import { useId, useState } from "react"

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
import { MediaLibraryPicker } from "./media/MediaLibraryPicker"
import { MEDIA_RESOURCE, UPLOADS } from "./media/media-handlers"

/** The root-relative prefix of every file the admin loads from the volume. */
const STORAGE_PREFIX = "/storage/"

/**
 * The address of a file of the media library on the admin's own host.
 *
 * @param path - the file's path in the library, such as
 *   `uploads/partnerek/logó.png`.
 * @returns `/storage/` and the path with each segment percent-encoded, or
 *   `undefined` for a value that is no path below `uploads/`. The server
 *   encodes a few more characters (`domain::storage_rules::SEGMENT`); the
 *   two addresses name the same file.
 */
export function libraryFileSrc(path: string): string | undefined {
  const segments = path.split("/")
  if (
    segments.length < 2 ||
    segments[0] !== UPLOADS ||
    segments.some((segment) => segment === "" || segment.startsWith("."))
  ) {
    return undefined
  }
  return `${STORAGE_PREFIX}${segments.map(encodeURIComponent).join("/")}`
}

/** Props of {@link LibraryImageInput}. */
export interface LibraryImageInputProps extends Pick<
  InputProps,
  "label" | "validate"
> {
  /** The record's image field. */
  readonly source: string
  /**
   * The `hu.ts` key of the help text under the field, for an account that
   * may pick an image. That of a required image says that it is required.
   */
  readonly helperText: MessageKey
  /**
   * The help text for an account without `manage media` whose form holds an
   * image, which it may keep.
   */
  readonly noPickerHelperText: MessageKey
  /**
   * The help text for an account without `manage media` whose form holds no
   * image, such as on a create page: it cannot choose one.
   */
  readonly noPickerEmptyHelperText: MessageKey
  /** The folder the picker opens on; by default `uploads`. */
  readonly initialFolder?: string
}

/**
 * Renders the image field of the surrounding form.
 *
 * @param props - see {@link LibraryImageInputProps}.
 * @returns the labelled image with its button.
 */
export function LibraryImageInput({
  source,
  label,
  validate,
  helperText,
  noPickerHelperText,
  noPickerEmptyHelperText,
  initialFolder,
}: LibraryImageInputProps) {
  const t = useT()
  const resource = useResourceContext()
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
      {src === undefined ? null : (
        <ImagePreview
          image={src}
          alt={t("app.form.library_image.current")}
          className="max-h-48 justify-self-start"
        />
      )}
      {path === "" ? null : (
        <p className="text-sm break-all text-muted-foreground">
          {t("app.form.library_image.path", { path })}
        </p>
      )}
      {mayPick === true ? (
        <>
          <FormControl>
            <Button
              ref={ref}
              type="button"
              variant="outline"
              size="sm"
              className="justify-self-start"
              // The field's label would be its whole name; the group has it.
              aria-labelledby={buttonTextId}
              onClick={() => setOpen(true)}
              onBlur={onBlur}
            >
              <span id={buttonTextId}>
                {t(
                  path === ""
                    ? "app.form.library_image.choose"
                    : "app.form.library_image.replace"
                )}
              </span>
            </Button>
          </FormControl>
          <MediaLibraryPicker
            open={open}
            onOpenChange={setOpen}
            kinds={["image"]}
            initialFolder={initialFolder}
            // The dialog closes itself after a pick.
            onPick={(file) => onChange(file.id)}
          />
          <InputHelperText helperText={helperText} />
        </>
      ) : (
        <InputHelperText
          helperText={
            path === "" ? noPickerEmptyHelperText : noPickerHelperText
          }
        />
      )}
      <FormError />
    </FormField>
  )
}
