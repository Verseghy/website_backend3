/**
 * The create and edit pages of the partner banners, „partnerbannerek”
 * (parity NEW-02; ADR 0019 §5): the image, from the media library, its
 * alternative text, the link, the display height and whether the home page
 * shows it.
 *
 * Both pages show the one form, since `POST` and `PUT` take the same
 * `BannerRequest`. The image is a `LibraryFileInput` of images: the media
 * library's picker, images only, offered to an account that also has
 * `manage media` (ADR 0007 §4, §8; ADR 0019 §5, a reading that the
 * maintainer confirmed: research: DECISIONS R59 (D271)). The alternative
 * text and the link are required, which `required()` marks (SHR-07) and
 * checks before a request; every other rule is the server's alone, shown at
 * its input in Hungarian (SHR-13, SHR-18): the lengths, which the server
 * counts in characters, a link that is neither a path of the site nor an
 * `http(s)` address, and a height outside 1 to 1000. The height takes digits
 * only, and an empty height is `null`, the image's own height: the kit's
 * `NumberInput` would send 0 for it, and its `TextInput` would hand the
 * `parse` function to the DOM, so the height has an input of its own here
 * (`HeightInput`). A new banner is shown on the home page until the editor
 * says otherwise (SHR-08: explicit defaults), and goes last in the list; a
 * save never moves a banner, „Fel” and „Le” of the list do
 * (`./BannerList.tsx`).
 *
 * „Visszaállítás erre a változatra” loads every field of the revision but
 * `visible`, which keeps what the form holds, as a post's and a page's
 * publishing switches do (ADR 0092, which extends ADR 0063 and ADR 0073 to
 * the banners): restoring an old text never shows or hides a banner on the
 * home page by itself, and the notice above the form names the switch when
 * the revision had it otherwise.
 */
import { FieldTitle, required, useInput, useResourceContext } from "ra-core"

import type { BannerRequest } from "@/bindings/BannerRequest"
import {
  BooleanInput,
  FormControl,
  FormError,
  FormField,
  FormLabel,
  TextInput,
} from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Input } from "@/components/ui/input"
import type { KeptField } from "@/resources/history/LoadedRevision"
import { LibraryFileInput } from "@/resources/LibraryFileInput"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/** The most digits that the height input takes: the largest height is 1000. */
const HEIGHT_DIGITS = 4

/**
 * A new banner is shown, at the image's own height, until the editor says
 * otherwise. ra-core puts a stored record over these, so an edit keeps the
 * banner's own values.
 */
const DEFAULT_VALUES = {
  height: null,
  visible: true,
} as const satisfies Partial<BannerRequest>

/**
 * The field that a revert leaves as the form holds it: whether the home page
 * shows the banner, which says who sees it, not what it holds (ADR 0092).
 * Its input's own label, „Látható a honlapon”, names it in the notice.
 */
const KEEP_ON_REVERT: readonly KeptField[] = [{ source: "visible" }]

/**
 * Reads the height input's text.
 *
 * @param text - what the input holds.
 * @returns its digits as a whole number, or `null`, the image's own height,
 *   for a text without digits. Other characters are dropped as they are
 *   typed.
 */
export function parseHeight(text: string): number | null {
  const digits = text.replace(/\D/g, "").slice(0, HEIGHT_DIGITS)
  return digits === "" ? null : Number(digits)
}

/**
 * Shows a stored height in the input.
 *
 * @param value - the form's value.
 * @returns the number's digits, or `""` for none.
 */
export function formatHeight(value: unknown): string {
  return typeof value === "number" ? String(value) : ""
}

/**
 * The height input: digits only, at most {@link HEIGHT_DIGITS} of them,
 * held in the form as a whole number or `null` ({@link parseHeight},
 * {@link formatHeight}). The server checks the range (1 to 1000) and shows
 * its refusal here.
 *
 * @returns the labelled input with its help text and error.
 */
function HeightInput() {
  const resource = useResourceContext()
  const { id, field } = useInput({
    source: "height",
    parse: parseHeight,
    format: formatHeight,
  })
  return (
    <FormField id={id} name={field.name}>
      <FormLabel>
        <FieldTitle source="height" resource={resource} />
      </FormLabel>
      <FormControl>
        <Input
          {...field}
          inputMode="numeric"
          autoComplete="off"
          maxLength={HEIGHT_DIGITS}
          className="w-32"
        />
      </FormControl>
      <InputHelperText helperText="resources.banners.help.height" />
      <FormError />
    </FormField>
  )
}

/**
 * The banner form: the five fields over the save toolbar.
 *
 * @returns the form of the surrounding create or edit page.
 */
function BannerForm() {
  return (
    <ResourceForm defaultValues={DEFAULT_VALUES} keepOnRevert={KEEP_ON_REVERT}>
      <LibraryFileInput
        source="image"
        kind="image"
        validate={REQUIRED}
        helperText="resources.banners.help.image"
        noPickerHelperText="resources.banners.help.image_no_picker"
        noPickerEmptyHelperText="resources.banners.help.image_no_picker_empty"
        initialFolder="uploads"
      />
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="alt"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
        helperText="resources.banners.help.alt"
      />
      <TextInput
        source="link"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
        helperText="resources.banners.help.link"
      />
      <HeightInput />
      <BooleanInput
        source="visible"
        helperText="resources.banners.help.visible"
      />
    </ResourceForm>
  )
}

/**
 * The create page of the `banners` resource.
 *
 * @returns the page.
 */
export function BannerCreate() {
  return (
    <ResourceCreate>
      <BannerForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `banners` resource.
 *
 * @returns the page.
 */
export function BannerEdit() {
  return (
    <ResourceEdit>
      <BannerForm />
    </ResourceEdit>
  )
}
