/**
 * The dashboard's card of the drafts that wait for somebody to publish them
 * (ADR 0019 §6; parity NEW-12): how many there are, and the oldest ones, each
 * with a link to its edit page, where „Közzététel” is.
 *
 * The server sends it only to an account that may both edit and publish posts,
 * so every link here opens for whoever sees it.
 */
import { LinkBase, useCreatePath } from "ra-core"

import type { WaitingDraftResponse } from "@/bindings/WaitingDraftResponse"
import type { WaitingDraftsResponse } from "@/bindings/WaitingDraftsResponse"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { formatInstant } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { filterSearch } from "@/resources/list-link"
import {
  POSTS_RESOURCE,
  PUBLISHED_FILTER,
} from "@/resources/posts/post-handlers"

/**
 * One draft: its title, which opens its edit page, over its author and the
 * time when it was created.
 *
 * @param props.draft - the draft.
 * @returns the list item.
 */
function DraftItem({ draft }: { readonly draft: WaitingDraftResponse }) {
  const t = useT()
  const createPath = useCreatePath()
  const created = t("dashboard.drafts.created", {
    date: formatInstant(draft.created_at),
  })
  return (
    <li className="flex flex-col py-2">
      <LinkBase
        to={createPath({
          resource: POSTS_RESOURCE,
          type: "edit",
          id: draft.id,
        })}
        className="self-start font-medium wrap-anywhere underline underline-offset-4 hover:no-underline"
      >
        {draft.title}
      </LinkBase>
      <span className="wrap-anywhere text-muted-foreground">
        {draft.author_name === null
          ? created
          : t("dashboard.drafts.author_and_created", {
              author: draft.author_name,
              created,
            })}
      </span>
    </li>
  )
}

/** Props of {@link WaitingDrafts}. */
export interface WaitingDraftsProps {
  /** The section, as the server answered it. */
  readonly drafts: WaitingDraftsResponse
}

/**
 * The card of the waiting drafts.
 *
 * @param props - see {@link WaitingDraftsProps}.
 * @returns the card, which says so when no draft waits.
 */
export function WaitingDrafts({ drafts }: WaitingDraftsProps) {
  const t = useT()
  const createPath = useCreatePath()
  const { total, oldest } = drafts
  const allDrafts = `${createPath({
    resource: POSTS_RESOURCE,
    type: "list",
  })}${filterSearch({ [PUBLISHED_FILTER]: false })}`
  return (
    <Card data-testid="waiting-drafts">
      <CardHeader>
        <CardTitle>
          <h2>{t("dashboard.drafts.title")}</h2>
        </CardTitle>
        <CardDescription>
          {total === 0
            ? t("dashboard.drafts.none")
            : t("dashboard.drafts.count", { smart_count: total })}
        </CardDescription>
      </CardHeader>
      {total === 0 ? null : (
        <CardContent>
          <ul className="divide-y">
            {oldest.map((draft) => (
              <DraftItem key={draft.id} draft={draft} />
            ))}
          </ul>
          <LinkBase
            to={allDrafts}
            className="self-start underline underline-offset-4 hover:no-underline"
          >
            {t("dashboard.drafts.all")}
          </LinkBase>
        </CardContent>
      )}
    </Card>
  )
}
