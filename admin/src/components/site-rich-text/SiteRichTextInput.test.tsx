/**
 * The body editor in ra-core's form (editor.md §4.5, parity POS-C02): the
 * stored body under its label, a save without a change that sends no body,
 * a change that goes into the form as the stored HTML, the loss guard's
 * banner and its refusal of a changed body, the refused body's warning and
 * its question (ADR 0108 Q6; research: DECISIONS R69 (D325)), the revert of
 * a version without a body and of a display copy, which the loss guard
 * covers too (editor.md §12.4), the empty copy's warning and question, which
 * a refused version's `""` that the history's question loaded does not ask
 * until the body is read again (research: DECISIONS R70 (D327)), a loaded
 * version over a refused body, the refusal of a loaded body while
 * the stored body is read and the guard that stands in for the input until
 * then, the hint of an empty editor (§4.3 row 14), the read-only input, the
 * surface's two view buttons (§4.5, §11.3), whose layout
 * `EditingSurface.browser.test.tsx` measures, Ctrl+B, which is bold in the
 * body and the sidebar's shortcut elsewhere, the images uploaded into the
 * body, which hold back a save while they are under way (§5.4), the images
 * without an alternative text, which hold back a changed body (POS-C03,
 * `requireImageAlt`), a change right before a save, which is in that save
 * wherever the focus is and however the form is saved, and the „Előnézet” tab
 * (§12.1), whose own parts `BodyPreview.test.tsx` covers.
 */
import {
  act,
  createEvent,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import type { TiptapEditorHTMLElement } from "@tiptap/core"
import { closeHistory } from "@tiptap/pm/history"
import {
  CoreAdminContext,
  Form,
  required,
  ResourceContextProvider,
  useInput,
  useNotificationContext,
  type AuthProvider,
} from "ra-core"
import { useEffect, useState, type ComponentProps, type ReactNode } from "react"
import { useFormContext, type UseFormReturn } from "react-hook-form"
import { afterEach, describe, expect, it, vi } from "vitest"

import { keyMessage } from "@/api/error-envelope"
import type { ContentRefusal } from "@/bindings/ContentRefusal"
import { SidebarProvider, useSidebar } from "@/components/ui/sidebar"
import { LOADED_REVISION } from "@/data-provider/loaded-revision"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import {
  ConfirmedRefusalContext,
  type ConfirmedRefusal,
} from "@/resources/history/LoadedRevision"
import {
  ImageUploadError,
  type UploadedImage,
  type UploadImage,
} from "@/rich-text/extensions/pending-images"
import { renderHungarian } from "@/test/render"

import type { PreviewSite } from "./preview-sites"
import { SiteRichTextInput, UnreadRichTextGuard } from "./SiteRichTextInput"

/** The heading button of the toolbar, which changes the first block. */
const H2 = hu.editor.toolbar.heading.replace("%{level}", "2")

/** The toolbar's rule button, which makes any body hold something. */
const RULE = hu.editor.toolbar.rule

/** The form of the last mounted input, as the history panel reaches it. */
let form: UseFormReturn | undefined

/** Opens or closes the last mounted input, as `RecordBody` does while it
 * reads another version's body. */
let setReadOnly: ((readOnly: boolean) => void) | undefined

/**
 * The input, whose `readOnly` {@link setReadOnly} changes later.
 *
 * @param props - the input's own.
 */
function SwitchedInput(props: ComponentProps<typeof SiteRichTextInput>) {
  const [readOnly, setState] = useState(props.readOnly)
  useEffect(() => {
    setReadOnly = setState
  }, [])
  return <SiteRichTextInput {...props} readOnly={readOnly} />
}

/**
 * Hands the surrounding form to the test.
 *
 * @param props - `onForm`: takes the form after each render.
 */
function FormHandle({
  onForm,
}: {
  readonly onForm: (form: UseFormReturn) => void
}) {
  const context = useFormContext()
  useEffect(() => {
    onForm(context)
  })
  return null
}

/** Shows the keys of the notices, which the layout's own part translates. */
function Notices() {
  const { notifications } = useNotificationContext()
  return (
    <p data-testid="notices">
      {notifications.map(({ message }) => String(message)).join(" ")}
    </p>
  )
}

/** Shows the state of the layout's sidebar, which the kit's own part shows. */
function SidebarState() {
  return <p data-testid="sidebar-state">{useSidebar().state}</p>
}

/**
 * Loads a revision's body into the form after it was mounted, as
 * „Visszaállítás erre a változatra” does (`LoadedRevision.tsx`: a dirty
 * value that is validated at once; editor.md §12.4).
 *
 * @param value - the revision's `content`: its display copy, or `null` for a
 *   version without a body; `undefined` is „Betöltés visszavonása” of a
 *   form whose record has no body member.
 */
function loadRevisionBody(value: string | null | undefined): void {
  act(() => {
    form?.setValue("content", value, {
      shouldDirty: true,
      shouldValidate: true,
    })
  })
}

/**
 * Mounts a post form with the body editor and a save button.
 *
 * @param options - `stored`: the served body; `refusal`: why it was refused;
 *   `readOnly`, `uploadImage`: the input's props; `canAccess`: what the
 *   account may do, everything when left out; `before`: the inputs above the
 *   body, none when left out. The record is a post without a
 *   body member, as `PostResponse` is. The input stands in the layout's
 *   sidebar provider, as every screen does.
 * @returns the form's `onSubmit` stub.
 */
function mountInput({
  stored,
  refusal,
  readOnly,
  uploadImage,
  canAccess,
  before,
}: {
  readonly stored: string | null | undefined
  readonly refusal?: ContentRefusal
  readonly readOnly?: boolean
  readonly uploadImage?: UploadImage
  readonly canAccess?: AuthProvider["canAccess"]
  readonly before?: ReactNode
}) {
  const onSubmit = vi.fn()
  renderHungarian(
    <CoreAdminContext
      authProvider={
        canAccess === undefined ? undefined : ({ canAccess } as AuthProvider)
      }
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <SidebarProvider>
        <SidebarState />
        <Notices />
        <ResourceContextProvider value="posts">
          <Form record={{ id: 7, title: "Hír" }} onSubmit={onSubmit}>
            {before}
            <SwitchedInput
              source="content"
              label="resources.posts.fields.content"
              helperText="resources.posts.help.content"
              publicPage="post"
              stored={stored}
              refusal={refusal}
              readOnly={readOnly}
              uploadImage={uploadImage}
              measureImage={() => Promise.reject(new Error("no layout"))}
            />
            <FormHandle
              onForm={(context) => {
                form = context
              }}
            />
            <button type="submit">{hu.ra.action.save}</button>
          </Form>
        </ResourceContextProvider>
      </SidebarProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/**
 * Mounts a post form with the guard in the body editor's place, as the post
 * form has it while the stored body is read, and a save button.
 *
 * @returns the form's `onSubmit` stub.
 */
function mountGuard() {
  const onSubmit = vi.fn()
  renderHungarian(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <ResourceContextProvider value="posts">
        <Form record={{ id: 7, title: "Hír" }} onSubmit={onSubmit}>
          <UnreadRichTextGuard source="content" />
          <FormHandle
            onForm={(context) => {
              form = context
            }}
          />
          <button type="submit">{hu.ra.action.save}</button>
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/**
 * The edit page's answer to the history panel's question about revision 2,
 * whose body the server refused (research: DECISIONS R70 (D327)): the
 * editor chose „Betöltés üres tartalommal”.
 */
const CONFIRMED: ConfirmedRefusal = {
  record: { resource: "posts", id: 7 },
  revision: {
    revision_no: 2,
    fields: [
      { name: "title", value: "Hír", purged_ids: [] },
      {
        name: "content",
        value: "",
        purged_ids: [],
        refusal: "content_too_deep",
      },
    ],
  },
}

/** Serves another stored body to the input that {@link mountConfirmed} mounted. */
let serve: ((stored: string | undefined) => void) | undefined

/**
 * The body editor over a stored body that the test can read again, as the
 * „Tartalom” tab passes it (`RecordBody.tsx`).
 *
 * @param props - `initial`: the stored body that is served first.
 */
function ServedInput({ initial }: { readonly initial: string }) {
  const [stored, setStored] = useState<string | undefined>(initial)
  // A state setter keeps its identity, so handing it over once is enough.
  useEffect(() => {
    serve = setStored
  }, [])
  return (
    <SiteRichTextInput
      source="content"
      label="resources.posts.fields.content"
      helperText="resources.posts.help.content"
      publicPage="post"
      stored={stored}
    />
  )
}

/**
 * Mounts a post form with the body editor and a save button on an edit page
 * that keeps {@link CONFIRMED}.
 *
 * @param stored - the stored body that is served first.
 * @returns the form's `onSubmit` stub.
 */
function mountConfirmed(stored: string) {
  const onSubmit = vi.fn()
  renderHungarian(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <SidebarProvider>
        <ResourceContextProvider value="posts">
          <ConfirmedRefusalContext
            value={{ confirmed: CONFIRMED, confirm: () => undefined }}
          >
            <Form record={{ id: 7, title: "Hír" }} onSubmit={onSubmit}>
              <ServedInput initial={stored} />
              <FormHandle
                onForm={(context) => {
                  form = context
                }}
              />
              <button type="submit">{hu.ra.action.save}</button>
            </Form>
          </ConfirmedRefusalContext>
        </ResourceContextProvider>
      </SidebarProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/**
 * Loads a revision's body and its number into the form, as „Visszaállítás
 * erre a változatra” does (`LoadedRevision.tsx`).
 *
 * @param revisionNo - the revision's number, the save's `revert_of`.
 * @param value - the revision's `content`.
 */
function loadRevision(revisionNo: number, value: string): void {
  act(() => {
    form?.setValue("content", value, {
      shouldDirty: true,
      shouldValidate: true,
    })
    form?.setValue(LOADED_REVISION, revisionNo, {
      shouldDirty: true,
      shouldValidate: true,
    })
  })
}

/** The editing surface. */
const surface = () =>
  screen.findByRole("textbox", { name: hu.resources.posts.fields.content })

/** Presses the save button. */
const save = () =>
  userEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))

/**
 * The values of the form's one save.
 *
 * @param onSubmit - the form's stub.
 * @returns the saved values.
 */
async function saved(
  onSubmit: ReturnType<typeof mountInput>
): Promise<Record<string, unknown>> {
  await waitFor(() => {
    expect(onSubmit).toHaveBeenCalledTimes(1)
  })
  return onSubmit.mock.calls[0]?.[0] as Record<string, unknown>
}

/**
 * Turns the first block into a heading with the toolbar, once the body is
 * shown.
 */
async function changeBody(): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name: H2 }))
}

/**
 * Opens one of the body's two views.
 *
 * @param name - the view, by its key in `editor.preview`.
 */
const openView = (name: "edit" | "preview") =>
  userEvent.click(screen.getByRole("tab", { name: hu.editor.preview[name] }))

/**
 * What a screen reader calls the preview's frame.
 *
 * @param site - the site that it shows.
 */
const frameName = (site: PreviewSite) =>
  hu.editor.preview.frame.replace("%{site}", hu.editor.preview[site])

/**
 * What the preview shows as the coming site, its default, does.
 *
 * @returns the body's HTML in the frame's document.
 */
function previewed(): string | undefined {
  const frame = screen.getByTitle<HTMLIFrameElement>(frameName("frontend2"))
  return new DOMParser()
    .parseFromString(frame.srcdoc, "text/html")
    .querySelector(".content > div")?.innerHTML
}

describe("SiteRichTextInput", () => {
  it("shows the stored body under its label and help text, and saves no body unchanged", async () => {
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    const editor = await surface()
    expect(editor).toHaveTextContent("Régi hír")
    expect(editor).toHaveAttribute("contenteditable", "true")
    expect(editor).toHaveAccessibleDescription(hu.resources.posts.help.content)
    expect(
      screen.getByRole("toolbar", { name: hu.editor.toolbar.label })
    ).toBeVisible()
    await save()
    const values = await saved(onSubmit)
    expect(values.content).toBeUndefined()
    expect(values.title).toBe("Hír")
  })

  it("puts a changed body into the form as its stored HTML", async () => {
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    await changeBody()
    await save()
    expect((await saved(onSubmit)).content).toBe("<h2>Régi hír</h2>")
  })

  it("names what a loaded body would lose, and refuses a changed body over it", async () => {
    // editor.md §4.5: the load-time loss guard, noLegacyLoss.
    const onSubmit = mountInput({
      stored: '<p><span style="font-family: Arial">Régi hír</span></p>',
    })
    await surface()
    const banner = within(
      screen
        .getAllByRole("alert")
        .find((alert) => alert.textContent?.includes(hu.editor.loss.title)) ??
        document.body
    )
    expect(
      banner.getByText(
        hu.editor.loss.body.replace(
          "%{facts}",
          "<span>, span[style], span[style] font-family"
        )
      )
    ).toBeVisible()
    await changeBody()
    await save()
    expect(await screen.findByText(hu.editor.loss.blocked)).toBeVisible()
    expect(await surface()).toHaveAccessibleDescription(
      `${hu.resources.posts.help.content} ${hu.editor.loss.blocked}`
    )
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("saves the other fields of a post whose body would lose something, while the body is unchanged", async () => {
    const onSubmit = mountInput({
      stored: '<p><span style="font-family: Arial">Régi hír</span></p>',
    })
    await surface()
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("warns of a refused body, and asks before a new body replaces it", async () => {
    // ADR 0108 Q6; research: DECISIONS R69 (D325).
    const onSubmit = mountInput({ stored: "", refusal: "content_too_deep" })
    await surface()
    expect(screen.getByText(hu.editor.refused.title)).toBeVisible()
    expect(
      screen.getByText(
        hu.editor.refused.body.replace(
          "%{reason}",
          hu.editor.refused.content_too_deep
        )
      )
    ).toBeVisible()
    // Unchanged, the save keeps the stored body and asks nothing.
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
    onSubmit.mockClear()

    await changeBody()
    await save()
    expect(
      await screen.findByText(hu.editor.refused.confirm_required)
    ).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
    await userEvent.click(
      screen.getByRole("checkbox", { name: hu.editor.refused.confirm })
    )
    await waitFor(() => {
      expect(screen.queryByText(hu.editor.refused.confirm_required)).toBeNull()
    })
    await save()
    expect((await saved(onSubmit)).content).toBe("<h2></h2>")
  })

  it.each([
    ["content_too_large", hu.editor.refused.content_too_large],
    ["content_not_normalisable", hu.editor.refused.content_not_normalisable],
    ["invariant_violated", hu.editor.refused.invariant_violated],
  ] as const)("names the reason %s", async (refusal, reason) => {
    mountInput({ stored: "", refusal })
    await surface()
    expect(
      screen.getByText(hu.editor.refused.body.replace("%{reason}", reason))
    ).toBeVisible()
  })

  it("loads a version without a body as the empty body, which the save sends", async () => {
    // A revision's `content: null`: the first version, which the create
    // stored without a body.
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    expect(await surface()).toHaveTextContent("Régi hír")
    loadRevisionBody(null)
    await waitFor(async () => {
      expect((await surface()).textContent).toBe("")
    })
    await waitFor(() => {
      expect(form?.getValues("content")).toBe("<p></p>")
    })
    await save()
    expect((await saved(onSubmit)).content).toBe("<p></p>")
  })

  it("loads a revision's display copy in the editor's form, which the save sends", async () => {
    // editor.md §12.4: the copy is canonicalised before the save; this one
    // loses nothing, so the save goes through.
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    loadRevisionBody("<h3>Előző változat</h3>\n<p>szöveg</p>")
    await waitFor(async () => {
      expect(await surface()).toHaveTextContent("Előző változatszöveg")
    })
    await waitFor(() => {
      expect(form?.getValues("content")).toBe(
        "<h3>Előző változat</h3><p>szöveg</p>"
      )
    })
    await save()
    expect((await saved(onSubmit)).content).toBe(
      "<h3>Előző változat</h3><p>szöveg</p>"
    )
  })

  it("holds back the save of a revision whose display copy would lose something", async () => {
    // The loss guard of editor.md §4.5 covers a loaded copy too (§12.4).
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    loadRevisionBody(
      '<p><span style="font-family: Arial">Előző változat</span></p>'
    )
    expect(await screen.findByText(hu.editor.loss.title)).toBeVisible()
    await save()
    expect(await screen.findByText(hu.editor.loss.blocked)).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()

    // „Betöltés visszavonása” puts the record's value back, no body: the
    // stored body shows again, and the save keeps it.
    loadRevisionBody(undefined)
    await waitFor(async () => {
      expect(await surface()).toHaveTextContent("Régi hír")
    })
    await waitFor(() => {
      expect(screen.queryByText(hu.editor.loss.title)).toBeNull()
    })
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("warns of a version whose body came as an empty copy over a body that holds something, and asks before the save empties it", async () => {
    // editor.md §12.4, "As built": a version whose body was empty, such as
    // a page's version 1.
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    loadRevisionBody("")
    expect(await screen.findByText(hu.editor.empty_copy.title)).toBeVisible()
    expect(screen.getByText(hu.editor.empty_copy.body)).toBeVisible()
    await waitFor(() => {
      expect(form?.getValues("content")).toBe("<p></p>")
    })
    await save()
    expect(
      await screen.findByText(hu.editor.empty_copy.confirm_required)
    ).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
    await userEvent.click(
      screen.getByRole("checkbox", { name: hu.editor.empty_copy.confirm })
    )
    await waitFor(() => {
      expect(
        screen.queryByText(hu.editor.empty_copy.confirm_required)
      ).toBeNull()
    })
    await save()
    expect((await saved(onSubmit)).content).toBe("<p></p>")
  })

  it("takes the empty copy's question away once the body holds something, and after „Betöltés visszavonása”", async () => {
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    loadRevisionBody("")
    expect(await screen.findByText(hu.editor.empty_copy.title)).toBeVisible()
    await userEvent.click(screen.getByRole("button", { name: RULE }))
    await waitFor(() => {
      expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
    })
    await save()
    expect((await saved(onSubmit)).content).toMatch(/^<hr/)
    onSubmit.mockClear()

    loadRevisionBody("")
    expect(await screen.findByText(hu.editor.empty_copy.title)).toBeVisible()
    loadRevisionBody(undefined)
    await waitFor(async () => {
      expect(await surface()).toHaveTextContent("Régi hír")
    })
    expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("asks nothing of an empty copy over an empty body, which it leaves as it is", async () => {
    const onSubmit = mountInput({ stored: "" })
    await surface()
    loadRevisionBody("")
    await waitFor(() => {
      expect(form?.getValues("content")).toBeUndefined()
    })
    expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("asks nothing more of a refused version's empty copy once the history's question was confirmed, and saves the empty body", async () => {
    // "Mark it and warn before a revert" (research: DECISIONS R70 (D327)):
    // the panel's question was the warning before this save.
    const onSubmit = mountConfirmed("<p>Régi hír</p>")
    await surface()
    loadRevision(2, "")
    await waitFor(() => {
      expect(form?.getValues("content")).toBe("<p></p>")
    })
    expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
    await save()
    const values = await saved(onSubmit)
    expect(values.content).toBe("<p></p>")
    expect(values[LOADED_REVISION]).toBe(2)
    expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
  })

  it("asks the empty copy's question of another version's empty copy, and not once the refused version is loaded over it", async () => {
    // A version whose body was empty, such as a page's version 1, still
    // asks (research: DECISIONS R76 (D353)): the answer is only about
    // revision 2.
    const onSubmit = mountConfirmed("<p>Régi hír</p>")
    await surface()
    loadRevision(1, "")
    expect(await screen.findByText(hu.editor.empty_copy.title)).toBeVisible()
    await save()
    expect(
      await screen.findByText(hu.editor.empty_copy.confirm_required)
    ).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()

    loadRevision(2, "")
    await waitFor(() => {
      expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
    })
    await save()
    expect((await saved(onSubmit)).content).toBe("<p></p>")
  })

  it("asks the empty copy's question once the stored body is read again after the answer", async () => {
    // The panel asked about the body that was stored then; a new reading,
    // such as another editor's newer version, asks again, as for a tick.
    const onSubmit = mountConfirmed("<p>Régi hír</p>")
    await surface()
    loadRevision(2, "")
    await waitFor(() => {
      expect(form?.getValues("content")).toBe("<p></p>")
    })
    expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
    act(() => {
      serve?.(undefined)
    })
    act(() => {
      serve?.("<p>Máshol írt szöveg</p>")
    })
    expect(await screen.findByText(hu.editor.empty_copy.title)).toBeVisible()
    await save()
    expect(
      await screen.findByText(hu.editor.empty_copy.confirm_required)
    ).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
    await userEvent.click(
      screen.getByRole("checkbox", { name: hu.editor.empty_copy.confirm })
    )
    await save()
    expect((await saved(onSubmit)).content).toBe("<p></p>")
  })

  it.each([
    ["an empty copy", ""],
    ["a version without a body", null],
  ] as const)(
    "sends %s over a refused body as the empty body, after the refused body's question",
    async (_name, copy) => {
      // The refused body is not the empty document shown in its place, so
      // the version's empty body is a change, which D325's question covers.
      const onSubmit = mountInput({ stored: "", refusal: "content_too_large" })
      await surface()
      loadRevisionBody(copy)
      await waitFor(() => {
        expect(form?.getValues("content")).toBe("<p></p>")
      })
      // The refused body's question asks; the empty copy's does not.
      expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
      await save()
      expect(
        await screen.findByText(hu.editor.refused.confirm_required)
      ).toBeVisible()
      expect(onSubmit).not.toHaveBeenCalled()
      await userEvent.click(
        screen.getByRole("checkbox", { name: hu.editor.refused.confirm })
      )
      await save()
      expect((await saved(onSubmit)).content).toBe("<p></p>")
    }
  )

  it("refuses a loaded version's body while the stored body is read", async () => {
    // A version loaded while the body of a newer version of the record is
    // read: the editor compares it with the stored body only once that is
    // known.
    const onSubmit = mountInput({ stored: undefined })
    await surface()
    loadRevisionBody("<p>Előző változat</p>")
    await save()
    expect(await screen.findByText(hu.editor.unread.blocked)).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("stands in for the input with a guard that refuses a loaded body until the load is undone", async () => {
    const onSubmit = mountGuard()
    for (const copy of ["<p>Előző változat</p>", null]) {
      loadRevisionBody(copy)
      await save()
      expect(await screen.findByText(hu.editor.unread.blocked)).toBeVisible()
      expect(onSubmit).not.toHaveBeenCalled()
    }
    loadRevisionBody(undefined)
    await waitFor(() => {
      expect(screen.queryByText(hu.editor.unread.blocked)).toBeNull()
    })
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("shows its hint in an empty body only, and none while it is read only", async () => {
    const hint = (editor: HTMLElement) =>
      editor
        .querySelector("[data-placeholder]")
        ?.getAttribute("data-placeholder")
    const onSubmit = mountInput({ stored: "" })
    const empty = await surface()
    expect(hint(empty)).toBe(hu.editor.placeholder)
    expect(empty.firstElementChild).toHaveClass("is-editor-empty")
    // A hint is a decoration of the view, never a change of the body.
    expect(empty).toHaveTextContent("")
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("shows no hint over a body", async () => {
    mountInput({ stored: "<p>Régi hír</p>" })
    const filled = await surface()
    expect(filled.querySelector("[data-placeholder]")).toBeNull()
  })

  it("shows no hint in an empty body that is read only", async () => {
    mountInput({ stored: "", readOnly: true })
    const locked = await surface()
    expect(locked.querySelector("[data-placeholder]")).toBeNull()
  })

  it("shows a read-only body with its toolbar closed", async () => {
    mountInput({ stored: "<p>Régi hír</p>", readOnly: true })
    const editor = await surface()
    expect(editor).toHaveAttribute("contenteditable", "false")
    expect(screen.getByRole("button", { name: H2 })).toBeDisabled()
    expect(
      screen.getByRole("button", { name: hu.editor.toolbar.bold })
    ).toBeDisabled()
  })

  it("carries the class of the site's stylesheet on the content alone", async () => {
    mountInput({ stored: "<p>Régi hír</p>" })
    expect(await surface()).toHaveClass("vfg-content")
    expect(document.querySelectorAll(".vfg-content")).toHaveLength(1)
  })

  it("collapses the sidebar with „Teljes szélesség” and brings it back", async () => {
    mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    const sidebar = document.querySelector("[data-testid=sidebar-state]")
    const button = screen.getByRole("button", {
      name: hu.editor.toolbar.full_width,
    })
    expect(button).toHaveAttribute("aria-pressed", "false")
    expect(sidebar).toHaveTextContent("expanded")
    await userEvent.click(button)
    expect(button).toHaveAttribute("aria-pressed", "true")
    expect(sidebar).toHaveTextContent("collapsed")
    await userEvent.click(button)
    expect(button).toHaveAttribute("aria-pressed", "false")
    expect(sidebar).toHaveTextContent("expanded")
  })

  it("makes the text bold with Ctrl+B and leaves the sidebar alone, which the key switches outside the editor", async () => {
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    const content = await surface()
    const sidebar = screen.getByTestId("sidebar-state")
    act(() => {
      content.focus()
      ;(content as TiptapEditorHTMLElement).editor?.commands.selectAll()
    })
    await userEvent.keyboard("{Control>}b{/Control}")
    expect(content.querySelector("strong")).toHaveTextContent("Régi hír")
    expect(sidebar).toHaveTextContent("expanded")

    act(() => {
      screen.getByRole("button", { name: hu.ra.action.save }).focus()
    })
    await userEvent.keyboard("{Control>}b{/Control}")
    expect(sidebar).toHaveTextContent("collapsed")

    await save()
    expect((await saved(onSubmit)).content).toBe(
      "<p><strong>Régi hír</strong></p>"
    )
  })

  it("marks the surface as a phone's with „Telefonnézet”, also read only, and saves no body", async () => {
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>", readOnly: true })
    const content = await surface()
    const viewport = () =>
      content.closest("[data-vfg-viewport]")?.getAttribute("data-vfg-viewport")
    expect(viewport()).toBe("desktop")
    const button = screen.getByRole("button", {
      name: hu.editor.toolbar.phone,
    })
    expect(button).toBeEnabled()
    await userEvent.click(button)
    expect(button).toHaveAttribute("aria-pressed", "true")
    expect(viewport()).toBe("phone")
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })
})

describe("the „Előnézet” tab", () => {
  it("shows the stored body, and saves no body", async () => {
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    expect(screen.queryByTitle(frameName("frontend2"))).toBeNull()
    await openView("preview")
    expect(previewed()).toBe("<p>Régi hír</p>")
    // The editor stays, with its document and its undo steps, but unseen.
    expect(screen.queryByRole("toolbar")).toBeNull()
    expect(document.querySelectorAll(".vfg-content")).toHaveLength(1)
    await openView("edit")
    expect(screen.queryByTitle(frameName("frontend2"))).toBeNull()
    expect(await surface()).toHaveTextContent("Régi hír")
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("shows a change that is not saved yet, at once", async () => {
    mountInput({ stored: "<p>Régi hír</p>" })
    const content = await surface()
    const editor = (content as TiptapEditorHTMLElement).editor
    // The editor sends the first change to the form at once, and the next one
    // only a moment later, or when it loses the focus, which a bare click
    // does not take from it.
    act(() => {
      editor?.commands.insertContent("!")
      editor?.commands.insertContent("?")
      screen.getByRole("tab", { name: hu.editor.preview.preview }).click()
    })
    expect(previewed()).toBe("<p>Régi hír!?</p>")
  })

  it("shows a loaded version's body", async () => {
    mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    await openView("preview")
    loadRevisionBody("<p>Előző változat</p>")
    await waitFor(() => {
      expect(previewed()).toBe("<p>Előző változat</p>")
    })
  })

  it("shows a read-only body", async () => {
    mountInput({ stored: "<p>Régi hír</p>", readOnly: true })
    await surface()
    await openView("preview")
    expect(previewed()).toBe("<p>Régi hír</p>")
  })

  it.each([
    ["is read", undefined, hu.editor.preview.reading],
    ["is empty", "", hu.editor.preview.empty],
    ["is none", null, hu.editor.preview.empty],
  ])("says so while the stored body %s", async (_state, stored, message) => {
    mountInput({ stored })
    await surface()
    await openView("preview")
    expect(screen.getByText(message)).toBeVisible()
    expect(screen.queryByTitle(frameName("frontend2"))).toBeNull()
  })

  it("keeps the phone's width of the editing surface, and gives it back", async () => {
    mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    await userEvent.click(
      screen.getByRole("button", { name: hu.editor.toolbar.phone })
    )
    await openView("preview")
    expect(screen.getByTitle(frameName("frontend2"))).toHaveStyle({
      width: "500px",
    })
    await userEvent.click(
      screen.getByRole("button", {
        name: hu.editor.preview.desktop.replace("%{width}", "1280"),
      })
    )
    await openView("edit")
    expect(
      screen.getByRole("button", { name: hu.editor.toolbar.phone })
    ).toHaveAttribute("aria-pressed", "false")
  })

  it("shows the coming site first, and keeps the choice of the live one", async () => {
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    await surface()
    await openView("preview")
    expect(screen.getByTitle(frameName("frontend2"))).toBeVisible()
    const live = () =>
      screen.getByRole("button", { name: hu.editor.preview.angular })
    await userEvent.click(live())
    // The focus stays where it was, for the next key.
    expect(live()).toHaveFocus()
    expect(screen.queryByTitle(frameName("frontend2"))).toBeNull()
    expect(screen.getByTitle(frameName("angular"))).toHaveStyle({
      width: "1280px",
    })
    // The width and the site do not change each other.
    await userEvent.click(
      screen.getByRole("button", {
        name: hu.editor.preview.phone.replace("%{width}", "500"),
      })
    )
    expect(screen.getByTitle(frameName("angular"))).toHaveStyle({
      width: "500px",
    })
    await openView("edit")
    await openView("preview")
    expect(live()).toHaveAttribute("aria-pressed", "true")
    expect(screen.getByTitle(frameName("angular"))).toHaveStyle({
      width: "500px",
    })
    // How the body is seen is no change of the form.
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("gives way to the editor when the save refuses the body, each time", async () => {
    const onSubmit = mountInput({
      stored: '<p><span style="font-family: Arial">Régi hír</span></p>',
    })
    await surface()
    await changeBody()
    for (let attempt = 0; attempt < 2; attempt++) {
      await openView("preview")
      await save()
      const content = await surface()
      await waitFor(() => {
        expect(content).toHaveFocus()
      })
    }
    expect(onSubmit).not.toHaveBeenCalled()
  })
})

/**
 * The refusal of a body whose images lack their text.
 *
 * @param numbers - the images, as the message names them.
 */
const altRequired = (numbers: string) =>
  hu.editor.image.alt_required.replace("%{numbers}", numbers)

/** The style of every image that the editor stores. */
const IMAGE_STYLE =
  "display: block; height: auto; margin: 0 auto; max-width: 100%"

/**
 * An image of the library as the editor stores one.
 *
 * @param name - the file's name without its extension.
 * @param alt - its alternative text, none when left out.
 */
const image = (name: string, alt?: string) =>
  `<p><img src="/storage/uploads/${name}.jpg"${alt === undefined ? "" : ` alt="${alt}"`} style="${IMAGE_STYLE}"></p>`

/**
 * The badge of an image without an alternative text.
 *
 * @param number - the image's number.
 */
const badge = (number: number) =>
  within(screen.getByRole("group", { name: `${number}. kép` })).getByRole(
    "button",
    { name: hu.editor.image.alt_missing }
  )

/** The editor of the surface, for what the toolbar cannot do. */
const editorOf = async () =>
  ((await surface()) as TiptapEditorHTMLElement).editor!

/**
 * Gives an image of the body its text, through the badge's dialog.
 *
 * @param number - the image's number.
 * @param alt - the text.
 */
async function describeImage(number: number, alt: string): Promise<void> {
  const T = hu.editor.image
  const image = within(
    await screen.findByRole("group", { name: `${number}. kép` })
  )
  await userEvent.click(image.getByRole("button", { name: T.alt_missing }))
  await userEvent.type(await screen.findByLabelText(T.alt_label), alt)
  await userEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: hu.ra.action.save,
    })
  )
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
}

describe("an image without an alternative text", () => {
  const T = hu.editor.image

  /** A required title above the body, as both forms have one. */
  function TitleInput() {
    const { field } = useInput({ source: "title", validate: required() })
    return <input {...field} aria-label="Cím" />
  }

  it("holds back a changed body, names every such image and leads to the first", async () => {
    const onSubmit = mountInput({
      stored: `<p>Hír</p>${image("a", "Az udvar")}${image("b")}<p>x</p>${image("c", "")}`,
    })
    await surface()
    await changeBody()
    await save()
    // The same words as the server's, which names one image at a time.
    expect(T.alt_required).toContain(
      hu.errors.image_alt_missing
        .replace("%{index}.", "%{numbers}")
        .slice(0, -1)
    )
    expect(await screen.findByText(altRequired("2. és 3."))).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
    await waitFor(() => expect(badge(2)).toHaveFocus())
    expect(await surface()).toHaveAccessibleDescription(
      `${hu.resources.posts.help.content} ${altRequired("2. és 3.")}`
    )

    // The message follows the texts, one by one.
    await describeImage(2, "A díjazottak")
    expect(await screen.findByText(altRequired("3."))).toBeVisible()
    await save()
    await waitFor(() => expect(badge(3)).toHaveFocus())
    await describeImage(3, "A névsor")
    await waitFor(() =>
      expect(screen.queryByText(altRequired("3."))).toBeNull()
    )
    await save()
    // The cursor of a body that ends with an image is in its last text.
    expect((await saved(onSubmit)).content).toBe(
      `<p>Hír</p>${image("a", "Az udvar")}${image("b", "A díjazottak")}<h2>x</h2>${image("c", "A névsor")}`
    )
  })

  it("loads as it is stored and holds back no save that sends no body", async () => {
    // Imported images without a text (editor.md §9, "Images without alt").
    const stored = `<p>Hír</p>${image("a")}${image("b", " ")}`
    const onSubmit = mountInput({ stored, before: <TitleInput /> })
    await surface()
    expect(badge(1)).toBeVisible()
    expect(badge(2)).toBeVisible()
    expect(form?.getFieldState("content").isDirty).toBe(false)
    await userEvent.type(screen.getByLabelText("Cím"), " 2")
    await save()
    const values = await saved(onSubmit)
    expect(values.title).toBe("Hír 2")
    expect(values.content).toBeUndefined()
    onSubmit.mockClear()

    // Any change of the body makes the rule hold for every image in it.
    await changeBody()
    await save()
    expect(await screen.findByText(altRequired("1. és 2."))).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
    // Back to the stored body, no body is sent again.
    await changeBody()
    await waitFor(() => {
      expect(form?.getValues("content")).toBeUndefined()
    })
    await waitFor(() => {
      expect(screen.queryByText(altRequired("1. és 2."))).toBeNull()
    })
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("is asked for again after an undo, and no longer after a redo", async () => {
    const onSubmit = mountInput({ stored: `<p>Hír</p>${image("a")}` })
    await surface()
    await changeBody()
    const editor = await editorOf()
    // A step of its own, not one group with the heading.
    act(() => editor.view.dispatch(closeHistory(editor.state.tr)))
    await describeImage(1, "Az udvar")
    act(() => {
      editor.commands.undo()
    })
    await save()
    expect(await screen.findByText(altRequired("1."))).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
    act(() => {
      editor.commands.redo()
    })
    await save()
    expect((await saved(onSubmit)).content).toBe(
      `<h2>Hír</h2>${image("a", "Az udvar")}`
    )
  })

  it("can be described by an account without the media library", async () => {
    const onSubmit = mountInput({
      stored: `<p>Hír</p>${image("a")}`,
      canAccess: ({ resource }) => Promise.resolve(resource !== "media"),
    })
    await surface()
    await waitFor(() => {
      expect(
        screen.queryByRole("button", { name: hu.editor.toolbar.image })
      ).toBeNull()
    })
    await changeBody()
    await save()
    expect(await screen.findByText(altRequired("1."))).toBeVisible()
    await describeImage(1, "Az udvar")
    await save()
    expect((await saved(onSubmit)).content).toBe(
      `<h2>Hír</h2>${image("a", "Az udvar")}`
    )
  })

  it("leaves the focus in a refused field above, and in the field somebody types in", async () => {
    const onSubmit = mountInput({
      stored: `<p>Hír</p>${image("a")}`,
      before: <TitleInput />,
    })
    await surface()
    await changeBody()
    const title = screen.getByLabelText("Cím")
    await userEvent.clear(title)
    await save()
    expect(await screen.findByText(altRequired("1."))).toBeVisible()
    await waitFor(() => expect(title).toHaveFocus())
    // The checks that run while it is typed move nothing.
    await userEvent.type(title, "Hír")
    act(() => {
      form?.setValue("title", "Hírek", { shouldValidate: true })
      void form?.trigger("content")
    })
    await act(() => new Promise((resolve) => setTimeout(resolve)))
    expect(title).toHaveFocus()
    expect(screen.getByText(altRequired("1."))).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("has its buttons closed while the body is read only, and open again after it", async () => {
    mountInput({ stored: `<p>Hír</p>${image("a")}` })
    await surface()
    const buttons = () => {
      const inImage = within(screen.getByRole("group", { name: "1. kép" }))
      return [
        badge(1),
        inImage.getByRole("button", { name: T.alt_edit }),
        ...within(inImage.getByRole("group", { name: T.sizes })).getAllByRole(
          "button"
        ),
      ]
    }
    expect(buttons().length).toBeGreaterThan(2)
    for (const readOnly of [false, true, false]) {
      act(() => setReadOnly?.(readOnly))
      await waitFor(() => {
        for (const button of buttons()) {
          expect(button.hasAttribute("disabled")).toBe(readOnly)
        }
      })
    }
    // The switch itself is no change of the body.
    expect(form?.getValues("content")).toBeUndefined()
  })

  it("is led to from the preview", async () => {
    mountInput({ stored: `<p>Hír</p>${image("a")}` })
    await surface()
    await changeBody()
    await openView("preview")
    await save()
    await waitFor(() => expect(badge(1)).toHaveFocus())
  })

  it("is judged by the version that is loaded, not by the body shown before it", async () => {
    // The history loads and validates at once, before the editor has the
    // version's body (`LoadedRevision.tsx`).
    mountInput({ stored: `<p>Hír</p>${image("a")}` })
    await surface()
    loadRevisionBody(`<p>Régi</p>${image("a", "Az udvar")}`)
    await waitFor(async () => {
      expect(await surface()).toHaveTextContent("Régi")
    })
    expect(screen.queryByText(altRequired("1."))).toBeNull()
    loadRevisionBody(`<p>Régebbi</p>${image("b", "Az udvar")}${image("a")}`)
    expect(await screen.findByText(altRequired("2."))).toBeVisible()
  })

  it("is counted when there are more than the refusal names", async () => {
    mountInput({
      stored: `<p>Hír</p>${Array.from({ length: 13 }, () => image("a")).join("")}`,
    })
    await surface()
    await changeBody()
    await save()
    expect(
      await screen.findByText(
        T.alt_required_more
          .replace("%{numbers}", "1., 2., 3., 4., 5., 6., 7., 8., 9., 10.")
          .replace("%{count}", "3")
      )
    ).toBeVisible()
  })
})

describe("an image dropped into the body", () => {
  const T = hu.editor.image
  const PNG = new File(
    [new Uint8Array([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10])],
    "udvar.png",
    { type: "image/png" }
  )
  const IMAGE =
    '<p><img src="/storage/uploads/posts/7/udvar.png" width="700" height="525" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 700px"></p>'

  /** Mounts the input over a request that the test answers. */
  function mountUploads(canAccess?: AuthProvider["canAccess"]) {
    const requests: {
      readonly resolve: (image: UploadedImage) => void
      readonly reject: (error: Error) => void
    }[] = []
    const onSubmit = mountInput({
      stored: "<p>Régi hír</p>",
      canAccess,
      uploadImage: () =>
        new Promise((resolve, reject) => {
          requests.push({ resolve, reject })
        }),
    })
    return { onSubmit, requests }
  }

  /** Drops the image below the text: jsdom has no layout, so no position. */
  async function drop(): Promise<void> {
    const content = await surface()
    const editor = (content as TiptapEditorHTMLElement).editor
    vi.spyOn(editor!.view, "posAtCoords").mockReturnValue(null)
    const event = createEvent.drop(content, {
      dataTransfer: { files: [PNG], types: ["Files"], getData: () => "" },
    })
    fireEvent(content, event)
    expect(event.defaultPrevented).toBe(true)
  }

  it("holds back the save until it is stored, and then goes with it", async () => {
    const { onSubmit, requests } = mountUploads()
    await drop()
    expect(await screen.findByText(T.uploading)).toBeVisible()
    await waitFor(() => expect(requests).toHaveLength(1))
    // The body without the image is the stored one, and still no save goes:
    // it would leave the image out without a word.
    expect(form?.getValues("content")).toBeUndefined()
    await save()
    expect(await screen.findByText(T.upload_running)).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()

    requests[0]?.resolve({
      src: "/storage/uploads/posts/7/udvar.png",
      width: 1400,
      height: 1050,
    })
    await waitFor(() => {
      expect(form?.getValues("content")).toBe(`<p>Régi hír</p>${IMAGE}`)
    })
    // The upload's refusal goes, and the image's own takes its place, for
    // the library's image has no text yet.
    await waitFor(() => {
      expect(screen.queryByText(T.upload_running)).toBeNull()
    })
    expect(await screen.findByText(altRequired("1."))).toBeVisible()
    await save()
    expect(onSubmit).not.toHaveBeenCalled()
    await describeImage(1, "Az udvar")
    await save()
    expect((await saved(onSubmit)).content).toBe(
      `<p>Régi hír</p>${IMAGE.replace(' width="700"', ' alt="Az udvar" width="700"')}`
    )
  })

  it("that failed says why, holds back nothing and is in no save", async () => {
    const { onSubmit, requests } = mountUploads()
    await drop()
    await waitFor(() => expect(requests).toHaveLength(1))
    await save()
    expect(await screen.findByText(T.upload_running)).toBeVisible()
    requests[0]?.reject(
      new ImageUploadError(
        keyMessage("errors.image_corrupt", { format: "PNG" })
      )
    )
    expect(
      await screen.findByText(
        hu.errors.image_corrupt.replace("%{format}", "PNG")
      )
    ).toBeVisible()
    await waitFor(() => {
      expect(screen.queryByText(T.upload_running)).toBeNull()
    })
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("is refused at once for an account without the media library", async () => {
    const canAccess = vi.fn<NonNullable<AuthProvider["canAccess"]>>(
      ({ resource }) => Promise.resolve(resource !== "media")
    )
    const { onSubmit, requests } = mountUploads(canAccess)
    await surface()
    await waitFor(() => {
      expect(canAccess).toHaveBeenCalledWith(
        expect.objectContaining({ resource: "media", action: "list" })
      )
    })
    // The answer reaches the editor with the next render.
    await act(() => new Promise((resolve) => setTimeout(resolve)))
    await drop()
    expect(screen.getByTestId("notices")).toHaveTextContent(
      "editor.image.no_permission"
    )
    expect(screen.queryByText(T.uploading)).toBeNull()
    expect(requests).toEqual([])
    // Nor is the button there, whose files take the same path.
    expect(
      screen.queryByRole("button", { name: hu.editor.toolbar.image })
    ).toBeNull()
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })

  it("is refused with a notice before the record's first save", async () => {
    const onSubmit = mountInput({ stored: "<p>Régi hír</p>" })
    await drop()
    expect(screen.getByTestId("notices")).toHaveTextContent(
      "editor.image.after_first_save"
    )
    expect(screen.queryByText(T.uploading)).toBeNull()
    await save()
    expect((await saved(onSubmit)).content).toBeUndefined()
  })
})

describe("a change right before a save", () => {
  // Nothing here depends on the speed of the machine: the clock stands still,
  // so whatever waits for a moment to pass waits for good.
  afterEach(() => {
    vi.useRealTimers()
  })

  /** Lets everything happen that waits for no moment to pass. */
  const settle = () => act(() => vi.advanceTimersByTimeAsync(0))

  /** A button of its own that saves the form, as „Mentés így is” does. */
  function OwnSaveButton({
    onSave,
  }: {
    readonly onSave: (values: Record<string, unknown>) => void
  }) {
    const { handleSubmit } = useFormContext()
    return (
      <button type="button" onClick={() => void handleSubmit(onSave)()}>
        Más mentés
      </button>
    )
  }

  /** Every way to save, none of which moves the focus here. */
  const WAYS: readonly (readonly [string, () => void])[] = [
    [
      "the save button",
      () => {
        fireEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))
      },
    ],
    [
      "Enter in a field",
      () => {
        fireEvent.submit(
          screen
            .getByRole("button", { name: hu.ra.action.save })
            .closest("form")!
        )
      },
    ],
    [
      "a button that is no submit button",
      () => {
        fireEvent.click(screen.getByRole("button", { name: "Más mentés" }))
      },
    ],
  ]

  /**
   * Mounts a stored body and stops the clock.
   *
   * @param stored - the body.
   * @returns the stub that takes the values of a save, and the editor.
   */
  async function mountStopped(stored: string) {
    const save = vi.fn<(values: Record<string, unknown>) => void>()
    const onSubmit = mountInput({
      stored,
      before: <OwnSaveButton onSave={(values) => save(values)} />,
    })
    onSubmit.mockImplementation((values: Record<string, unknown>) =>
      save(values)
    )
    const editor = await editorOf()
    vi.useFakeTimers()
    return { save, editor }
  }

  it.each(WAYS)(
    "is in the save by %s, when the badge that had the focus went with it",
    async (_name, saveNow) => {
      const { save, editor } = await mountStopped(`<p>Hír</p>${image("a")}`)
      act(() => {
        editor.commands.insertContentAt(1, "Új ")
      })
      saveNow()
      await settle()
      expect(save).not.toHaveBeenCalled()
      const missing = badge(1)
      expect(missing).toHaveFocus()
      // The image's text, as a redo gives it.
      act(() => {
        editor.commands.command(({ tr }) => {
          tr.setNodeAttribute(tr.doc.child(0).nodeSize, "alt", "Az udvar")
          return true
        })
      })
      await settle()
      expect(missing).not.toBeInTheDocument()
      // The focus stays with the image.
      expect(
        screen.getByRole("button", { name: hu.editor.image.alt_edit })
      ).toHaveFocus()
      saveNow()
      await settle()
      expect(save).toHaveBeenCalledOnce()
      expect(save.mock.calls[0]?.[0].content).toBe(
        `<p>Új Hír</p>${image("a", "Az udvar")}`
      )
    }
  )

  it.each(WAYS)(
    "is in the save by %s, while the text it was typed into keeps the focus",
    async (_name, saveNow) => {
      const { save, editor } = await mountStopped("<p>Hír</p>")
      act(() => editor.view.focus())
      for (const letter of "ek!") {
        act(() => {
          editor.commands.insertContent(letter)
        })
      }
      saveNow()
      await settle()
      expect(editor.view.dom).toHaveFocus()
      expect(save).toHaveBeenCalledOnce()
      expect(save.mock.calls[0]?.[0].content).toBe("<p>Hírek!</p>")
    }
  )

  it("is what the preview shows and what the form counts as unsaved", async () => {
    const { editor } = await mountStopped("<p>Hír</p>")
    act(() => editor.view.focus())
    for (const letter of "ek") {
      act(() => {
        editor.commands.insertContent(letter)
      })
      expect(form?.getFieldState("content").isDirty).toBe(true)
    }
    fireEvent.click(
      screen.getByRole("tab", { name: hu.editor.preview.preview })
    )
    await settle()
    expect(previewed()).toBe("<p>Hírek</p>")
  })
})
