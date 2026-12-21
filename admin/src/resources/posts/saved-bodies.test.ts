// @vitest-environment node
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  forgetSavedBodies,
  knownBody,
  noteSavedBody,
  savedBodyAt,
  savedBodyOf,
  type SavedBody,
  type StoredUpdate,
} from "./saved-bodies"

/** Two invented versions of a post, the second one saved after the first. */
const READ_AT = "2026-12-20T10:00:00.000001Z"
const SAVED_AT = "2026-12-20T10:00:05.000001Z"

/** An update that sent nothing and overwrote nothing, to vary below. */
const UPDATE: StoredUpdate = {
  sent: undefined,
  normalized: undefined,
  basis: READ_AT,
  overwrite: false,
}

/** Any version: a text that is not empty. */
const versions = fc.string({ minLength: 1 })

/** Any body that a form can send or a canary can name. */
const bodies = fc.string()

/** Any note of a stored save. */
const notes: fc.Arbitrary<SavedBody> = fc.oneof(
  bodies.map((content) => ({ kind: "written" as const, content })),
  versions.map((basis) => ({ kind: "kept" as const, basis }))
)

describe("savedBodyOf", () => {
  it("names the sent body, which the server stored as it was", () => {
    expect(savedBodyOf({ ...UPDATE, sent: "<p>Új</p>" })).toEqual({
      kind: "written",
      content: "<p>Új</p>",
    })
  })

  it("names the canary's body, which the server stored in place of the sent one", () => {
    expect(
      savedBodyOf({ ...UPDATE, sent: "<p>Új</p >", normalized: "<p>Új</p>" })
    ).toEqual({ kind: "written", content: "<p>Új</p>" })
  })

  it("keeps the body that the form read for the basis when nothing was sent", () => {
    expect(savedBodyOf(UPDATE)).toEqual({ kind: "kept", basis: READ_AT })
  })

  it("knows no body after a save over another one that sent none", () => {
    // „Mentés így is”: the other save's body, which the page has not read.
    expect(savedBodyOf({ ...UPDATE, overwrite: true })).toBeUndefined()
  })

  it("knows no body when the canary's body could not be read", () => {
    expect(
      savedBodyOf({ ...UPDATE, sent: "<p>Új</p>", normalized: null })
    ).toBeUndefined()
  })

  it("names what was stored whenever a body was sent, also over another save", () => {
    fc.assert(
      fc.property(
        bodies,
        fc.option(bodies, { nil: undefined }),
        versions,
        fc.boolean(),
        (sent, normalized, basis, overwrite) => {
          expect(savedBodyOf({ sent, normalized, basis, overwrite })).toEqual({
            kind: "written",
            content: normalized ?? sent,
          })
        }
      )
    )
  })
})

describe("knownBody", () => {
  const read = { version: READ_AT, body: { content: "<p>Régi</p>" } }

  it("answers a written body without a refusal", () => {
    // The server stored it, so it serves it as it is.
    expect(knownBody({ kind: "written", content: "" }, read)).toEqual({
      content: "",
    })
  })

  it("answers the body that the form read for a kept one's basis, refusal included", () => {
    const refused = {
      version: READ_AT,
      body: { content: "", refusal: "content_too_deep" as const },
    }
    expect(knownBody({ kind: "kept", basis: READ_AT }, refused)).toBe(
      refused.body
    )
  })

  it("answers nothing for a kept body of another version than the one read", () => {
    expect(knownBody({ kind: "kept", basis: SAVED_AT }, read)).toBeUndefined()
    expect(
      knownBody({ kind: "kept", basis: READ_AT }, undefined)
    ).toBeUndefined()
  })

  it("answers nothing without a note, whatever the form read", () => {
    expect(knownBody(undefined, read)).toBeUndefined()
  })

  it("answers nothing to a form that has shown no body, a written note included", () => {
    // A form that opens reads the body, also of a version this page saved.
    expect(
      knownBody({ kind: "written", content: "<p>Új</p>" }, undefined)
    ).toBeUndefined()
  })

  it("never answers a body to a form that has shown none, whatever the note", () => {
    fc.assert(
      fc.property(notes, (saved) => {
        expect(knownBody(saved, undefined)).toBeUndefined()
      })
    )
  })

  it("never answers a body of another version than a kept one's basis", () => {
    fc.assert(
      fc.property(versions, versions, bodies, (basis, version, content) => {
        const answer = knownBody(
          { kind: "kept", basis },
          { version, body: { content } }
        )
        expect(answer).toEqual(basis === version ? { content } : undefined)
      })
    )
  })
})

describe("the notes of the saved bodies", () => {
  const written: SavedBody = { kind: "written", content: "<p>Új</p>" }

  it("answer the note at the version that the save answered, and only there", () => {
    noteSavedBody(7, SAVED_AT, written)
    expect(savedBodyAt(7, SAVED_AT)).toBe(written)
    expect(savedBodyAt(7, READ_AT)).toBeUndefined()
    expect(savedBodyAt(8, SAVED_AT)).toBeUndefined()
  })

  it("keep only the page's last save, of whichever post", () => {
    // One stored body at most: the form takes a note as soon as it shows
    // the save's version.
    const kept: SavedBody = { kind: "kept", basis: SAVED_AT }
    noteSavedBody(7, READ_AT, written)
    noteSavedBody(8, READ_AT, written)
    expect(savedBodyAt(7, READ_AT)).toBeUndefined()
    expect(savedBodyAt(8, READ_AT)).toBe(written)
    noteSavedBody(7, SAVED_AT, kept)
    expect(savedBodyAt(8, READ_AT)).toBeUndefined()
    expect(savedBodyAt(7, SAVED_AT)).toBe(kept)
  })

  it("answer only the last note, at its post and version, after any saves", () => {
    fc.assert(
      fc.property(
        fc.array(
          fc.tuple(
            fc.integer({ min: 1, max: 3 }),
            fc.constantFrom(READ_AT, SAVED_AT),
            fc.option(notes, { nil: undefined })
          ),
          { minLength: 1 }
        ),
        (saves) => {
          forgetSavedBodies()
          // The model: the page's last save, as its post, version and note.
          let model = { id: 0, version: "", body: undefined as unknown }
          for (const [id, version, body] of saves) {
            noteSavedBody(id, version, body)
            model = { id, version, body }
          }
          for (const id of [1, 2, 3]) {
            for (const version of [READ_AT, SAVED_AT]) {
              expect(savedBodyAt(id, version)).toBe(
                id === model.id && version === model.version
                  ? model.body
                  : undefined
              )
            }
          }
        }
      )
    )
  })

  it("forget the note for a save whose body the page does not know", () => {
    noteSavedBody(7, READ_AT, written)
    noteSavedBody(7, SAVED_AT, undefined)
    expect(savedBodyAt(7, READ_AT)).toBeUndefined()
    expect(savedBodyAt(7, SAVED_AT)).toBeUndefined()
  })

  it("forget the note at a sign-in", () => {
    noteSavedBody(7, SAVED_AT, written)
    forgetSavedBodies()
    expect(savedBodyAt(7, SAVED_AT)).toBeUndefined()
  })

  it.each([
    ["an id of 0", 0, SAVED_AT, /positive whole number; got 0/],
    ["an id that is not whole", 7.5, SAVED_AT, /positive whole number/],
    ["an empty version", 7, "", /non-empty text; got ""/],
  ])("refuse %s, which could never match a read", (_, id, version, message) => {
    expect(() => {
      noteSavedBody(id, version, written)
    }).toThrow(new RegExp(`^noteSavedBody expects .*${message.source}`))
    expect(() => savedBodyAt(id, version)).toThrow(
      new RegExp(`^savedBodyAt expects .*${message.source}`)
    )
  })
})
