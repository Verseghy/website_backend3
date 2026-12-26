/**
 * The post's address on the public website, on the post form's „Közzététel”
 * tab (parity POS-H06, POS-H07, MEDIA-03; ADR 0018 §1.5), as the old admin's
 * „Publish” tab had it.
 *
 * - A draft shows its preview link, with which the public site shows the
 *   draft without a sign-in, and „Előnézeti link másolása”. A published post
 *   shows its public link, and „Link másolása” (a „link”, because „cím” is
 *   also the post's title on this form).
 * - A draft without an author has no link yet: the public site cannot show
 *   its preview, so the copy button is disabled under a hint until an author
 *   is saved (public-api.md O-6, as the maintainer answered it: research:
 *   DECISIONS R9 (D14)).
 * - „Előnézeti link újragenerálása” gives a draft a new token, which ends its
 *   old link, after a question that says so. Every editor of the post may,
 *   writers included (ADR 0018 §1.2); the server refuses a post that was
 *   published meanwhile (`post.not_draft`), and the form then reads the post
 *   again.
 * - The address is the stored post's, which the server reads
 *   (`GET /api/admin/posts/{id}/link`): the form's switches count after the
 *   save, and a hint says so while they differ. The link is asked only here,
 *   never with the list, and kept only while the form is open, because
 *   whoever holds it reads the draft.
 * - A new post has no address until its first save.
 */
import {
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query"
import { Copy, RefreshCw } from "lucide-react"
import {
  HttpError,
  useDataProvider,
  useNotify,
  useRecordContext,
} from "ra-core"
import { useId, useState } from "react"
import { useWatch } from "react-hook-form"

import { parseErrorEnvelope } from "@/api/error-envelope"
import type { PostLinkResponse } from "@/bindings/PostLinkResponse"
import type { PostResponse } from "@/bindings/PostResponse"
import { Confirm } from "@/components/admin/confirm"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT, type MessageKey } from "@/i18n/keys"
import { useRefreshHistory } from "@/resources/history/history-queries"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"
import { usePressOnce } from "@/resources/use-press-once"

import { POSTS_RESOURCE } from "./post-handlers"

/**
 * The button, the question's title and its confirmation (ADR 0018 §1.5,
 * "Admin actions").
 */
const REGENERATE = "resources.posts.link.regenerate" satisfies MessageKey

/** What the question says a new link does. */
const REGENERATE_ASK =
  "resources.posts.link.regenerate_ask" satisfies MessageKey

/** The notification of a new link. */
const REGENERATED = "resources.posts.link.regenerated" satisfies MessageKey

/**
 * The query key of a post's link. It holds the stored state that the link
 * follows, so a save that publishes the post or gives it its first author
 * asks again.
 *
 * @param post - the stored post.
 * @returns the key.
 */
function linkKey({ id, published, author_id }: PostResponse) {
  return [POSTS_RESOURCE, "link", id, published, author_id !== null] as const
}

/**
 * Reads a data-provider answer of a link: ra-core answers a call that ended
 * in a sign-out with `{ data: {} }`.
 *
 * @param data - the `data` of the answer.
 * @returns the link, or `null` for that empty answer.
 */
function answered(data: Partial<PostLinkResponse>): PostLinkResponse | null {
  const { kind, url } = data
  return kind === undefined || url === undefined ? null : { kind, url }
}

/**
 * The stored post's link, while the form is open.
 *
 * @param post - the stored post.
 * @returns react-query's answer: the link, `null` after a sign-out.
 */
function usePostLink(post: PostResponse) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  return useQuery({
    queryKey: linkKey(post),
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getPostLink(POSTS_RESOURCE, {
        id: post.id,
        signal,
      })
      return answered(data)
    },
    // A failure is shown at once: a post that went to the trash stays gone.
    retry: false,
    // Kept only while the form shows it: whoever holds a draft's link reads
    // the draft.
    gcTime: 0,
    // Without a network it fails at once, as any other request.
    networkMode: "always",
  })
}

/**
 * Puts a draft's new link in the place of the old one in the form that shows
 * the post now: the one that asked for it, or one that was opened since.
 *
 * Without such a form it goes nowhere: `setQueryData` would make the query
 * anew, and keep the link for react-query's five minutes.
 *
 * @param queryClient - ra-core's query client.
 * @param post - the draft, as the form that asked for the link had it.
 * @param link - the new link.
 */
async function showNewLink(
  queryClient: QueryClient,
  post: PostResponse,
  link: PostLinkResponse
): Promise<void> {
  const filters = { queryKey: linkKey(post), exact: true }
  // A form that was opened just now may still be reading the link, and the
  // server may have read the old one: that answer must not come after this one.
  await queryClient.cancelQueries(filters)
  if (queryClient.getQueryCache().find(filters)?.isActive()) {
    queryClient.setQueryData(filters.queryKey, link)
  }
}

/**
 * The address, with its copy button and what the copy did.
 *
 * @param props.link - the stored post's link.
 * @returns the field, or a disabled copy button under the hint of a draft
 *   without an author.
 */
function LinkField({ link }: { readonly link: PostLinkResponse }) {
  const t = useT()
  const id = useId()
  const helpId = useId()
  const [copy, setCopy] = useState<{
    readonly url: string
    readonly outcome: "copied" | "copy_failed"
  }>()
  const isPreview = link.kind === "preview"
  const label = isPreview
    ? "resources.posts.link.preview"
    : "resources.posts.link.public"
  const button = isPreview
    ? "resources.posts.link.copy_preview"
    : "resources.posts.link.copy_public"
  const help =
    link.url === null
      ? "resources.posts.link.needs_author"
      : isPreview
        ? "resources.posts.link.preview_help"
        : "resources.posts.link.public_help"
  const { url } = link

  async function copyLink(text: string) {
    try {
      // Missing outside a secure context, and refused without permission:
      // both end in the catch, and the link can be copied by hand.
      await navigator.clipboard.writeText(text)
      setCopy({ url: text, outcome: "copied" })
    } catch {
      setCopy({ url: text, outcome: "copy_failed" })
    }
  }

  return (
    <div className="flex flex-col gap-2">
      <Label htmlFor={url === null ? undefined : id}>{t(label)}</Label>
      <div className="flex flex-wrap gap-2">
        {url === null ? null : (
          <Input
            id={id}
            className="min-w-0 flex-1"
            readOnly
            value={url}
            aria-describedby={helpId}
            onFocus={(event) => {
              event.currentTarget.select()
            }}
          />
        )}
        <Button
          type="button"
          variant="outline"
          disabled={url === null}
          aria-describedby={helpId}
          onClick={() => {
            if (url !== null) {
              void copyLink(url)
            }
          }}
        >
          <Copy aria-hidden />
          {t(button)}
        </Button>
      </div>
      <p id={helpId} className="text-sm text-muted-foreground">
        {t(help)}
      </p>
      {/* Always there: a screen reader announces only a change inside it. A
          new link forgets what the copy of the old one did. */}
      <p role="status" className="text-sm">
        {copy === undefined || copy.url !== url
          ? null
          : t(`resources.posts.link.${copy.outcome}`)}
      </p>
    </div>
  )
}

/**
 * „Előnézeti link újragenerálása” of a stored draft, with its question.
 *
 * @param props.post - the stored draft.
 * @returns the button and its dialog.
 */
function RegenerateButton({ post }: { readonly post: PostResponse }) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const notifyRejection = useNotifyRejection()
  const refreshHistory = useRefreshHistory()
  const [isOpen, setIsOpen] = useState(false)
  const { isClosed, press } = usePressOnce()
  const { mutate: regenerate } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    // The new link goes to the query, which the form's end forgets, and never
    // into the mutation cache: the result says only whether there is one.
    mutationFn: async () => {
      const { data } = await dataProvider.regeneratePreviewToken(
        POSTS_RESOURCE,
        { id: post.id }
      )
      const link = answered(data)
      if (link !== null) {
        await showNewLink(queryClient, post, link)
      }
      return link !== null
    },
    onSuccess: (isRenewed) => {
      setIsOpen(false)
      if (!isRenewed) {
        return
      }
      // The edit page shows the post's activity, where the entry is.
      refreshHistory({ resource: POSTS_RESOURCE, id: post.id })
      notify(REGENERATED, { type: "success" })
    },
    onError: (error) => {
      setIsOpen(false)
      notifyRejection(error)
      const code =
        error instanceof HttpError
          ? parseErrorEnvelope(error.body)?.error
          : undefined
      if (code === "post.not_draft") {
        // Published meanwhile: the form shows the stored post, and its
        // address with it.
        void queryClient.invalidateQueries({
          queryKey: [POSTS_RESOURCE, "getOne"],
        })
      }
    },
  })

  return (
    <>
      <div>
        <Button
          type="button"
          variant="outline"
          onClick={() => {
            setIsOpen(true)
          }}
        >
          <RefreshCw aria-hidden />
          {t(REGENERATE)}
        </Button>
      </div>
      <Confirm
        isOpen={isOpen}
        title={REGENERATE}
        content={REGENERATE_ASK}
        confirm={REGENERATE}
        confirmColor="warning"
        ConfirmIcon={RefreshCw}
        loading={isClosed}
        onClose={() => {
          // The answer would be lost with the dialog.
          if (!isClosed) {
            setIsOpen(false)
          }
        }}
        onConfirm={() => {
          // A dialog that is closed fades out, and its button with it.
          if (!isOpen) {
            return
          }
          press((end) => {
            regenerate(undefined, {
              onSettled: (_isRenewed, error) => {
                end(error)
              },
            })
          })
        }}
      />
    </>
  )
}

/**
 * The link of a stored post, with the hint that the form's unsaved switches
 * do not count yet.
 *
 * @param props.post - the stored post.
 * @returns the link and, for a draft, its regeneration.
 */
function StoredPostLink({ post }: { readonly post: PostResponse }) {
  const t = useT()
  const { data: link, isError } = usePostLink(post)
  const published: unknown = useWatch({ name: "published" })
  const authorId: unknown = useWatch({ name: "author_id" })
  // Only what the link follows: the state, and whether there is an author.
  const hasAuthor = authorId !== null && authorId !== undefined
  const changed =
    published !== post.published || hasAuthor !== (post.author_id !== null)
  if (isError) {
    return (
      <p className="text-sm text-destructive">
        {t("resources.posts.link.load_failed")}
      </p>
    )
  }
  if (link === undefined || link === null) {
    return null
  }
  return (
    <div className="flex flex-col gap-3">
      <LinkField link={link} />
      {changed ? (
        <p className="text-sm">{t("resources.posts.link.saved_state")}</p>
      ) : null}
      {link.kind === "preview" ? <RegenerateButton post={post} /> : null}
    </div>
  )
}

/**
 * The post's address on the „Közzététel” tab.
 *
 * @returns the stored post's link, or the hint of a new post.
 */
export function PostLink() {
  const t = useT()
  const post = useRecordContext<PostResponse>()
  return (
    <section className="flex flex-col gap-3 border-t pt-4">
      {post?.id === undefined ? (
        <p className="text-sm text-muted-foreground">
          {t("resources.posts.link.after_save")}
        </p>
      ) : (
        <StoredPostLink post={post} />
      )}
    </section>
  )
}
