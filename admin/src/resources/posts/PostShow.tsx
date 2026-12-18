/**
 * A post's page (parity POS-L01): what the list shows of it and its short
 * description, read only. Its address, `/admin/posts/{id}/show`, can be
 * reloaded and shared (ADR 0004). A draft's page has „Törlés” and
 * „Szerkesztés” beside the title; a published post's has them only for an
 * account with `publish posts`, the writer lock (ADR 0018 §1.2,
 * `RECORD_RULES`). „Törlés” leads back to the list, since the page answers
 * only a live post. The post's content comes with the content tab of the
 * form.
 */
import { CanAccessEditButton } from "@/auth/access-buttons"
import type { PostResponse } from "@/bindings/PostResponse"
import { RecordField, Show } from "@/components/admin"
import { LabelColorField } from "@/resources/labels/LabelColorField"
import { MoveToTrashButton } from "@/resources/trash/TrashButtons"

import { PostDate, PostFeatured, PostState, PostThumbnail } from "./post-fields"

/**
 * The show screen of the `posts` resource.
 *
 * @returns the post's page.
 */
export function PostShow() {
  return (
    <Show
      actions={
        <div className="flex flex-wrap justify-end gap-2">
          <MoveToTrashButton leadsToList />
          <CanAccessEditButton />
        </div>
      }
    >
      <div className="flex flex-col gap-4">
        <RecordField<PostResponse> source="title" />
        <RecordField<PostResponse>
          source="description"
          className="whitespace-pre-line"
        />
        <RecordField<PostResponse> source="color">
          <LabelColorField />
        </RecordField>
        <RecordField<PostResponse>
          source="index_image"
          render={(post) => <PostThumbnail post={post} />}
        />
        <RecordField<PostResponse> source="author_name" />
        <RecordField<PostResponse>
          source="featured"
          render={(post) => <PostFeatured post={post} />}
        />
        <RecordField<PostResponse>
          source="date"
          render={(post) => <PostDate post={post} />}
        />
        <RecordField<PostResponse>
          source="published"
          render={(post) => <PostState post={post} />}
        />
      </div>
    </Show>
  )
}
