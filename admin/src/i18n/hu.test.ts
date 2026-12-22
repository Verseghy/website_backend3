// @vitest-environment node
/**
 * Completeness checks of the Hungarian message file (ADR 0021 §7).
 *
 * "Key parity" is the first test: every key of the installed
 * `ra-language-english` must exist in `hu.ts`. It prints the missing keys, so
 * a ra-core upgrade that adds strings fails with the exact list to translate.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import englishMessages from "ra-language-english"
import { describe, expect, it } from "vitest"

import type { ErrorCode } from "../bindings/ErrorCode"

import { hu, type MessageTree } from "./hu"
import {
  lookupMessage,
  messageKeys,
  placeholders,
  pluralFormCount,
} from "./messages"

const english = englishMessages as unknown as MessageTree
const englishKeys = messageKeys(english)
const hungarianKeys = messageKeys(hu)

/**
 * Keys that shadcn-admin-kit v2.0.0 translates but `ra-language-english`
 * lacks (ADR 0021 Context). The kit supplies inline English defaults for
 * them, so `hu.ts` must define them too.
 */
const KIT_ONLY_RA_KEYS = [
  "ra.action.clear_search",
  "ra.navigation.breadcrumb_drawer_instructions",
  "ra.navigation.breadcrumb_drawer_title",
]

/**
 * The `params` of each upload refusal, as src/dtos/admin/error.rs documents
 * them and src/controllers/admin/media.rs sends them. The Rust tests of that
 * module and tests/requests/media_upload.rs pin the same names, so a change
 * of the params changes this table too.
 */
const UPLOAD_REFUSAL_PARAMS = {
  image_not_allowed: [],
  image_type_mismatch: ["extension", "format"],
  image_corrupt: ["format"],
  image_too_many_pixels: ["height", "max_megapixels", "width"],
  image_animation_too_large: ["max_frames", "max_megapixels"],
  image_too_many_scans: ["max_scans"],
  insufficient_storage: [],
} satisfies Partial<Record<ErrorCode, string[]>>

/**
 * The `params` of each refusal of a create, an update or a step of the trash
 * (the write contract and the trash convention), as src/dtos/admin/error.rs
 * documents them and src/dtos/admin/write.rs, src/dtos/admin/labels.rs,
 * src/dtos/admin/authors.rs, src/dtos/admin/posts.rs, src/dtos/admin/dishes.rs,
 * src/dtos/admin/account.rs, src/dtos/admin/users.rs and, for the password
 * rule, src/dtos/admin/auth.rs send them, and
 * src/controllers/admin/credentials.rs for a reset link; the Rust tests of
 * those modules, tests/requests/admin_labels_write.rs,
 * tests/requests/admin_labels_trash.rs, tests/requests/admin_authors_trash.rs,
 * tests/requests/admin_posts_trash.rs, tests/requests/admin_pages_trash.rs,
 * tests/requests/admin_dishes_trash.rs, tests/requests/admin_banners.rs,
 * tests/requests/account.rs,
 * tests/requests/auth_change_password.rs, tests/requests/auth_password_step.rs
 * and tests/requests/auth_reset_password.rs pin the same names.
 */
const WRITE_REFUSAL_PARAMS = {
  field_required: [],
  field_too_long: ["max"],
  field_too_short: ["min"],
  field_invalid_character: [],
  field_invalid_color: [],
  field_invalid_day: ["max_year"],
  field_invalid_time: [],
  field_invalid_email: [],
  field_unknown_image: [],
  field_unavailable_record: [],
  field_out_of_range: ["max", "min"],
  field_invalid_link: [],
  // A file of the media library that a record names by its path
  // (src/dtos/admin/diaktoll.rs; tests/requests/admin_diaktoll_issues_write.rs;
  // a partner banner's image: tests/requests/admin_banners.rs).
  field_invalid_library_image: [],
  field_invalid_library_pdf: [],
  field_outside_library_folder: ["folder"],
  field_missing_library_file: [],
  field_not_pdf: [],
  invalid_revert_of: [],
  record_changed: [],
  "label.name_taken": ["name"],
  "label.restore_name_taken": ["name"],
  "author.has_live_posts": ["count", "posts"],
  "author.has_posts": ["count", "posts"],
  "post.date_required": [],
  "post.published_locked": [],
  "post.featured_requires_publish": [],
  "post.author_required": [],
  "post.index_image_required": [],
  "post.not_draft": [],
  "post.restore_author_trashed": ["author"],
  "page.slug_invalid": [],
  "page.slug_taken": ["slug"],
  "page.clone_slug_taken": ["slug"],
  "page.has_live_menu_items": ["count", "items"],
  "page.has_menu_items": ["count", "items"],
  "page.restore_slug_taken": ["slug", "title"],
  "menu.kind_mismatch": [],
  "menu.internal_link_invalid": [],
  "menu.external_link_invalid": [],
  "menu.cycle": [],
  "menu.max_depth": [],
  // The menu item trash (src/dtos/admin/menu_items.rs;
  // tests/requests/admin_menu_items_trash.rs).
  "menu.has_children": ["count", "items"],
  "menu.has_any_children": ["count", "items"],
  "menu.restore_parent_trashed": ["parent"],
  "menu.restore_max_depth": ["parent"],
  "menu.restore_page_trashed": ["page"],
  "event.ends_before_start": [],
  "canteen.dish_count": [],
  "canteen.dish_repeated": [],
  "canteen.date_taken": [],
  "canteen.date_outside_week": [],
  "canteen.date_repeated": [],
  "dish.has_live_days": ["count", "days"],
  "dish.has_days": ["count", "days"],
  "canteen.restore_date_taken": ["date"],
  "canteen.restore_dish_trashed": ["dishes"],
  "site_settings.too_many_phones": ["max"],
  "site_settings.phone_invalid": [],
  "site_settings.om_identifier_invalid": [],
  "media.invalid_path": [],
  "media.invalid_name": [],
  "media.name_too_long": ["max"],
  "media.name_taken": ["name"],
  "media.type_not_allowed": [],
  "media.file_exists": ["name"],
  // A rename and a move (src/dtos/admin/media.rs;
  // tests/requests/admin_media_relocate.rs).
  "media.top_folder": [],
  "media.fixed_folder": [],
  "media.move_into_itself": [],
  "media.extension_changed": [],
  // A restore from the media trash (src/dtos/admin/media.rs;
  // tests/requests/admin_media_trash.rs).
  "media.restore_taken": ["path"],
  "media.restore_folder_missing": ["folder"],
  "password.too_short": ["min"],
  "password.too_long": ["max"],
  "password.unchanged": [],
  "reset.invalid_or_expired": [],
  "user.email_taken": ["email"],
  "user.own_email": [],
  "user.own_grants": [],
  "user.admin_role": [],
  "user.grant_not_held": [],
  "user.last_admin": [],
  "user.admin_account": [],
  "user.own_credential": [],
  "user.more_rights": [],
  "user.own_state": [],
  "user.own_unlock": [],
  "user.admin_unlock": [],
  "user.more_rights_unlock": [],
  "user.own_totp_reset": [],
} satisfies Partial<Record<ErrorCode, string[]>>

describe("hu.ts", () => {
  it("defines every key of the installed ra-language-english (key parity)", () => {
    const missing = englishKeys.filter(
      (key) => lookupMessage(hu, key) === undefined
    )
    expect(
      missing,
      `Add these keys to admin/src/i18n/hu.ts:\n${missing.join("\n")}`
    ).toEqual([])
  })

  it("covers the 164-key English pack size that ADR 0021 records", () => {
    // A changed count means ra-core was upgraded: re-run the parity review.
    expect(englishKeys).toHaveLength(164)
  })

  it("defines the kit-only keys", () => {
    for (const key of KIT_ONLY_RA_KEYS) {
      expect(
        englishKeys,
        `${key} is now in ra-language-english; drop it from KIT_ONLY_RA_KEYS`
      ).not.toContain(key)
      expect(lookupMessage(hu, key), key).toBeDefined()
    }
  })

  it("has no ra.* key that neither ra-core nor the kit uses (catches typos and stale keys)", () => {
    const known = new Set([...englishKeys, ...KIT_ONLY_RA_KEYS])
    const stale = hungarianKeys.filter(
      (key) => key.startsWith("ra.") && !known.has(key)
    )
    expect(stale).toEqual([])
  })

  it("uses only placeholders that the English phrase also has", () => {
    const unknown = englishKeys.flatMap((key) => {
      const huPhrase = lookupMessage(hu, key) ?? ""
      const allowed = new Set(placeholders(lookupMessage(english, key) ?? ""))
      return placeholders(huPhrase)
        .filter((name) => !allowed.has(name))
        .map((name) => `${key}: %{${name}}`)
    })
    expect(unknown).toEqual([])
  })

  it("never has more plural forms than polyglot's Hungarian rule (one, other)", () => {
    const tooMany = hungarianKeys.filter(
      (key) => pluralFormCount(lookupMessage(hu, key) ?? "") > 2
    )
    expect(tooMany).toEqual([])
  })

  it("has no empty phrase (only ra.boolean.null is deliberately a blank space)", () => {
    const empty = hungarianKeys.filter(
      (key) =>
        key !== "ra.boolean.null" &&
        (lookupMessage(hu, key) ?? "").trim() === ""
    )
    expect(empty).toEqual([])
  })

  it("uses Hungarian quotation marks, never straight double quotes", () => {
    const straight = hungarianKeys.filter((key) =>
      (lookupMessage(hu, key) ?? "").includes('"')
    )
    expect(straight).toEqual([])
  })

  it("never uses „menü” alone, which clashes with the canteen's dishes (ADR 0021 §6)", () => {
    const clashes = hungarianKeys.filter((key) =>
      /(^|[^\p{L}])menü([^\p{L}]|$)/iu.test(
        // „Információk menü” is the glossary's own term for the navigation
        // menu, so it is not the word alone.
        (lookupMessage(hu, key) ?? "").replaceAll("Információk menü", "")
      )
    )
    expect(clashes).toEqual([])
  })

  it("has a message for the admin API's error codes (ADR 0021 §4)", () => {
    // The compiler enforces completeness (`satisfies Record<ErrorCode, string>`);
    // this pins the wording of each code.
    expect(hu.errors.not_found).toBe("A keresett elem nem található.")
    // One generic message for every failed sign-in (ADR 0006 §4).
    expect(hu.errors.invalid_credentials).toBe("Hibás e-mail-cím vagy jelszó.")
    // A body that is not the endpoint's JSON, and one above the size limit.
    expect(hu.errors.invalid_body).toBe(
      "A kérés formátuma hibás. Frissítsd az oldalt, és próbáld újra!"
    )
    expect(hu.errors.body_too_large).toBe("Az elküldött adat túl nagy.")
    // A refused rich-text body (editor.md §7.6).
    expect(hu.errors.image_alt_missing).toBe(
      "A(z) %{index}. képnek nincs alternatív szövege."
    )
    expect(hu.errors.image_src_rejected).toBe(
      "A(z) %{index}. kép forrása nem engedélyezett. Képet a Kép gombbal tölthetsz fel, vagy választhatsz a médiatárból."
    )
    expect(hu.errors.embed_rejected).toBe(
      "A(z) %{index}. beágyazás nem engedélyezett: csak YouTube- és Padlet-beágyazás használható."
    )
    expect(hu.errors.iframe_content).toBe(
      "A(z) %{index}. beágyazás nem tartalmazhat szöveget."
    )
    // `actual` and `limit` are filled in as sizes (ADR 0021 §5), or as
    // plain counts when `measured` is `attributes` (ADR 0093), so the
    // message carries no unit of its own.
    expect(hu.errors.content_too_large).toBe(
      "A tartalom túl nagy (%{actual}): legfeljebb %{limit} lehet."
    )
    expect(hu.errors.content_too_deep).toBe(
      "A tartalomban túl mélyen vannak egymásba ágyazva az elemek (%{line}. sor): legfeljebb %{limit} szint lehet."
    )
    expect(hu.errors.content_not_normalisable).toBe(
      "A szerver nem tudta egységes formára hozni a tartalmat. Kérlek, jelezd ezt a hibát a honlap üzemeltetőjének!"
    )
    // Every request without a valid admin session (ADR 0006 §1), one message
    // for every reason: sign in again.
    expect(hu.errors.unauthorized).toBe(
      "A munkamenet lejárt vagy érvénytelen. Jelentkezz be újra!"
    )
    // A permission refusal (ADR 0007 §5): the session holds, so the message
    // never asks for a new sign-in.
    expect(hu.errors.forbidden).toBe("Nincs jogosultságod ehhez a művelethez.")
    expect(hu.errors.forbidden).not.toMatch(/jelentkezz/i)
    // A write from another origin (ADR 0044): the session holds too, so the
    // message asks for the admin's usual address, not a new sign-in.
    expect(hu.errors.origin_mismatch).toMatch(/szerkesztőfelület/)
    expect(hu.errors.origin_mismatch).not.toMatch(/jelentkezz/i)
    // The editor's wording of editor.md §10.1 for a file that is no image.
    expect(hu.errors.image_not_allowed).toBe(
      "Csak JPEG, PNG, GIF vagy WebP kép tölthető fel."
    )
  })

  it("fills error messages only with the names the server sends for the code", () => {
    // The envelope codes carry no params, except the upload refusals
    // (`UPLOAD_REFUSAL_PARAMS`). A rich-text finding (`ContentError`,
    // editor.md §7.6) has the `detail` names that `src/dtos/admin/content.rs`
    // documents for its code, and an `index` for the image and embed codes
    // only (it is null for the whole-body codes).
    const sent: Record<ErrorCode, string[]> = {
      not_found: [],
      invalid_credentials: [],
      invalid_body: [],
      body_too_large: [],
      image_alt_missing: ["index", "src"],
      image_src_rejected: ["index", "src"],
      embed_rejected: ["index", "src"],
      iframe_content: ["index"],
      content_too_large: ["limit", "actual", "measured"],
      content_too_deep: ["limit", "line"],
      content_not_normalisable: ["passes"],
      unauthorized: [],
      forbidden: [],
      password_change_required: [],
      origin_mismatch: [],
      too_many_attempts: [],
      server_busy: [],
      // Two-factor sign-in's refusals send none (src/dtos/admin/two_factor.rs).
      "totp.already_enabled": [],
      "totp.not_enabled": [],
      "totp.not_started": [],
      "totp.code_malformed": [],
      "totp.recovery_code_malformed": [],
      "totp.code_wrong": [],
      ...UPLOAD_REFUSAL_PARAMS,
      // The list contract's refusals name their parameter in `field` and
      // send no params (src/dtos/admin/list.rs).
      invalid_page: [],
      invalid_per_page: [],
      invalid_sort: [],
      invalid_order: [],
      unknown_filter: [],
      invalid_filter: [],
      "search.term_too_long": [],
      "search.invalid_term": [],
      // The dish picker's inline create also sends the existing dish's `id`,
      // which the picker reads to offer that dish; the message names it by
      // its `name` (src/dtos/admin/dishes.rs,
      // tests/requests/admin_dish_picker.rs).
      "dish.name_taken": ["id", "name"],
      // A library file that a record keeps: the ids are for scripts, and the
      // message names the records by `records` (src/dtos/admin/media.rs;
      // tests/requests/admin_media_references.rs).
      "media.named_by_issues": ["count", "ids", "records"],
      "media.named_by_banners": ["count", "ids", "records"],
      ...WRITE_REFUSAL_PARAMS,
    }
    const unknown = Object.entries(hu.errors).flatMap(([code, message]) =>
      placeholders(message)
        .filter((name) => !sent[code as ErrorCode].includes(name))
        .map((name) => `errors.${code}: %{${name}}`)
    )
    expect(unknown).toEqual([])
  })

  it("fills exactly the params the server sends with each upload refusal", () => {
    // A placeholder the server never fills would show as `%{name}`; a param
    // no placeholder uses is information the editor never sees.
    for (const [code, names] of Object.entries(UPLOAD_REFUSAL_PARAMS)) {
      expect(placeholders(hu.errors[code as ErrorCode]), code).toEqual(names)
    }
  })

  it("fills exactly the params the server sends with each write refusal", () => {
    for (const [code, names] of Object.entries(WRITE_REFUSAL_PARAMS)) {
      expect(placeholders(hu.errors[code as ErrorCode]), code).toEqual(names)
    }
  })

  it("finds the dotted error codes under their dotted keys", () => {
    // ADR 0021 §4: a rule of one resource has a `<resource>.<reason>` code,
    // stored as one leaf of `errors`, which the completeness checks and
    // polyglot read as `errors.<resource>.<reason>`.
    const dotted = Object.keys(hu.errors).filter((code) => code.includes("."))
    expect(dotted).toContain("label.name_taken")
    for (const code of dotted) {
      expect(lookupMessage(hu, `errors.${code}`), code).toBe(
        hu.errors[code as ErrorCode]
      )
    }
  })

  it("names what editor.md §7.6 asks each rich-text message to name", () => {
    // The position of the image or embed, the limit, and the line. The size
    // message names the measured number beside its limit, so the two numbers
    // are always about the same thing (the submitted body, what the
    // sanitiser wrote from it, or the attributes of one tag or of all the
    // body's `<html>` start tags together, ADR 0093 and its §6).
    for (const code of [
      "image_alt_missing",
      "image_src_rejected",
      "embed_rejected",
      "iframe_content",
    ] as const) {
      expect(placeholders(hu.errors[code]), code).toContain("index")
    }
    expect(placeholders(hu.errors.content_too_large)).toEqual([
      "actual",
      "limit",
    ])
    expect(placeholders(hu.errors.content_too_deep)).toEqual(["limit", "line"])
  })

  it("names neither the post nor the page in the body editor's words, which both forms show", () => {
    // „a honlap egy oldala” is any page of the site, which a link may name.
    const named = hungarianKeys.filter(
      (key) =>
        key.startsWith("editor.") &&
        /bejegyzés|(^|[^\p{L}])az oldal/iu.test(lookupMessage(hu, key) ?? "")
    )
    expect(named).toEqual([])
    expect(placeholders(hu.editor.refused.body)).toEqual(["reason"])
    expect(placeholders(hu.editor.loss.body)).toEqual(["facts"])
  })

  it("asks for a re-saved or smaller file for every image refusal (ADR 0033 §4)", () => {
    // The CPU limits and the corrupt image ask to save the file again; the
    // pixel budget and the animation totals ask for a smaller one.
    for (const code of ["image_corrupt", "image_too_many_scans"] as const) {
      expect(hu.errors[code], code).toContain("mentsd el újra")
    }
    expect(hu.errors.image_too_many_pixels).toContain("kicsinyítsd le")
    expect(hu.errors.image_animation_too_large).toContain("kicsinyítsd le")
  })

  it("states the whole phone number format in its one refusal", () => {
    // One code refuses a number of another character and one of the allowed
    // punctuation alone, such as „-” (research: DECISIONS R59 (D267)), so
    // the message names the digit that a number needs and the characters it
    // may hold.
    const message = hu.errors["site_settings.phone_invalid"]
    expect(message).toContain("legalább egy számjegy")
    expect(message).toContain("csak számjegy, szóköz és a + ( ) / - jelek")
  })

  it("keeps the ADR 0011 §8 delete question verbatim, also in an account's", () => {
    // An account's question adds the end of its sessions after the ADR's
    // sentence (ADR 0006 §7), and never replaces it.
    const sentence = "Az elem a lomtárba kerül, onnan visszaállítható."
    expect(hu.trash.delete.consequence).toBe(sentence)
    expect(hu.trash.delete.account_consequence.startsWith(`${sentence} `)).toBe(
      true
    )
    expect(
      hu.trash.delete.account_consequence_many.startsWith(
        `${hu.trash.delete.consequence_many} `
      )
    ).toBe(true)
  })

  it("keeps the ADR 0004 §5 update prompt verbatim", () => {
    expect(hu.app.update.available).toBe(
      "Frissítés elérhető. Kérlek töltsd újra az oldalt!"
    )
  })
})

describe("index.html", () => {
  const html = readFileSync(
    resolve(import.meta.dirname, "../../index.html"),
    "utf8"
  )

  it("declares the page language as Hungarian (ADR 0021 §1)", () => {
    expect(html).toMatch(/<html lang="hu">/)
  })

  it("carries the same title as hu.ts, shown before the script sets it", () => {
    expect(html).toContain(`<title>${hu.app.title}</title>`)
  })
})
