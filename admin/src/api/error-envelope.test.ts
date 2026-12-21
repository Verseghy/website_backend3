import fc from "fast-check"
import { HttpError } from "ra-core"
import { describe, expect, it } from "vitest"

import type { ContentErrorEnvelope } from "@/bindings/ContentErrorEnvelope"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { ErrorEnvelope } from "@/bindings/ErrorEnvelope"
import { hu } from "@/i18n/hu"
import { formatSize } from "@/resources/media/media-format"

import {
  REFUSED_WITHOUT_ENVELOPE_KEY,
  displayParams,
  envelopeMessage,
  errorCodeKey,
  isKnownErrorCode,
  keyMessage,
  parseErrorEnvelope,
  refusalError,
  type ReceivedErrorEnvelope,
} from "./error-envelope"

/** Every code of the binding, from the message file that must cover it. */
const CODES = Object.keys(hu.errors) as ErrorCode[]

const ENVELOPE: ErrorEnvelope = {
  error: "invalid_body",
  description: "The request body is not valid JSON.",
  field: null,
  params: {},
}

describe("parseErrorEnvelope", () => {
  it("reads the envelope the server sends", () => {
    expect(parseErrorEnvelope(ENVELOPE)).toEqual(ENVELOPE)
    expect(
      parseErrorEnvelope({
        error: "post.date_required",
        description: "d",
        field: "publishedAt",
        params: { days: 12, name: "x" },
      })
    ).toEqual({
      error: "post.date_required",
      description: "d",
      field: "publishedAt",
      params: { days: 12, name: "x" },
    })
  })

  it("drops members that the envelope does not have", () => {
    expect(parseErrorEnvelope({ ...ENVELOPE, extra: true })).toEqual(ENVELOPE)
  })

  it.each([
    ["null", null],
    ["a string", "invalid_body"],
    ["an array", [ENVELOPE]],
    ["no code", { ...ENVELOPE, error: undefined }],
    ["an empty code", { ...ENVELOPE, error: "" }],
    ["a numeric code", { ...ENVELOPE, error: 401 }],
    ["no description", { ...ENVELOPE, description: undefined }],
    ["a missing field", { ...ENVELOPE, field: undefined }],
    ["a numeric field", { ...ENVELOPE, field: 3 }],
    ["no params", { ...ENVELOPE, params: undefined }],
    ["array params", { ...ENVELOPE, params: [] }],
    ["a nested param", { ...ENVELOPE, params: { a: { b: 1 } } }],
    ["a boolean param", { ...ENVELOPE, params: { a: true } }],
    ["a null param", { ...ENVELOPE, params: { a: null } }],
    ["an infinite param", { ...ENVELOPE, params: { a: Infinity } }],
  ])("refuses %s", (_case, body) => {
    expect(parseErrorEnvelope(body)).toBeUndefined()
  })

  it("never throws, and keeps what it accepts", () => {
    fc.assert(
      fc.property(fc.jsonValue(), (body) => {
        const parsed = parseErrorEnvelope(body)
        if (parsed !== undefined) {
          expect(typeof parsed.error).toBe("string")
          expect(parsed.error).not.toBe("")
          expect(typeof parsed.description).toBe("string")
          for (const value of Object.values(parsed.params)) {
            expect(["string", "number"]).toContain(typeof value)
          }
        }
      })
    )
  })
})

describe("isKnownErrorCode", () => {
  it.each(CODES)("knows %s, which hu.ts translates", (code) => {
    expect(isKnownErrorCode(code)).toBe(true)
  })

  it.each(["no_such_code", "post.no_such_code", "toString", ""])(
    "does not know %j",
    (code) => {
      expect(isKnownErrorCode(code)).toBe(false)
    }
  )
})

describe("envelopeMessage", () => {
  it.each(CODES)("shows errors.%s for a known code", (code) => {
    expect(envelopeMessage({ ...ENVELOPE, error: code })).toEqual(
      keyMessage(errorCodeKey(code))
    )
    expect(errorCodeKey(code)).toBe(`errors.${code}`)
  })

  it("passes the params on to the message", () => {
    expect(
      envelopeMessage({ ...ENVELOPE, error: "not_found", params: { id: 7 } })
    ).toEqual({ kind: "key", key: "errors.not_found", values: { id: 7 } })
  })

  it("shows the server's description for a code this build does not know", () => {
    expect(
      envelopeMessage({
        ...ENVELOPE,
        error: "no_such_code",
        description: "The server's English text.",
      })
    ).toEqual({ kind: "text", text: "The server's English text." })
  })

  it("shows a refused body as its first finding, whose index is in params (ADR 0094)", () => {
    const refused: ContentErrorEnvelope = {
      error: "image_alt_missing",
      description: "image 2 has no alt text",
      field: "content",
      params: { index: 2, src: "/storage/uploads/posts/1/kep.jpg" },
      problems: [
        {
          code: "image_alt_missing",
          index: 2,
          detail: { src: "/storage/uploads/posts/1/kep.jpg" },
        },
        { code: "iframe_content", index: 1, detail: {} },
      ],
    }
    const envelope = parseErrorEnvelope(refused)
    expect(envelope).toEqual({
      error: refused.error,
      description: refused.description,
      field: "content",
      params: refused.params,
    })
    expect(envelope && envelopeMessage(envelope)).toEqual({
      kind: "key",
      key: "errors.image_alt_missing",
      values: refused.params,
    })
  })

  it("shows the byte counts of a refused body as sizes at its input (ADR 0021 §5)", () => {
    // The `422` of a post's or a page's save whose body is over the
    // sanitiser's input limit: the form shows this message at the body
    // editor (`saveRefusalError` of `src/data-provider/write-handlers.ts`).
    expect(
      envelopeMessage({
        error: "content_too_large",
        description: "The body is too large.",
        field: "content",
        params: { limit: 2_097_152, actual: 3_145_728, measured: "input" },
      })
    ).toEqual({
      kind: "key",
      key: "errors.content_too_large",
      values: { limit: "2 MB", actual: "3 MB", measured: "input" },
    })
  })

  it("uses a hu.ts key for every known code and the description otherwise", () => {
    fc.assert(
      fc.property(
        fc.oneof(fc.constantFrom(...CODES), fc.string({ minLength: 1 })),
        fc.string(),
        (code, description) => {
          const message = envelopeMessage({
            error: code,
            description,
            field: null,
            params: {},
          })
          if (isKnownErrorCode(code)) {
            expect(message).toEqual(keyMessage(`errors.${code}`))
          } else {
            expect(message).toEqual({ kind: "text", text: description })
          }
        }
      )
    )
  })
})

/**
 * An envelope with `error` and `params`, as the server sends one.
 *
 * @param error - the code.
 * @param params - its values.
 * @returns the envelope, of the field `content`.
 */
function contentEnvelope(
  error: string,
  params: Record<string, string | number>
): ReceivedErrorEnvelope {
  return { error, description: "English text", field: "content", params }
}

/** A byte count as the server sends one. */
const bytes = fc.nat({ max: Number.MAX_SAFE_INTEGER })

describe("displayParams", () => {
  it.each([
    [
      "input",
      { limit: 2_097_152, actual: 2_097_153, measured: "input" },
      { limit: "2 MB", actual: "2 MB", measured: "input" },
    ],
    [
      "output",
      { limit: 8_388_608, actual: 9_437_184, measured: "output" },
      { limit: "8 MB", actual: "9 MB", measured: "output" },
    ],
  ])(
    "shows the byte counts of a content_too_large of the %s as sizes",
    (_measured, params, shown) => {
      expect(
        displayParams(contentEnvelope("content_too_large", params))
      ).toEqual(shown)
    }
  )

  it("keeps a count of attributes a plain number (ADR 0093)", () => {
    const params = { limit: 64, actual: 65, measured: "attributes" }
    expect(displayParams(contentEnvelope("content_too_large", params))).toEqual(
      params
    )
  })

  it("keeps the values of every other code as they came", () => {
    const params = { limit: 256, line: 1 }
    expect(displayParams(contentEnvelope("content_too_deep", params))).toEqual(
      params
    )
    // A `measured` alone does not make another code's numbers sizes.
    const other = { limit: 2_097_152, actual: 3, measured: "input" }
    expect(displayParams(contentEnvelope("body_too_large", other))).toEqual(
      other
    )
  })

  it("keeps a value that is no byte count as it came", () => {
    const params = { limit: "sok", actual: -1, measured: "input" }
    expect(displayParams(contentEnvelope("content_too_large", params))).toEqual(
      params
    )
  })

  it("formats any byte counts of the input or the output, and nothing else", () => {
    fc.assert(
      fc.property(
        bytes,
        bytes,
        fc.constantFrom("input", "output"),
        (limit, actual, measured) => {
          expect(
            displayParams(
              contentEnvelope("content_too_large", { limit, actual, measured })
            )
          ).toEqual({
            limit: formatSize(limit),
            actual: formatSize(actual),
            measured,
          })
        }
      )
    )
    fc.assert(
      fc.property(
        fc.string(),
        fc.dictionary(fc.string(), fc.oneof(fc.string(), bytes)),
        (error, params) => {
          fc.pre(error !== "content_too_large")
          expect(displayParams(contentEnvelope(error, params))).toEqual(params)
        }
      )
    )
  })

  it("leaves the envelope as it was", () => {
    const params = { limit: 2_097_152, actual: 2_097_153, measured: "input" }
    const received = contentEnvelope("content_too_large", params)
    displayParams(received)
    expect(received.params).toEqual({
      limit: 2_097_152,
      actual: 2_097_153,
      measured: "input",
    })
  })
})

describe("refusalError", () => {
  const FORBIDDEN: ErrorEnvelope = {
    error: "forbidden",
    description: "The signed-in account may not perform this operation",
    field: null,
    params: {},
  }

  it("turns a 403 forbidden into the Hungarian key, keeping the status and the envelope", () => {
    const error = refusalError(403, FORBIDDEN)
    expect(error).toBeInstanceOf(HttpError)
    expect(error.message).toBe("errors.forbidden")
    expect(error.status).toBe(403)
    expect(error.body).toEqual(FORBIDDEN)
    // The key ra-core's notification translates is the ADR 0007 §5 message.
    expect(hu.errors.forbidden).toBe("Nincs jogosultságod ehhez a művelethez.")
  })

  it("shows the server's description for a code this build does not know", () => {
    const envelope = {
      ...FORBIDDEN,
      error: "post.no_such_code",
      description: "A refusal of a newer server",
    }
    const error = refusalError(403, envelope)
    expect(error.message).toBe("A refusal of a newer server")
    expect(error.body).toEqual(envelope)
  })

  it("falls back to ra-core's HTTP error message without an envelope", () => {
    for (const body of [undefined, null, "<html>", { error: "forbidden" }]) {
      const error = refusalError(502, body)
      expect(error.message).toBe(REFUSED_WITHOUT_ENVELOPE_KEY)
      expect(error.status).toBe(502)
      expect(error.body).toBeNull()
    }
    expect(REFUSED_WITHOUT_ENVELOPE_KEY).toBe("ra.notification.http_error")
  })

  it("keeps the status and reads the message as envelopeMessage does", () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 400, max: 599 }),
        fc.oneof(fc.constantFrom(...CODES), fc.string({ minLength: 1 })),
        fc.string(),
        (status, code, description) => {
          const envelope = { error: code, description, field: null, params: {} }
          const error = refusalError(status, envelope)
          expect(error.status).toBe(status)
          expect(error.body).toEqual(envelope)
          const message = envelopeMessage(envelope)
          expect(error.message).toBe(
            message.kind === "key" ? message.key : message.text
          )
        }
      )
    )
  })
})
