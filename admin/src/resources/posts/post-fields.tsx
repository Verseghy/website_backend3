/**
 * A post's image, featured mark, date and state as the list and the post's
 * page show them (parity POS-L01).
 */
import { StarIcon } from "lucide-react"

import type { PostResponse } from "@/bindings/PostResponse"
import { Badge } from "@/components/ui/badge"
import { formatDay } from "@/i18n/dates"
import { useT } from "@/i18n/keys"

/** Props of every component of this file. */
interface PostFieldProps {
  /** The post. */
  readonly post: PostResponse
}

/**
 * Shows the post's index image as a small thumbnail of a fixed size, loaded
 * from `/storage` on the admin's own host (ADR 0015 §3) once it is near the
 * screen.
 *
 * @param props - see {@link PostFieldProps}.
 * @returns the image, or nothing for a draft without one.
 */
export function PostThumbnail({ post }: PostFieldProps) {
  const t = useT()
  return post.index_image === null ? null : (
    <img
      src={post.index_image}
      alt={t("resources.posts.image_alt", { title: post.title })}
      loading="lazy"
      className="h-10 w-16 rounded-sm border object-cover"
    />
  )
}

/**
 * Marks a featured post with a star that a screen reader names.
 *
 * @param props - see {@link PostFieldProps}.
 * @returns the star, or nothing for a post that is not featured.
 */
export function PostFeatured({ post }: PostFieldProps) {
  const t = useT()
  return post.featured ? (
    <StarIcon
      role="img"
      aria-label={t("resources.posts.fields.featured")}
      className="size-4 fill-current"
    />
  ) : null
}

/**
 * Shows the post's calendar day as `2026. 10. 24.` (ADR 0021 §5).
 *
 * @param props - see {@link PostFieldProps}.
 * @returns the day, or nothing for a draft without one.
 */
export function PostDate({ post }: PostFieldProps) {
  return post.date === null ? null : (
    <time dateTime={post.date} className="whitespace-nowrap">
      {formatDay(post.date)}
    </time>
  )
}

/**
 * Shows whether the post is a draft or published, in words.
 *
 * @param props - see {@link PostFieldProps}.
 * @returns the badge.
 */
export function PostState({ post }: PostFieldProps) {
  const t = useT()
  return post.published ? (
    <Badge variant="secondary">{t("enums.post_state.published")}</Badge>
  ) : (
    <Badge variant="outline">{t("enums.post_state.draft")}</Badge>
  )
}
