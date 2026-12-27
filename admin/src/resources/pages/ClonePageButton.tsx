/**
 * „Másolat készítése” of a page (Clone; parity PAGE-01; ADR 0018 §2.4): a
 * button on each row of the „Oldalak” list, as backend1's Clone was, that
 * copies the stored page and opens the copy's edit form at once.
 *
 * The server makes the copy from the stored page: its title, internal note,
 * content and SEO description, hidden, with the source's slug and the first
 * free number (`domain::slug::clone_slug`). So the button sends no values and
 * asks nothing first: a copy changes no page that exists, and the editor
 * lands on it, where the notice says that it is hidden and under which
 * URL-név.
 *
 * Every copy is another page, so one press makes one, however often the button
 * is pressed before the copy's edit form is there (`usePressOnce`): the list
 * stays on the screen until then.
 *
 * A copy is a create (ADR 0007 §4), so the button shows only to an account
 * that the access map offers `create` on the pages, as the server lets in
 * only `edit pages`. A refusal, such as `404 not_found` for a page that was
 * moved to the trash meanwhile, `409 page.clone_slug_taken`, a `422` on
 * `content` for a source body that came in another way and that the
 * sanitiser refuses, whose sizes show as sizes (`displayParams`), or
 * `503 server_busy` when that body gets no turn at the sanitiser, is a
 * notification in Hungarian, and the list stays.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query"
import { Copy } from "lucide-react"
import {
  useDataProvider,
  useNotify,
  useRecordContext,
  useRedirect,
  type Identifier,
  type RaRecord,
} from "ra-core"

import { ResourceAccessGate } from "@/auth/access-buttons"
import type { PageResponse } from "@/bindings/PageResponse"
import { Button } from "@/components/ui/button"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT, type MessageKey } from "@/i18n/keys"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"
import { usePressOnce } from "@/resources/use-press-once"

import { PAGES_RESOURCE } from "./page-handlers"

/** The button's label, ra-core's own name of the action. */
const CLONE = "ra.action.clone" satisfies MessageKey

/** The notice after a copy, with the copy's slug. */
const CLONED = "resources.pages.cloned" satisfies MessageKey

/**
 * The button itself, for an account that may create pages.
 *
 * @param props.page - the stored page of the row.
 * @returns the button, disabled from the press until the copy's form is there.
 */
function CloneButton({ page }: { readonly page: PageResponse }) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const notifyRejection = useNotifyRejection()
  const redirect = useRedirect()
  const { isClosed, press } = usePressOnce()
  const { mutate: copy } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: async (id: Identifier) => {
      const { data } = await dataProvider.clone(PAGES_RESOURCE, { id })
      return data
    },
    onSuccess: (copied: Partial<RaRecord>) => {
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      if (copied.id === undefined) {
        return
      }
      // The list holds one more page; the history panels are the copy's own.
      void queryClient.invalidateQueries({
        queryKey: [PAGES_RESOURCE, "getList"],
      })
      notify(CLONED, {
        type: "success",
        messageArgs: { slug: String(copied.slug) },
      })
    },
    onError: notifyRejection,
  })

  return (
    <Button
      type="button"
      variant="outline"
      disabled={isClosed}
      onClick={() => {
        press((end) => {
          // The copy's edit form opens only while the list is on screen: the
          // callbacks of `mutate` are dropped once the button unmounts, so an
          // editor who went elsewhere meanwhile stays there (the notice still
          // says that the copy was made).
          copy(page.id, {
            onSuccess: ({ id }: Partial<RaRecord>) => {
              if (id !== undefined) {
                redirect("edit", PAGES_RESOURCE, id)
              }
            },
            // After `onSuccess`, and in the same event.
            onSettled: (_copied, error) => {
              end(error)
            },
          })
        })
      }}
    >
      <Copy aria-hidden />
      {t(CLONE)}
    </Button>
  )
}

/**
 * „Másolat készítése” for the page of the surrounding record context.
 *
 * @returns the button for an account that may create pages; nothing while
 *   the access question is open, when the answer is no, and before the page
 *   is read.
 */
export function ClonePageButton() {
  const page = useRecordContext<PageResponse>()
  if (page === undefined) {
    return null
  }
  return (
    <ResourceAccessGate action="create" resource={PAGES_RESOURCE}>
      <CloneButton page={page} />
    </ResourceAccessGate>
  )
}
