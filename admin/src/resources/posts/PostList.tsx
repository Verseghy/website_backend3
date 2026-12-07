/**
 * The „Bejegyzések” list (parity POS-L01 to POS-L03; SHR-02, SHR-03, SHR-04):
 * the live posts, drafts included, the latest first and the drafts without a
 * date last (`domain::posts::LIST`).
 *
 * The search box covers the titles and the authors' names. The „Piszkozat”
 * button beside it lists the drafts only.
 *
 * A row opens the post's page; so does its title, a link that the keyboard
 * reaches. A long title or author's name is cut to about 40 characters
 * (SHR-05); the post's page shows it whole. The forms, publishing and the
 * trash come with their own slices.
 */
import {
  LinkBase,
  useCreatePath,
  useListContext,
  type SortPayload,
} from "ra-core"
import type { MouseEvent } from "react"

import type { PostResponse } from "@/bindings/PostResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { Button } from "@/components/ui/button"
import { SEARCH_PARAM } from "@/data-provider/list-contract"
import { useT } from "@/i18n/keys"
import { cn } from "@/lib/utils"
import { LabelColorField } from "@/resources/labels/LabelColorField"
import { ResourceList } from "@/resources/ResourceList"

import { PostDate, PostFeatured, PostState, PostThumbnail } from "./post-fields"
import { POSTS_RESOURCE, PUBLISHED_FILTER } from "./post-handlers"

/**
 * The posts' default order: the latest first, as the server orders them when
 * a request names no sort (`domain::posts::LIST`).
 */
const POST_LIST_SORT: SortPayload = { field: "date", order: "DESC" }

/**
 * The „Piszkozat” filter: a button that lists only the drafts while it is
 * pressed (`published=false`), and every post when it is not.
 *
 * Not the kit's `ToggleFilterButton`: that is a submit button, so its click
 * would also submit the filter form that it stands in, with the filters of
 * before the click, and it does not tell a screen reader that it is pressed.
 *
 * @param props.source - the filter's name.
 * @param props.alwaysOn - read by the kit's filter form, from the element.
 * @returns the button.
 */
function DraftFilter({
  source,
}: {
  readonly source: typeof PUBLISHED_FILTER
  readonly alwaysOn: true
}) {
  const t = useT()
  const { filterValues, setFilters } = useListContext()
  const { [source]: published, ...others } = filterValues as Record<
    string,
    unknown
  >
  const pressed = published === false
  return (
    <Button
      type="button"
      variant={pressed ? "default" : "outline"}
      aria-pressed={pressed}
      onClick={() => {
        setFilters(pressed ? others : { ...others, [source]: false })
      }}
    >
      {t("enums.post_state.draft")}
    </Button>
  )
}

/** Cuts a long text to about 40 characters, on one line (SHR-05). */
const CUT_TEXT = "block max-w-[40ch] truncate"

/** The posts' filters, always in view. */
const POST_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <DraftFilter key={PUBLISHED_FILTER} source={PUBLISHED_FILTER} alwaysOn />,
]

/**
 * A post's title, linking to its page.
 *
 * @param props.post - the post.
 * @returns the link.
 */
function PostTitleLink({ post }: { readonly post: PostResponse }) {
  const createPath = useCreatePath()
  return (
    <LinkBase
      to={createPath({ resource: POSTS_RESOURCE, type: "show", id: post.id })}
      title={post.title}
      className={cn(CUT_TEXT, "underline-offset-4 hover:underline")}
      // The row's own click would open the page a second time.
      onClick={(event: MouseEvent) => {
        event.stopPropagation()
      }}
    >
      {post.title}
    </LinkBase>
  )
}

/**
 * The list screen of the `posts` resource.
 *
 * @returns the list page.
 */
export function PostList() {
  return (
    <ResourceList<PostResponse>
      sort={POST_LIST_SORT}
      filters={POST_LIST_FILTERS}
    >
      <DataTable<PostResponse> bulkActionButtons={false}>
        <DataTable.Col<PostResponse>
          source="title"
          render={(post) => <PostTitleLink post={post} />}
        />
        <DataTable.Col<PostResponse> source="color">
          <LabelColorField />
        </DataTable.Col>
        <DataTable.Col<PostResponse>
          source="index_image"
          render={(post) => <PostThumbnail post={post} />}
        />
        <DataTable.Col<PostResponse>
          source="author_name"
          render={({ author_name: name }) =>
            name === null ? null : (
              <span title={name} className={CUT_TEXT}>
                {name}
              </span>
            )
          }
        />
        <DataTable.Col<PostResponse>
          source="featured"
          render={(post) => <PostFeatured post={post} />}
        />
        <DataTable.Col<PostResponse>
          source="date"
          render={(post) => <PostDate post={post} />}
        />
        <DataTable.Col<PostResponse>
          source="published"
          render={(post) => <PostState post={post} />}
        />
      </DataTable>
    </ResourceList>
  )
}
