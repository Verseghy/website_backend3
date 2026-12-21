/**
 * The words for why the server refused a stored rich-text body, which it
 * then serves as `""` (D97): the body editor's question over a refused
 * current body (ADR 0108 Q6; research: DECISIONS R69 (D325)) and the history
 * panel's mark and question over a refused version (research: DECISIONS R70
 * (D327)) name a refusal with the same words, so that the editor reads the
 * same thing in both places.
 */
import type { ContentRefusal } from "@/bindings/ContentRefusal"
import type { MessageKey } from "@/i18n/keys"

/** Each refusal's `hu.ts` key: a few words that fit into a sentence. */
export const REFUSAL_REASONS: Readonly<Record<ContentRefusal, MessageKey>> = {
  content_too_large: "editor.refused.content_too_large",
  content_too_deep: "editor.refused.content_too_deep",
  content_not_normalisable: "editor.refused.content_not_normalisable",
  invariant_violated: "editor.refused.invariant_violated",
}
