/**
 * The values that fill the notification of a refused data-provider call
 * (ADR 0021 §4, §5): an envelope's `params` as every message of an envelope
 * shows them (`displayParams`, whose own tests are
 * `src/api/error-envelope.test.ts`'s), with the byte counts of a refused
 * rich-text body as sizes, as `hu.ts` says of `errors.content_too_large`.
 * The notification itself is the screens'
 * (`src/resources/pages/ClonePageButton.test.tsx`).
 */
import { HttpError } from "ra-core"
import { describe, expect, it } from "vitest"

import { refusalError } from "@/api/error-envelope"

import { rejectionValues } from "./notify-rejection"

describe("rejectionValues", () => {
  it("fills a refusal's message with its display values and the key", () => {
    const error = refusalError(422, {
      error: "content_too_large",
      description: "English text",
      field: "content",
      params: { limit: 2_097_152, actual: 3_145_728, measured: "input" },
    })
    expect(rejectionValues(error)).toEqual({
      limit: "2 MB",
      actual: "3 MB",
      measured: "input",
      _: "errors.content_too_large",
    })
  })

  it("passes the values of every other code on as they came", () => {
    const error = refusalError(422, {
      error: "content_too_deep",
      description: "English text",
      field: "content",
      params: { limit: 256, line: 1 },
    })
    expect(rejectionValues(error)).toEqual({
      limit: 256,
      line: 1,
      _: "errors.content_too_deep",
    })
  })

  it("gives a rejection without an envelope only its message", () => {
    expect(rejectionValues(new Error("hálózati hiba"))).toEqual({
      _: "hálózati hiba",
    })
    expect(
      rejectionValues(new HttpError("ra.notification.http_error", 502, null))
    ).toEqual({ _: "ra.notification.http_error" })
  })
})
