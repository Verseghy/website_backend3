/**
 * The „Bejegyzések” list (parity POS-L01 to POS-L03; SHR-02, SHR-03, SHR-04):
 * the live posts, drafts included, the latest first and the drafts without a
 * date last (`domain::posts::LIST`).
 *
 * The search box covers the titles and the authors' names. The „Piszkozat”
 * button beside it lists the drafts only.
 *
 * A row opens the post's page; so does its title, a link that the keyboard
 * reaches. A draft's row has „Szerkesztés”, which opens its form. A title or
 * author's name longer than 40 characters is cut (SHR-05); the post's page
 * shows it whole.
 *
 * „Törlés”, the selection and the „Lomtár” filter are those of the label list
 * (POS-H01, NEW-05; ADR 0011 §8, ADR 0056; `src/resources/trash/`). The writer
 * lock covers them as it covers „Szerkesztés” (ADR 0018 §1.2): a published
 * post's „Törlés” and „Visszaállítás” show only with `publish posts`, and so
 * does the selection's „Törlés” while a published post is selected
 * (`RECORD_RULES`). In the trash, the title is no link: the post's page
 * answers only a live post.
 */
import { LinkBase, useCreatePath, type SortPayload } from "ra-core"
import type { MouseEvent } from "react"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { PostResponse } from "@/bindings/PostResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { LabelColorField } from "@/resources/labels/LabelColorField"
import { ResourceList } from "@/resources/ResourceList"
import { ToggleFilter } from "@/resources/ToggleFilter"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

import { PostDate, PostFeatured, PostState, PostThumbnail } from "./post-fields"
import { POSTS_RESOURCE, PUBLISHED_FILTER } from "./post-handlers"

/**
 * The posts' default order: the latest first, as the server orders them when
 * a request names no sort (`domain::posts::LIST`).
 */
const POST_LIST_SORT: SortPayload = { field: "date", order: "DESC" }

/** The posts' filters, always in view. */
const POST_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  // The drafts only (`published=false`) while pressed, else every post.
  <ToggleFilter
    key={PUBLISHED_FILTER}
    source={PUBLISHED_FILTER}
    value={false}
    label="enums.post_state.draft"
    alwaysOn
  />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
]

/**
 * A post's title, linking to its page while it is live.
 *
 * @param props.post - the post.
 * @returns the link, or the bare title of a post in the trash.
 */
function PostTitle({ post }: { readonly post: PostResponse }) {
  const createPath = useCreatePath()
  if (post.deleted !== undefined) {
    return <TruncatedTextField source="title" />
  }
  return (
    <LinkBase
      to={createPath({ resource: POSTS_RESOURCE, type: "show", id: post.id })}
      className="underline-offset-4 hover:underline"
      // The row's own click would open the page a second time.
      onClick={(event: MouseEvent) => {
        event.stopPropagation()
      }}
    >
      <TruncatedTextField source="title" />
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
      {/* „Szerkesztés” on a published post only with `publish posts`
          (`RECORD_RULES`). */}
      <TrashDataTable<PostResponse> rowButtons={<CanAccessEditButton />}>
        <DataTable.Col<PostResponse>
          source="title"
          render={(post) => <PostTitle post={post} />}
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
          field={TruncatedTextField}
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
      </TrashDataTable>
    </ResourceList>
  )
}
