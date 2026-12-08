/**
 * A post's page (parity POS-L01): what the list shows of it and its short
 * description, read only. Its address, `/admin/posts/{id}/show`, can be
 * reloaded and shared (ADR 0004). A draft's page has „Szerkesztés”, which the
 * kit's `Show` puts beside the title. The post's content comes with the
 * content tab of the form.
 */
import type { PostResponse } from "@/bindings/PostResponse"
import { RecordField, Show } from "@/components/admin"
import { LabelColorField } from "@/resources/labels/LabelColorField"

import { PostDate, PostFeatured, PostState, PostThumbnail } from "./post-fields"

/**
 * The show screen of the `posts` resource.
 *
 * @returns the post's page.
 */
export function PostShow() {
  return (
    <Show>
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
