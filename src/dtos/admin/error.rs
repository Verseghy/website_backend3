//! The error envelope of the admin API (ADR 0021 §4).
//!
//! Every refused or invalid admin API request is answered with one envelope:
//! a stable [`ErrorCode`], an English `description` for script clients and
//! logs, the request `field` the error belongs to, and named `params` for the
//! Hungarian message template. The admin UI shows `errors.<code>` from its
//! Hungarian message file and falls back to `description` only for a code it
//! does not know. Its message table is declared
//! `satisfies Record<ErrorCode, string>`, so a code added here without a
//! Hungarian message fails the admin type check.
//!
//! Codes are added by the slice that first returns them: `not_found` for
//! unknown `/api/admin` paths, `invalid_credentials` for every failed
//! sign-in (ADR 0006 §4), `invalid_body` and `body_too_large` for a
//! request body that cannot be read as the endpoint's JSON DTO (the
//! maintainer's answer of 2026-10-25, research: DECISIONS R15 (D74)), and
//! `unauthorized` for a request without a valid admin session (ADR 0006 §1,
//! ADR 0021 §4's 401 row), and `forbidden` for a signed-in account that the
//! route's requirement refuses (the route table's guard, ADR 0007 §5,
//! ADR 0021 §4's 403 row). `origin_mismatch` answers a write that carries
//! the session cookie but not the admin's own origin in its `Origin` header
//! (ADR 0006 §3, as amended by ADR 0044), also from the route table's guard,
//! before the session is opened. `too_many_attempts` answers a sign-in whose
//! e-mail address is locked after too many failures, or whose client address
//! has too many recent ones (ADR 0023 §3, ADR 0021 §4's 429 row), with a
//! `Retry-After` header. `server_busy` answers a sign-in, or another check
//! of a password, that got no permit to hash it
//! (`models::password_hashing`) or no database connection
//! (`models::sign_in_connections`) in time, and a write whose rich-text body
//! got no permit at the sanitiser in time (`models::content`, under
//! `settings.rich_text`), with a `Retry-After` header too.
//! The seven codes of a refused rich-text body (editor.md §7.6) came with
//! the validator that finds them, `domain::rich_text::validate_content`,
//! before the post write that answers them: each finding is a
//! [`super::content::ContentError`], `{code, index, detail}`, and the codes
//! needed their Hungarian messages first. That answer is a
//! [`super::content::ContentErrorEnvelope`]: this envelope with the first
//! finding and every finding in `problems` (ADR 0094).
//!
//! The shared admin list contract (the first list, labels, parity SHR-02
//! and SHR-03) adds the six refusals of a list request's query, one per
//! parameter kind: `invalid_page`, `invalid_per_page`, `invalid_sort`,
//! `invalid_order`, `unknown_filter` and `invalid_filter`, each a `422` whose
//! `field` is the query parameter (`dtos::admin::list`). Every list has
//! them, so they belong to no resource and are `snake_case`. The list search
//! (parity SHR-04) adds the two refusals of a search term that ADR 0020 §3
//! names, `search.term_too_long` and `search.invalid_term`, also `422`s on
//! the parameter.
//!
//! The shared write contract (the first writes, labels, parity SHR-10 and
//! SHR-13) adds the refusals of a field that a create or an update cannot
//! store: `field_required`, `field_too_long` (`params`: `max`), with the
//! page's title `field_too_short` (`params`: `min`),
//! `field_invalid_character`, `field_invalid_color`, with the first calendar
//! day (the post's) `field_invalid_day` (`params`: `max_year`), with the
//! first Europe/Budapest wall time (an event's start) `field_invalid_time`,
//! since the own
//! account page `field_invalid_email`, with the first entity image (the
//! authors') `field_unknown_image`, with the first field that names other
//! records (the post's labels, parity POS-H11), `field_unavailable_record`,
//! and with the partner banners `field_out_of_range` (`params`: `min` and
//! `max`) for a whole number and `field_invalid_link` for a link that is no
//! path of the site and no `http(s)` address, each a `422` whose `field` is
//! the request member (`dtos::admin::write`); the fields that name a file of
//! the media library have their own `422`s (below, the Diáktoll issues).
//! Every resource's fields are refused by the same rules, so they are
//! `snake_case`. So is `invalid_revert_of`, the `422` of an update that names,
//! as the one it was loaded from, a revision that the record does not have
//! (ADR 0011 §4), and `record_changed`, the `409` of an update, an image upload
//! or a state step whose record was saved again after the version that it
//! is based on (ADR 0064). The label
//! writes add the first resource rule, `label.name_taken`, the `409` of a
//! name that a live label already has (ADR 0021 §4's 409 row).
//!
//! The post writes add the two `422`s of a save, a draft's too, that lacks
//! what every post must have: `post.date_required` for the date (ADR 0018
//! §1.3) and `post.index_image_required` for the index image (parity POS-H13;
//! ADR 0009, "Post index image"). `post.author_required` is the `422` of a
//! published post without an author (ADR 0018 §1.3). The writer lock, a
//! record-level rule (ADR 0018 §1.2), has two `403`s: `post.published_locked`
//! for publishing a post and for any save of a published one, and
//! `post.featured_requires_publish` for a changed `featured`. The preview
//! links (parity POS-H06) add `post.not_draft`, the `409` of a new preview
//! token for a post that is published: only a draft has a preview link (ADR
//! 0018 §1.5), whoever asks, so it is no `403` of the writer lock.
//!
//! The page writes (parity PAGE-01, PAGE-02; ADR 0018 §2.1, §2.3) add the
//! `422` `page.slug_invalid`, a typed URL-név that the slug CHECK of the
//! `pages` table would refuse, and the `409` `page.slug_taken`, a URL-név
//! that a live page already has: the partial unique index decides, as for
//! a label's name. Both are the page's own, since no other resource has a
//! slug. A copy of a page (Clone, ADR 0018 §2.4) adds
//! `page.clone_slug_taken`, the `409` of a copy whose made slug other saves
//! took twice at the same moment: a code of its own, because the copy has no
//! slug input, and its message asks to copy again, not for another URL-név.
//! The page trash (parity PAGE-01; ADR 0011 §3, §6, ADR 0018 §2.5) adds
//! `page.has_live_menu_items`, the `409` of a delete while a live menu item
//! links the page, and `page.has_menu_items`, that of a purge while any menu
//! item, one in the trash included, does, both naming the items, as the
//! authors' two codes name the posts; and `page.restore_slug_taken`, the
//! `409` of a restore whose URL-név a live page has taken meanwhile, which
//! has no field, as a restore sends none.
//!
//! The menu item writes (parity MENU-01, MENU-02; ADR 0018 §3.2) add the
//! `422`s of the „Információk menü”: `menu.kind_mismatch`, a target field
//! that the item's kind does not use; `menu.internal_link_invalid` and
//! `menu.external_link_invalid`, a link that is no path of the site or no
//! `http` or `https` address; `menu.cycle`, an item under itself or one of
//! its descendants, which only a move to another parent can ask for (a
//! create names no item and an edit no parent), on its `parentId`; and
//! `menu.max_depth`, an item, or one of the items under a moved one, below
//! the menu's two levels. A missing or trashed page or parent is the shared
//! `field_unavailable_record`. The move of a menu item (MENU-03, ADR 0018
//! §3.3) answers these on `parentId`, the member of its body. The menu
//! item trash (MENU-01; ADR 0011 §3, §6, ADR 0018 §3.3) adds
//! `menu.has_children`, the `409` of a delete while live items are under the
//! item, and `menu.has_any_children`, that of a purge while any item, one in
//! the trash included, is, both naming the items, as a page's two codes name
//! the menu items that link it; and the `409`s of a restore, which have no
//! field: `menu.restore_parent_trashed`, while the item's parent is in the
//! trash, `menu.restore_max_depth`, while its parent has moved under another
//! item meanwhile (ADR 0090), each naming the parent, and
//! `menu.restore_page_trashed`, while the page that it links is in the
//! trash, naming the page.
//!
//! The event writes (parity EVT-02, EVT-03; ADR 0010 point 6) add
//! `event.ends_before_start`, the `422` of an end before the start, on the
//! field `ends_at`: the events' own, since no other resource has a start and
//! an end. A time that the spring change skips is the shared
//! `field_invalid_time` on its field.
//!
//! The dish trash (parity DSH-04; ADR 0011 §3, §6, ADR 0018 §4.1) adds
//! `dish.has_live_days`, the `409` of a delete while a live canteen day uses
//! the dish, and `dish.has_days`, that of a purge while any day does, one in
//! the trash included, both naming the days by their dates, as the pages'
//! two codes name the menu items.
//!
//! The canteen days' trash (parity CAN-01, CAN-04; ADR 0011 §3, ADR 0018
//! §4.1) adds the `409`s of a restore, each without a field, as a restore
//! sends none: `canteen.restore_date_taken`, a date that another live day
//! has, which names the date, as `page.restore_slug_taken` names the slug;
//! and `canteen.restore_dish_trashed`, dishes of the day in the trash, which
//! names them, as `post.restore_author_trashed` names the author. A restore
//! brings a day back as it was deleted, so the number of its dishes refuses
//! none: the code that did, `canteen.restore_dish_count`, is retired, as
//! `menu.parent_change_unsupported` was (ADR 0090 §3), and a legacy day
//! without 2 or 3 dishes (data-migration.md §8, D7) meets the rule at its
//! next save, `canteen.dish_count` (research: DECISIONS R66 (D305)).
//!
//! The week save of „Heti étlap” (parity NEW-11, CAN-02; ADR 0018 §4.4)
//! adds the `422`s of its rows, each on the row's `date`, as
//! `days.<row>.date`: `canteen.date_outside_week`, a date that is not a
//! Monday to Friday of the week that the path names, and
//! `canteen.date_repeated`, a date that an earlier row has. Its rows'
//! dishes answer the single-day form's `canteen.dish_count` and
//! `canteen.dish_repeated` on the row's paths, such as `days.2.dish_ids.1`,
//! and a week that changed since it was loaded is the shared `409
//! record_changed` (ADR 0064 §6).
//!
//! The dish picker's inline create, „Új étel” (parity CAN-03, DSH-03; ADR
//! 0018 §4.3), adds `dish.name_taken`, the `409` of a name that a live dish
//! of the course has after case and accent folding, with the id of that
//! dish, which the picker offers instead. The „Ételek” create keeps
//! duplicates, so only the picker answers it.
//!
//! The Diáktoll issue writes (parity NEW-04; ADR 0019 §5) add the first
//! fields that name a file of the media library by its path
//! (`domain::library_refs`), and so the `422`s of such a field, shared by
//! every resource that gets one (a partner banner's image is the next):
//! `field_invalid_library_image` and `field_invalid_library_pdf`, a path
//! that names no image or no PDF of the library; `field_outside_library_folder`
//! (`params`: `folder`), a file of another folder than the field's; and,
//! from the file that the server reads, `field_missing_library_file` and
//! `field_not_pdf`, a PDF that is not there or whose content is no PDF.
//!
//! The trash (the first one, the labels') adds `label.restore_name_taken`,
//! the `409` of a restore whose name a live label has taken (ADR 0011 §3).
//! It is a code of its own, because its message names the live label and
//! cannot ask for another name at a field, as `label.name_taken` does. The
//! authors' trash adds the first refusals for rows that depend on the record
//! (ADR 0011 §3, §6), `author.has_live_posts` of a delete and
//! `author.has_posts` of a purge: two codes, because only the second message
//! speaks of the posts in the trash. The posts' trash adds
//! `post.restore_author_trashed`, the `409` of a restore while the post's
//! author is in the trash (ADR 0011 §3), whose message names the author; the
//! writer lock refuses a delete or a restore of a published post with
//! `post.published_locked`, as it does a save (ADR 0018 §1.2).
//!
//! The own password change adds the two refusals of the password rule
//! (ADR 0006 §6), `password.too_short` and `password.too_long`
//! (`dtos::admin::auth::password_rule_envelope`), for every path that sets a
//! password. The forced change adds `password.unchanged`, the `422` of a new
//! password that is the current one again (ADR 0061 §1). A wrong current
//! password there is `invalid_credentials`, with the `field`
//! `current_password`, and so it is in the own account's save
//! (`dtos::admin::account`), which adds `user.email_taken`, the `409` of an
//! e-mail address that another account has.
//!
//! Two-factor sign-in on the own account page (ADR 0006 §6) adds the `409`s
//! of a state that another tab may have changed, `totp.already_enabled`,
//! `totp.not_enabled` and `totp.not_started`, and the `422`s of a typed code,
//! `totp.code_malformed` and the set-up's `totp.code_wrong`, and the `422` of a
//! typed recovery code, `totp.recovery_code_malformed`. A wrong current
//! password of either change is `invalid_credentials` with the `field`
//! `current_password` (for the set-up, ADR 0069). A wrong code that should
//! turn two-factor off is `invalid_credentials` with the `field` `code`, and
//! a wrong recovery code `invalid_credentials` with the `field`
//! `recovery_code`, each a failed attempt on the sign-in throttle like a
//! wrong current password (`dtos::admin::two_factor`).
//!
//! The user editor adds `user.own_email`, the `403` of a save that changes the
//! e-mail address of the account that makes it: that takes the current
//! password, so it is done in „Fiókom” (ADR 0006 §7). It also adds the `403`s
//! of the guards on an account's roles and extra grants (ADR 0007 §6):
//! `user.own_grants`, `user.admin_role`, `user.grant_not_held` and
//! `user.last_admin` (`dtos::admin::users::grant_refusal_envelope`). The
//! guards on deactivating an account and activating it are `user.own_state`,
//! `user.admin_account` and, again, `user.last_admin`
//! (`dtos::admin::users::state_refusal_envelope`).
//!
//! Issuing a credential for another account (ADR 0006 §5) adds the `403`
//! guards `user.own_credential` (ADR 0062 §1), again `user.admin_account`
//! (ADR 0007 §6), and `user.more_rights` for an account with a permission
//! that the issuer lacks (ADR 0062 §2), for which
//! `crate::domain::authz::check_credential_issue` gives the reason. Clearing
//! an account's sign-in lock („Zárolás feloldása”) asks the same guards, each
//! with a code of its own that names the unlock (ADR 0071):
//! `user.own_unlock`, `user.admin_unlock` and `user.more_rights_unlock`
//! (`dtos::admin::users::unlock_refusal_envelope`). Using
//! a reset link adds `reset.invalid_or_expired`, the one `422` of every link
//! that sets no password. It is no `401`, which tells the admin that a session
//! ended.
//!
//! Resetting another account's two-factor sign-in (ADR 0006 §6) adds the
//! `403` `user.own_totp_reset`, and refuses with `user.admin_account` and
//! `user.more_rights` as an issue does, for which
//! `crate::domain::authz::check_two_factor_reset` gives the reason
//! (`dtos::admin::users::two_factor_reset_refusal_envelope`). Two-factor that
//! is off already is the `409` `totp.not_enabled` of the own account page.
//!
//! The media library adds the refusals of its paths and new names (parity
//! FILE-01, ADR 0015 §6): `media.invalid_path`, `media.invalid_name`,
//! `media.name_too_long` and the `409` `media.name_taken`
//! (`dtos::admin::media`). Its upload adds `media.type_not_allowed` and the
//! `409` `media.file_exists`, which asks the editor to choose: replace the
//! file or keep both. A rename or a move adds `media.top_folder`,
//! `media.fixed_folder`, `media.move_into_itself` and
//! `media.extension_changed`, and answers a name that the target folder has
//! with `media.name_taken`. A delete answers `uploads` and a fixed folder
//! with `media.top_folder` and `media.fixed_folder` too, and a restore from
//! the media trash adds the `409`s `media.restore_taken` and
//! `media.restore_folder_missing` (ADR 0111 §3). A rename, a move, a delete
//! and a permanent delete of a file that a Diáktoll issue or a partner
//! banner names answer the `409`s `media.named_by_issues` and
//! `media.named_by_banners` (ADR 0015 §5; research: DECISIONS R68 (D314),
//! R70 (D332)).
//!
//! The upload model adds the image refusals of ADR 0015 §6 and §7 and the
//! four CPU limits of ADR 0033 §4 (`image_*`), and the free-space refusal
//! (`insufficient_storage`, 507 Insufficient Storage: the maintainer's
//! answer of 2026-11-01, research: DECISIONS R24 (D121)).
//! `controllers::admin::media` maps every upload error to them, for every
//! upload endpoint alike. They belong to no single resource (an author's
//! photo and a post's gallery image are refused by the same rules), so they
//! are `snake_case`, not `<resource>.<reason>` (ADR 0021 §4). Their messages
//! ask the editor for what fixes the file: a file saved again, a smaller
//! one, or one of the four formats.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

/// A stable machine-readable error code of the admin API.
///
/// A code that belongs to no resource is `snake_case` and keeps the public
/// API's spelling where it means the same thing (`not_found`). A rule of one
/// resource uses a dotted `<resource>.<reason>` code, such as
/// `search.term_too_long`.
// The doc comment above is exported into the TypeScript binding; Rust-only
// notes go here. Dotted codes need an explicit `#[serde(rename = "...")]` on
// their variant, because `rename_all` cannot produce a dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum ErrorCode {
    /// `404`: the resource or the API path does not exist.
    NotFound,
    /// `401`: the sign-in failed. One code for every reason (a wrong
    /// password, an unknown e-mail address, a deactivated or trashed
    /// account), so the answer does not reveal which accounts exist.
    /// The own password change, the own e-mail address change and turning
    /// two-factor sign-in on (ADR 0069) or off answer it for a wrong current
    /// password, with the `field` `current_password`, and turning two-factor
    /// off for a wrong or used code, with the `field` `code`; the session
    /// holds.
    InvalidCredentials,
    /// `422`: the request body is not what the endpoint takes. For a JSON
    /// endpoint: not JSON, not sent as `application/json`, or with a field
    /// that is missing, unknown or of the wrong type. For an upload: not one
    /// `multipart/form-data` part named `file`, and the description says
    /// why. An error on the whole request, so `field` is `null`.
    InvalidBody,
    /// `413`: the request body is larger than the request body limit.
    BodyTooLarge,
    /// `422`: an image of a rich-text body has no alt text, or only white
    /// space (ADR 0013 §2).
    ImageAltMissing,
    /// `422`: the sanitiser removed an image of a rich-text body, because
    /// its source is not an uploaded image (editor.md §3.6) or it had none.
    ImageSrcRejected,
    /// `422`: an embed of a rich-text body is not a `YouTube` or Padlet embed.
    EmbedRejected,
    /// `422`: an embed of a rich-text body holds content.
    IframeContent,
    /// `422`: a rich-text body, or the sanitiser's output for it, is larger
    /// than its limit, or a tag of the body, or all its `<html>` start tags
    /// together, have more attributes than `MAX_ATTRIBUTES_PER_TAG` (ADR
    /// 0093; its §6 for the `<html>` tags).
    ContentTooLarge,
    /// `422`: a rich-text body nests elements deeper than the limit.
    ContentTooDeep,
    /// `422`: the sanitiser could not bring a rich-text body to a fixed
    /// point; the server logs it as an error.
    ContentNotNormalisable,
    /// `401`: the request has no valid admin session, so the user signs in
    /// again. One code for every reason: no token, a token that is not
    /// valid or has expired, an account that is trashed, anonymised or
    /// deactivated, a token that an account event revoked, or a session
    /// scope that the route does not accept.
    Unauthorized,
    /// `403`: the session is valid, but the account does not hold what the
    /// route asks for (a permission or the `admin` role). The session stays
    /// valid, so the user is not signed out. A list the account may not see
    /// answers this, never an empty list.
    Forbidden,
    /// `403`: the e-mail address and the password of a script are right, but
    /// the account must set a new password first, in the browser (ADR 0006
    /// §3). Only the scripts' sign-in answers it, and it gives no token.
    PasswordChangeRequired,
    /// `403`: a write that carries the admin session cookie (or the
    /// two-factor step's cookie) did not come with the admin's own origin in
    /// its `Origin` header: it came from another site or a sibling host, or
    /// through a client or extension that drops the header (ADR 0006 §3, as
    /// amended by ADR 0044). Nothing was done and the session stays valid, so
    /// the user is not signed out.
    OriginMismatch,
    /// `429`: too many attempts failed for this account, so it is locked for
    /// a while, and the password was not checked. An address without an
    /// account is locked the same way. Every attempt from a client address,
    /// or from an IPv6 /64 network, with too many recent failures gets the
    /// same answer, whatever account it names. The `Retry-After` header says
    /// how many seconds to wait.
    TooManyAttempts,
    /// `503`: the server is checking as many passwords as it can, has no
    /// free database connection for another sign-in, or is sanitising as many
    /// rich-text bodies as it may (`models::content`, `settings.rich_text`).
    /// Nothing was done, stored or counted as a failure, and the answer says
    /// nothing about the password or the body. The `Retry-After` header says
    /// how many seconds to wait.
    ServerBusy,
    /// `422`: the upload is not a JPEG, PNG, GIF or WebP image. Its file
    /// name has another extension or none, or its content is not an image
    /// at all (an SVG or HTML file renamed to `.png`, for example). `field`
    /// is the file part.
    ImageNotAllowed,
    /// `422`: the upload's content is an image of another format than its
    /// extension says. `params`: `extension` (the file name's, without the
    /// dot) and `format` (what the content is, such as `JPEG`).
    ImageTypeMismatch,
    /// `422`: the image is corrupt: its header or data does not decode as
    /// its format, or the file is cut short. `params`: `format`.
    ImageCorrupt,
    /// `422`: the image has more pixels than the pixel budget allows; it is
    /// refused from its header, before any decode. `params`: `width`,
    /// `height` and `max_megapixels`.
    ImageTooManyPixels,
    /// `422`: the animation has more frames, or more pixels in all its
    /// frames, than the optimiser takes. `params`: `max_frames` and
    /// `max_megapixels`.
    ImageAnimationTooLarge,
    /// `422`: the JPEG has more progressive scans than the optimiser takes.
    /// `params`: `max_scans`.
    ImageTooManyScans,
    /// `507`: storing the upload would leave less free space on the media
    /// volume than the configured reserve. An operator has to make room.
    InsufficientStorage,
    /// `422`: a list's `page` is not a whole number from 1 up, or is given
    /// twice. `field`: `page`.
    InvalidPage,
    /// `422`: a list's `perPage` is not 10, 25, 50 or 100, or is given
    /// twice. `field`: `perPage`.
    InvalidPerPage,
    /// `422`: a list's `sort` names a field the list cannot be sorted on,
    /// or is given twice. `field`: `sort`.
    InvalidSort,
    /// `422`: a list's `order` is neither `ASC` nor `DESC`, or is given
    /// twice. `field`: `order`.
    InvalidOrder,
    /// `422`: a list request has a parameter that is no filter of the list.
    /// `field`: the parameter's name.
    UnknownFilter,
    /// `422`: a list filter's value is not what the filter takes, such as
    /// an id that is not a whole number, or a search term given twice.
    /// `field`: the filter's name.
    InvalidFilter,
    /// `422`: a search term is longer than 200 characters once trimmed.
    /// `field`: the parameter, `q`.
    #[serde(rename = "search.term_too_long")]
    SearchTermTooLong,
    /// `422`: a search term holds the character U+0000. `field`: the
    /// parameter, `q`.
    #[serde(rename = "search.invalid_term")]
    SearchInvalidTerm,
    /// `422`: a required field of a create or an update is empty, or only
    /// white space once trimmed. `field`: the field.
    FieldRequired,
    /// `422`: a text field of a create or an update is longer than its
    /// limit, counted in characters once trimmed. `field`: the field;
    /// `params`: `max`, the limit.
    FieldTooLong,
    /// `422`: a text field of a create or an update is shorter than its
    /// least length, counted in characters once trimmed, but not empty.
    /// `field`: the field; `params`: `min`, the least length.
    FieldTooShort,
    /// `422`: a text field of a create or an update holds the character
    /// U+0000, which the database cannot store. `field`: the field.
    FieldInvalidCharacter,
    /// `422`: a colour field of a create or an update is not `#rrggbb`, a
    /// `#` and six hexadecimal digits. `field`: the field.
    FieldInvalidColor,
    /// `422`: a calendar day of a create or an update cannot be stored: it
    /// lies after the last year that can be, or is one of the few days before
    /// 1984 that had no midnight. `field`: the field; `params`: `max_year`,
    /// the last year.
    FieldInvalidDay,
    /// `422`: a Europe/Budapest wall time of a create or an update cannot be
    /// stored: the clocks skip it when summer time starts (02:00 to 02:59 on
    /// the last Sunday of March). `field`: the field.
    FieldInvalidTime,
    /// `422`: an e-mail address field of a create or an update is no address
    /// that the sign-in screen takes. `field`: the field.
    FieldInvalidEmail,
    /// `422`: an update names an image that is neither the record's own nor
    /// one of its revisions'. A new image is uploaded first. `field`: the
    /// field.
    FieldUnknownImage,
    /// `422`: a field of a create or an update names a record that does not
    /// exist or is in the trash. `field`: the field.
    FieldUnavailableRecord,
    /// `422`: a whole number of a create or an update is outside the range
    /// that its column takes. `field`: the field; `params`: `min` and `max`,
    /// both included.
    FieldOutOfRange,
    /// `422`: a link of a create or an update is neither a path of the public
    /// site (`/...`) nor an absolute `http://` or `https://` address.
    /// `field`: the field.
    FieldInvalidLink,
    /// `422`: a field that names an image of the media library holds no
    /// path of one: `uploads/`, its folders and a file name with an image's
    /// extension (ADR 0015 §5). `field`: the field.
    FieldInvalidLibraryImage,
    /// `422`: a field that names a PDF file of the media library holds no
    /// path of one: `uploads/`, its folders and a file name that ends in
    /// `.pdf`. `field`: the field.
    FieldInvalidLibraryPdf,
    /// `422`: the media library's file is not in the folder that the field
    /// takes its files from, or one below it. `field`: the field; `params`:
    /// `folder`, the folder's path, such as `uploads/diaktoll`.
    FieldOutsideLibraryFolder,
    /// `422`: the media library has no file at the path that the field
    /// names, or reaches it only through a symbolic link. `field`: the field.
    FieldMissingLibraryFile,
    /// `422`: the media library's file that the field names does not hold a
    /// PDF: its content does not start with `%PDF-`, whatever its name says.
    /// `field`: the field.
    FieldNotPdf,
    /// `422`: an update says that its values were loaded from a revision that
    /// the record does not have. `field`: `revert_of`.
    InvalidRevertOf,
    /// `409`: the record was saved again after the version that the update,
    /// the upload or the state step is based on, so it would replace what
    /// someone else saved meanwhile (ADR 0064). Nothing was written; the
    /// editor loads the new version or saves over it on purpose with
    /// `overwrite`. `field`: none.
    RecordChanged,
    /// `409`: a live label already has the name, compared without regard to
    /// case; a label in the trash does not count. `field`: `name`;
    /// `params`: `name`, the name as sent, trimmed.
    #[serde(rename = "label.name_taken")]
    LabelNameTaken,
    /// `409`: a label cannot be restored from the trash, because a live
    /// label has its name, compared without regard to case. `params`:
    /// `name`, the live label's name.
    #[serde(rename = "label.restore_name_taken")]
    LabelRestoreNameTaken,
    /// `409`: an author cannot be deleted while a post that is not in the
    /// trash has it, a draft included. `params`: `posts`, the titles of the
    /// first few, and `count`, how many there are.
    #[serde(rename = "author.has_live_posts")]
    AuthorHasLivePosts,
    /// `409`: an author cannot be deleted for good while any post has it, one
    /// in the trash included. `params`: as for `author.has_live_posts`.
    #[serde(rename = "author.has_posts")]
    AuthorHasPosts,
    /// `422`: a post save without a date. `field`: `date`.
    #[serde(rename = "post.date_required")]
    PostDateRequired,
    /// `403`: publishing a post, or a save of a published one, also to
    /// unpublish it, or a move of a published post to the trash or its
    /// restore, by an account without `publish posts`.
    #[serde(rename = "post.published_locked")]
    PostPublishedLocked,
    /// `403`: a save that changes whether a post is featured, by an account
    /// without `publish posts`.
    #[serde(rename = "post.featured_requires_publish")]
    PostFeaturedRequiresPublish,
    /// `422`: a save of a post as published without an author, or with one
    /// that does not exist or is in the trash. `field`: `author_id`.
    #[serde(rename = "post.author_required")]
    PostAuthorRequired,
    /// `422`: a post save without an index image, a draft's too: a create
    /// without a file, or an edit that sends `null`. `field`: `index_image`.
    #[serde(rename = "post.index_image_required")]
    PostIndexImageRequired,
    /// `409`: a new preview token for a post that is published. Only a draft
    /// has a preview link; a published post is seen at its public address.
    #[serde(rename = "post.not_draft")]
    PostNotDraft,
    /// `409`: a post cannot be restored from the trash while its author is in
    /// the trash. `params`: `author`, the author's name.
    #[serde(rename = "post.restore_author_trashed")]
    PostRestoreAuthorTrashed,
    /// `422`: a page's URL-név (slug) holds a character other than the
    /// lowercase letters `a` to `z`, the digits and `-`. `field`: `slug`.
    #[serde(rename = "page.slug_invalid")]
    PageSlugInvalid,
    /// `409`: a page that is not in the trash already has the URL-név (slug).
    /// `field`: `slug`; `params`: `slug`, the slug that the save would have
    /// stored, typed or made from the title.
    #[serde(rename = "page.slug_taken")]
    PageSlugTaken,
    /// `409`: a copy of a page (Clone) whose slug, the source page's with the
    /// first free number, other saves took meanwhile, twice: the server makes
    /// it once more after the first refusal (ADR 0018 §2.4). Nothing was
    /// written, and copying again takes the next free number. `params`:
    /// `slug`, the slug that the copy would have stored last.
    #[serde(rename = "page.clone_slug_taken")]
    PageCloneSlugTaken,
    /// `409`: a page cannot be moved to the trash while a menu item that is
    /// not in the trash links it (ADR 0018 §2.5). `params`: `items`, the
    /// names of the first few items, and `count`, how many there are.
    #[serde(rename = "page.has_live_menu_items")]
    PageHasLiveMenuItems,
    /// `409`: a page cannot be deleted for good while any menu item links
    /// it, one in the trash included (ADR 0011 §6). `params`: as for
    /// `page.has_live_menu_items`.
    #[serde(rename = "page.has_menu_items")]
    PageHasMenuItems,
    /// `409`: a page in the trash cannot be restored while a page that is
    /// not in the trash has its URL-név (slug) (ADR 0011 §3). `params`:
    /// `slug`, the URL-név of the page in the trash, and `title`, the title of
    /// the page that has it (ADR 0018 §2.1).
    #[serde(rename = "page.restore_slug_taken")]
    PageRestoreSlugTaken,
    /// `422`: a menu item save sent a value for the target field that its
    /// kind does not use: a `link` for a `page_link`, or a `page_id` for an
    /// `internal_link` or an `external_link`. `field`: the field to clear.
    #[serde(rename = "menu.kind_mismatch")]
    MenuKindMismatch,
    /// `422`: the link of an `internal_link` does not start with a single `/`,
    /// or holds white space or a control character. `field`: `link`.
    #[serde(rename = "menu.internal_link_invalid")]
    MenuInternalLinkInvalid,
    /// `422`: the link of an `external_link` is no absolute `http://` or
    /// `https://` address with a host, or holds white space. `field`: `link`.
    #[serde(rename = "menu.external_link_invalid")]
    MenuExternalLinkInvalid,
    /// `422`: a menu item would be its own parent, or the child of one of its
    /// descendants. `field`: `parentId`, of a move to another parent (ADR
    /// 0018 §3.2, §3.3); a create names no item that could be the parent and
    /// an edit never moves one, so they never answer it.
    #[serde(rename = "menu.cycle")]
    MenuCycle,
    /// `422`: under the parent, the menu item, or one of the items under a
    /// moved one, would be deeper than the two levels of the „Információk
    /// menü”. `field`: `parent_id` of a create, `parentId` of a move.
    #[serde(rename = "menu.max_depth")]
    MenuMaxDepth,
    /// `409`: a menu item cannot be moved to the trash while menu items that
    /// are not in the trash are under it (ADR 0018 §3.3). `params`: `items`,
    /// the names of the first few items, and `count`, how many there are.
    #[serde(rename = "menu.has_children")]
    MenuHasChildren,
    /// `409`: a menu item cannot be deleted for good while any menu item is
    /// under it, one in the trash included (ADR 0011 §6). `params`: as for
    /// `menu.has_children`.
    #[serde(rename = "menu.has_any_children")]
    MenuHasAnyChildren,
    /// `409`: a menu item in the trash cannot be restored while the menu item
    /// that it was under is in the trash too (ADR 0011 §3). `params`:
    /// `parent`, that item's name.
    #[serde(rename = "menu.restore_parent_trashed")]
    MenuRestoreParentTrashed,
    /// `409`: a menu item in the trash cannot be restored under the item that
    /// it was under, because that item has moved under another one meanwhile
    /// and the menu has two levels, or because items under the trashed one
    /// are not in the trash (ADR 0090). `params`: `parent`, that item's name.
    #[serde(rename = "menu.restore_max_depth")]
    MenuRestoreMaxDepth,
    /// `409`: a menu item in the trash cannot be restored while the page that
    /// it links is in the trash (ADR 0011 §3, ADR 0018 §3.5). `params`:
    /// `page`, the page's title.
    #[serde(rename = "menu.restore_page_trashed")]
    MenuRestorePageTrashed,
    /// `422`: an event's end is before its start, compared as instants.
    /// `field`: `ends_at`.
    #[serde(rename = "event.ends_before_start")]
    EventEndsBeforeStart,
    /// `422`: a canteen day save holds fewer than two or more than three
    /// dishes, or more than three slots (parity CAN-02, ADR 0018 §4.1).
    /// `field`: `dish_ids`.
    #[serde(rename = "canteen.dish_count")]
    CanteenDishCount,
    /// `422`: a slot of a canteen day save holds a dish that an earlier slot
    /// holds too: a dish is on a day once. `field`: the later slot's path,
    /// such as `dish_ids.2`.
    #[serde(rename = "canteen.dish_repeated")]
    CanteenDishRepeated,
    /// `409`: another live canteen day has the date (ADR 0018 §4.1, the
    /// index `canteen_days_live_date`). `field`: `date`.
    #[serde(rename = "canteen.date_taken")]
    CanteenDateTaken,
    /// `422`: a row of a week save names a date that is not a Monday to
    /// Friday of the week that the path names (parity NEW-11, ADR 0018
    /// §4.4). `field`: the row's date, such as `days.2.date`.
    #[serde(rename = "canteen.date_outside_week")]
    CanteenDateOutsideWeek,
    /// `422`: a row of a week save names the date of an earlier row: a week
    /// save writes each day once (ADR 0018 §4.4). `field`: the later row's
    /// date, such as `days.3.date`.
    #[serde(rename = "canteen.date_repeated")]
    CanteenDateRepeated,
    /// `409`: a dish cannot be moved to the trash while a canteen day that
    /// is not in the trash uses it (ADR 0018 §4.1). `params`: `days`, the
    /// dates of the latest few days, and `count`, how many there are.
    #[serde(rename = "dish.has_live_days")]
    DishHasLiveDays,
    /// `409`: a dish cannot be deleted for good while any canteen day uses
    /// it, one in the trash included (ADR 0011 §6). `params`: as for
    /// `dish.has_live_days`.
    #[serde(rename = "dish.has_days")]
    DishHasDays,
    /// `409`: a canteen day cannot be restored while another live day has
    /// its date (ADR 0011 §3, ADR 0018 §4.1, the index
    /// `canteen_days_live_date`). `params`: `date`, the day as ADR 0021 §5
    /// writes it.
    #[serde(rename = "canteen.restore_date_taken")]
    CanteenRestoreDateTaken,
    /// `409`: a canteen day cannot be restored while one of its dishes is in
    /// the trash (ADR 0011 §3). `params`: `dishes`, the names of those in
    /// the trash, in quotation marks.
    #[serde(rename = "canteen.restore_dish_trashed")]
    CanteenRestoreDishTrashed,
    /// `409`: the dish picker's inline create of a dish whose name a live
    /// dish of the course has, compared without regard to case and accents
    /// (ADR 0018 §4.3). `field`: `name`; `params`: `name`, that dish's name,
    /// and `id`, its id, which the picker offers instead.
    #[serde(rename = "dish.name_taken")]
    DishNameTaken,
    /// `422`: a save of the site settings holds more phone numbers than the
    /// record takes. `field`: `phones`; `params`: `max`, the limit.
    #[serde(rename = "site_settings.too_many_phones")]
    SiteSettingsTooManyPhones,
    /// `422`: a phone number of the site settings holds a character other
    /// than the digits, the space and `+ ( ) / -`, or holds no digit, such
    /// as `-` or `( )`. One code for the whole format, whose message states
    /// it. `field`: the number's path, such as `phones.0.number`.
    #[serde(rename = "site_settings.phone_invalid")]
    SiteSettingsPhoneInvalid,
    /// `422`: the OM identifier of the site settings is not exactly six
    /// digits. `field`: `om_identifier`.
    #[serde(rename = "site_settings.om_identifier_invalid")]
    SiteSettingsOmIdentifierInvalid,
    /// `409`: another account, one in the trash included, already has the
    /// e-mail address, compared without regard to case. `field`: `email`;
    /// `params`: `email`, the address as sent, trimmed.
    #[serde(rename = "user.email_taken")]
    UserEmailTaken,
    /// `403`: a save in the user editor that changes the e-mail address of
    /// the account that makes it. `PUT /api/admin/account` changes that one,
    /// with the current password. `field`: `email`.
    #[serde(rename = "user.own_email")]
    UserOwnEmail,
    /// `403`: a save in the user editor that changes the roles or the extra
    /// grants of the account that makes it. `field`: the refused list,
    /// `roles` or `extra_permissions`, as for the next three.
    #[serde(rename = "user.own_grants")]
    UserOwnGrants,
    /// `403`: a save by an account without the `admin` role that gives or
    /// takes that role, or changes the roles of an account that holds it.
    #[serde(rename = "user.admin_role")]
    UserAdminRole,
    /// `403`: a save that gives a role or an extra grant with a permission
    /// that the account that makes it does not hold.
    #[serde(rename = "user.grant_not_held")]
    UserGrantNotHeld,
    /// `403`: the last active, live holder of the `admin` role would lose it
    /// (`field`: `roles`), be deactivated or be moved to the trash (no
    /// `field`).
    #[serde(rename = "user.last_admin")]
    UserLastAdmin,
    /// `403`: an account without the `admin` role issued a credential for an
    /// account that has it, deactivated, activated, deleted or restored such
    /// an account, or reset its two-factor sign-in.
    #[serde(rename = "user.admin_account")]
    UserAdminAccount,
    /// `403`: an account issued a credential for itself. It changes its own
    /// password with the current one, at `POST /api/admin/auth/change-password`.
    #[serde(rename = "user.own_credential")]
    UserOwnCredential,
    /// `403`: an account issued a credential for an account that holds a
    /// permission, through a role or an extra grant, that the issuer does not
    /// hold, or reset such an account's two-factor sign-in. An admin, or an
    /// account manager who holds all of them, does it.
    #[serde(rename = "user.more_rights")]
    UserMoreRights,
    /// `403`: an account deactivated, activated or deleted itself.
    #[serde(rename = "user.own_state")]
    UserOwnState,
    /// `403`: an account cleared its own sign-in lock („Zárolás feloldása”,
    /// `crate::domain::authz::check_unlock`).
    #[serde(rename = "user.own_unlock")]
    UserOwnUnlock,
    /// `403`: an account without the `admin` role cleared the sign-in lock of an
    /// account that has it („Zárolás feloldása”, ADR 0006 §5, ADR 0007 §6).
    #[serde(rename = "user.admin_unlock")]
    UserAdminUnlock,
    /// `403`: an account cleared the sign-in lock of an account that holds a
    /// permission, through a role or an extra grant, that it does not hold
    /// („Zárolás feloldása”, ADR 0071 §2). An admin, or an account manager who
    /// holds all of them, clears it.
    #[serde(rename = "user.more_rights_unlock")]
    UserMoreRightsUnlock,
    /// `403`: an account reset its own two-factor sign-in. It turns it off on
    /// its own account page, with the password and a code, at
    /// `POST /api/admin/account/totp/disable`.
    #[serde(rename = "user.own_totp_reset")]
    UserOwnTotpReset,
    /// `422`: a path that is not one of the media library: outside
    /// `uploads/`, or not a plain relative path. `field`: `path` or `parent`.
    #[serde(rename = "media.invalid_path")]
    MediaInvalidPath,
    /// `422`: the name of a new folder or file that holds a slash, a
    /// backslash or a control character, or starts with a dot. `field`:
    /// `name`, or `file` for an upload.
    #[serde(rename = "media.invalid_name")]
    MediaInvalidName,
    /// `422`: the name of a new folder or file that is too long for the
    /// volume. `field`: `name`, or `file` for an upload; `params`: `max`, the
    /// limit in bytes of UTF-8.
    #[serde(rename = "media.name_too_long")]
    MediaNameTooLong,
    /// `409`: the folder already has an entry with the new folder's name, or
    /// an entry with an upload's name that is no file, so that the upload
    /// cannot replace it. `field`: `name`, or `file` for an upload; `params`:
    /// `name`, the name as it would be stored.
    #[serde(rename = "media.name_taken")]
    MediaNameTaken,
    /// `422`: the media library does not accept the file: its extension is
    /// not on the allow-list, or its content is not what the extension says.
    /// `field`: `file`.
    #[serde(rename = "media.type_not_allowed")]
    MediaTypeNotAllowed,
    /// `409`: the folder already has a file with the upload's name, and the
    /// request did not say whether to replace it or to keep both. `field`:
    /// `file`; `params`: `name`, the name of the file that is there.
    #[serde(rename = "media.file_exists")]
    MediaFileExists,
    /// `422`: a rename, a move or a delete of `uploads` itself, the media
    /// library's top folder, whose path every address of the library starts
    /// with. `field`: `path` for a rename or a move; none in a delete's
    /// result, which names the path itself.
    #[serde(rename = "media.top_folder")]
    MediaTopFolder,
    /// `422`: a rename, a move or a delete of a folder that backend3 names by
    /// its path, or of one that holds such a folder: so far
    /// `uploads/diaktoll`, where every Diáktoll issue's PDF lies
    /// (`domain::media_paths::FIXED_FOLDERS`). `field`: as for
    /// `media.top_folder`.
    #[serde(rename = "media.fixed_folder")]
    MediaFixedFolder,
    /// `422`: a folder moved into itself or into a folder below it. `field`:
    /// `folder`.
    #[serde(rename = "media.move_into_itself")]
    MediaMoveIntoItself,
    /// `422`: a renamed file whose new name does not end in the extension of
    /// its old one, compared without ASCII case: the media server types a
    /// file by its extension, and a rename reads no content to check another
    /// one (ADR 0015 §6). `field`: `name`; no `params`: the admin's dialog
    /// names the extension before the rename, and the `description` names it
    /// for a script.
    #[serde(rename = "media.extension_changed")]
    MediaExtensionChanged,
    /// `409`: a restore from the media trash whose former path another entry
    /// has now, in either Unicode form: the restore never replaces it
    /// (ADR 0111 §3). `params`: `path`, the former path.
    #[serde(rename = "media.restore_taken")]
    MediaRestoreTaken,
    /// `409`: a restore from the media trash whose former folder is gone: the
    /// restore creates no folder, so the folder is restored or created first
    /// (ADR 0111 §3). `params`: `folder`, the folder's path.
    #[serde(rename = "media.restore_folder_missing")]
    MediaRestoreFolderMissing,
    /// `409`: a rename, a move, a delete or a permanent delete of a file that
    /// is the PDF or the cover of a Diáktoll issue, live or in the trash, or
    /// of a folder that holds one: the issue names the file by its path (ADR
    /// 0015 §5, ADR 0111 §1, §4). No `field`; `params`: `count`, how many
    /// issues there are; `ids` and `records`, the ids and the dates and
    /// titles of the first ones.
    #[serde(rename = "media.named_by_issues")]
    MediaNamedByIssues,
    /// `409`: the same for the image of a partner banner, live or in the
    /// trash. No `field`; `params`: as for `media.named_by_issues`, with the
    /// banners' places and alternative texts in `records`.
    #[serde(rename = "media.named_by_banners")]
    MediaNamedByBanners,
    /// `422`: a new password has fewer than 12 characters, counted as Unicode
    /// characters after NFC normalisation. `field`: the new password;
    /// `params`: `min`, the limit.
    #[serde(rename = "password.too_short")]
    PasswordTooShort,
    /// `422`: a new password has more than 128 characters, counted the same
    /// way. `field`: the new password; `params`: `max`, the limit.
    #[serde(rename = "password.too_long")]
    PasswordTooLong,
    /// `422`: a forced password change sent the current password as the new
    /// one, in this or another spelling of its accents. Only a right current
    /// password gets this answer. `field`: the new password.
    #[serde(rename = "password.unchanged")]
    PasswordUnchanged,
    /// `409`: two-factor sign-in is on already, so a new set-up cannot start
    /// or be confirmed; it has to be turned off first.
    #[serde(rename = "totp.already_enabled")]
    TotpAlreadyEnabled,
    /// `409`: two-factor sign-in is off already, so there is nothing to turn
    /// off or to reset.
    #[serde(rename = "totp.not_enabled")]
    TotpNotEnabled,
    /// `409`: no set-up was started, so there is no secret to confirm.
    #[serde(rename = "totp.not_started")]
    TotpNotStarted,
    /// `422`: a code is not six digits, once its white space is dropped.
    /// `field`: the code.
    #[serde(rename = "totp.code_malformed")]
    TotpCodeMalformed,
    /// `422`: the code that should confirm a set-up is not the new secret's
    /// code now. `field`: the code.
    #[serde(rename = "totp.code_wrong")]
    TotpCodeWrong,
    /// `422`: a recovery code is not ten characters of its alphabet, once its
    /// white space and hyphens are dropped (`domain::recovery_codes`).
    /// `field`: the recovery code.
    #[serde(rename = "totp.recovery_code_malformed")]
    TotpRecoveryCodeMalformed,
    /// `422`: a reset link sets no password. It is unknown, used or expired,
    /// a newer one replaced it, or the account or its issuer changed
    /// meanwhile; the body never says which
    /// (`crate::controllers::admin::credentials::reset_password` says what its
    /// time shows, and to whom).
    #[serde(rename = "reset.invalid_or_expired")]
    ResetInvalidOrExpired,
}

impl ErrorCode {
    /// The HTTP status code that goes with this error code (ADR 0021 §4).
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "a table, not logic: one status per error code, all in one place for review"
    )]
    pub const fn status(self) -> u16 {
        match self {
            Self::NotFound => 404,
            // ADR 0021 §4: 401 is "no valid session"; a failed sign-in is one.
            // A wrong current password of a signed-in account counts as
            // one on the sign-in throttle (ADR 0023 §3), so it answers the
            // same; the admin tells it from an ended session by the code.
            Self::InvalidCredentials | Self::Unauthorized => 401,
            // ADR 0021 §4: 403 is a permission or record-level refusal
            // (ADR 0007 §5). ADR 0006 §3 answers a write from a foreign
            // origin with 403 as well (ADR 0044): the session is valid or
            // not looked at, so it is no 401, which would sign the admin out.
            // ADR 0006 §3 gives `password_change_required` its 403.
            Self::Forbidden
            | Self::PasswordChangeRequired
            | Self::OriginMismatch
            | Self::PostPublishedLocked
            | Self::PostFeaturedRequiresPublish
            | Self::UserOwnEmail
            | Self::UserOwnGrants
            | Self::UserAdminRole
            | Self::UserGrantNotHeld
            | Self::UserLastAdmin
            | Self::UserAdminAccount
            | Self::UserOwnCredential
            | Self::UserMoreRights
            | Self::UserOwnState
            | Self::UserOwnUnlock
            | Self::UserAdminUnlock
            | Self::UserMoreRightsUnlock
            | Self::UserOwnTotpReset => 403,
            // ADR 0021 §4's 429 row.
            Self::TooManyAttempts => 429,
            // ADR 0021 §4 has no row for it. 503 Service Unavailable with
            // `Retry-After` (RFC 9110 §15.6.4): a temporary overload, and
            // nothing in the request is wrong (research: DECISIONS
            // R41 (D183); ADR 0057 §2).
            Self::ServerBusy => 503,
            // ADR 0021 §4 has no row for it; 413 with the JSON envelope
            // follows ADR 0015 §6, whose upload limit answers it (D74).
            Self::BodyTooLarge => 413,
            // ADR 0021 §4's row for submitted values that fail validation.
            // A body that is not the DTO's JSON is read as such a value
            // (research: DECISIONS R15 (D74)). The size, attribute and depth
            // limits of a rich-text body are content rules, checked after the
            // request body limit let the request in, so they are 422 like the
            // other findings of a body (editor.md §7.6), not 413. So is an
            // uploaded file that the image rules refuse.
            Self::InvalidBody
            | Self::ImageAltMissing
            | Self::ImageSrcRejected
            | Self::EmbedRejected
            | Self::IframeContent
            | Self::ContentTooLarge
            | Self::ContentTooDeep
            | Self::ContentNotNormalisable
            | Self::ImageNotAllowed
            | Self::ImageTypeMismatch
            | Self::ImageCorrupt
            | Self::ImageTooManyPixels
            | Self::ImageAnimationTooLarge
            | Self::ImageTooManyScans
            // A list request's query is submitted values too: the parity
            // row SHR-02 and the list contract refuse a page size or a sort
            // field outside the allow-list, and ADR 0021 §4 has no 400 row.
            | Self::InvalidPage
            | Self::InvalidPerPage
            | Self::InvalidSort
            | Self::InvalidOrder
            | Self::UnknownFilter
            | Self::InvalidFilter
            // ADR 0020 §3's "Term, admin" row.
            | Self::SearchTermTooLong
            | Self::SearchInvalidTerm
            // The write contract: a submitted value that cannot be stored
            // (SHR-13).
            | Self::FieldRequired
            | Self::FieldTooLong
            | Self::FieldTooShort
            | Self::FieldInvalidCharacter
            | Self::FieldInvalidColor
            | Self::FieldInvalidDay
            | Self::FieldInvalidTime
            | Self::FieldInvalidEmail
            | Self::FieldUnknownImage
            | Self::FieldUnavailableRecord
            | Self::FieldOutOfRange
            | Self::FieldInvalidLink
            | Self::FieldInvalidLibraryImage
            | Self::FieldInvalidLibraryPdf
            | Self::FieldOutsideLibraryFolder
            | Self::FieldMissingLibraryFile
            | Self::FieldNotPdf
            | Self::InvalidRevertOf
            | Self::PostDateRequired
            | Self::PostAuthorRequired
            | Self::PostIndexImageRequired
            | Self::PageSlugInvalid
            | Self::MenuKindMismatch
            | Self::MenuInternalLinkInvalid
            | Self::MenuExternalLinkInvalid
            | Self::MenuCycle
            | Self::MenuMaxDepth
            | Self::EventEndsBeforeStart
            | Self::CanteenDishCount
            | Self::CanteenDishRepeated
            | Self::CanteenDateOutsideWeek
            | Self::CanteenDateRepeated
            | Self::SiteSettingsTooManyPhones
            | Self::SiteSettingsPhoneInvalid
            | Self::SiteSettingsOmIdentifierInvalid
            | Self::MediaInvalidPath
            | Self::MediaInvalidName
            | Self::MediaNameTooLong
            | Self::MediaTypeNotAllowed
            | Self::MediaTopFolder
            | Self::MediaFixedFolder
            | Self::MediaMoveIntoItself
            | Self::MediaExtensionChanged
            // The password rule (ADR 0006 §6).
            | Self::PasswordTooShort
            | Self::PasswordTooLong
            | Self::PasswordUnchanged
            // A typed code of two-factor sign-in (ADR 0006 §6).
            | Self::TotpCodeMalformed
            | Self::TotpCodeWrong
            | Self::TotpRecoveryCodeMalformed
            // A one-time reset link (ADR 0006 §5).
            | Self::ResetInvalidOrExpired => 422,
            // ADR 0021 §4's 409 row: a uniqueness rule that the stored
            // rows, or the folder on the volume, decide, not the submitted
            // value alone, and rows that depend on the target.
            Self::LabelNameTaken
            | Self::LabelRestoreNameTaken
            | Self::AuthorHasLivePosts
            | Self::AuthorHasPosts
            | Self::PostNotDraft
            | Self::PostRestoreAuthorTrashed
            | Self::PageSlugTaken
            | Self::PageCloneSlugTaken
            | Self::PageHasLiveMenuItems
            | Self::PageHasMenuItems
            | Self::PageRestoreSlugTaken
            | Self::MenuHasChildren
            | Self::MenuHasAnyChildren
            | Self::MenuRestoreParentTrashed
            | Self::MenuRestoreMaxDepth
            | Self::MenuRestorePageTrashed
            | Self::CanteenDateTaken
            | Self::DishHasLiveDays
            | Self::DishHasDays
            | Self::CanteenRestoreDateTaken
            | Self::CanteenRestoreDishTrashed
            | Self::DishNameTaken
            | Self::UserEmailTaken
            | Self::MediaNameTaken
            | Self::MediaFileExists
            | Self::MediaRestoreTaken
            | Self::MediaRestoreFolderMissing
            | Self::MediaNamedByIssues
            | Self::MediaNamedByBanners
            // The stored state of the account's two-factor sign-in, which
            // another tab or browser may have changed meanwhile.
            // A record saved again since the version that a save is based on
            // (ADR 0064): the stored row decides, as for a uniqueness rule.
            | Self::RecordChanged
            | Self::TotpAlreadyEnabled
            | Self::TotpNotEnabled
            | Self::TotpNotStarted => 409,
            // ADR 0021 §4 has no row for it, and ADR 0015 §6 asks only for
            // a clear message. 507 Insufficient Storage (RFC 4918 §11.5):
            // the server cannot store what the request needs, and nothing
            // in the request is wrong. Kept as built by the maintainer
            // (research: DECISIONS R24 (D121)).
            Self::InsufficientStorage => 507,
        }
    }

    /// The English description sent with this code when the caller has no
    /// more specific text.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "a table, not logic: one text per error code, all in one place for review"
    )]
    pub const fn default_description(self) -> &'static str {
        match self {
            // The same text as Loco's `ErrorDetail` and the public API.
            Self::NotFound => "Resource was not found",
            Self::InvalidCredentials => "The e-mail address or the password is wrong",
            Self::InvalidBody => "The request body is not the JSON this endpoint takes",
            Self::BodyTooLarge => "The request body is larger than the limit",
            Self::ImageAltMissing => "An image has no alt text",
            Self::ImageSrcRejected => {
                "An image has no source that is an uploaded image under the upload prefix"
            }
            Self::EmbedRejected => "An embed is not a YouTube or Padlet embed",
            Self::IframeContent => "An embed holds content",
            Self::ContentTooLarge => "The content is larger than the limit",
            Self::ContentTooDeep => "The content nests elements deeper than the limit",
            Self::ContentNotNormalisable => "The content did not reach a fixed point",
            // Not Loco's "You do not have permission to access this
            // resource": that reads as a 403, and a 401 means "sign in".
            Self::Unauthorized => "There is no valid admin session; sign in again",
            // Loco's 403 text, "You do not have permission to access this
            // resource", reads the same; this one names the account, so a
            // script with a Bearer token knows that signing in again does
            // not help.
            Self::Forbidden => "The signed-in account may not perform this operation",
            Self::PasswordChangeRequired => {
                "The account must set a new password first; sign in to the admin in a browser"
            }
            Self::OriginMismatch => {
                "The request does not come from the admin's origin; a write with the session \
                 cookie must carry it in the Origin header"
            }
            Self::TooManyAttempts => {
                "Too many failed attempts; try again after the seconds in the Retry-After header"
            }
            Self::ServerBusy => {
                "The server is busy and did not complete the request; try again after the \
                 seconds in the Retry-After header"
            }
            Self::ImageNotAllowed => "Only JPEG, PNG, GIF and WebP images are accepted",
            Self::ImageTypeMismatch => "The file content does not match its extension",
            Self::ImageCorrupt => "The image is corrupt",
            Self::ImageTooManyPixels => "The image has more pixels than the pixel budget",
            Self::ImageAnimationTooLarge => "The animation has too many frames or pixels",
            Self::ImageTooManyScans => "The JPEG image has too many scans",
            Self::InsufficientStorage => "There is not enough free space to store the upload",
            // A refused list request sends its refusal's own text, which
            // names the parameter (`dtos::admin::list`); these are the
            // fallbacks.
            Self::InvalidPage => "The page number is not valid",
            Self::InvalidPerPage => "The page size is not valid",
            Self::InvalidSort => "The list cannot be sorted on this field",
            Self::InvalidOrder => "The sort direction is not valid",
            Self::UnknownFilter => "The list has no such filter",
            Self::InvalidFilter => "The filter value is not valid",
            Self::SearchTermTooLong => "The search term is longer than 200 characters",
            Self::SearchInvalidTerm => "The search term holds the character U+0000",
            // A refused field sends its refusal's own text, which names the
            // field and the rule (`dtos::admin::write`); these are the
            // fallbacks.
            Self::FieldRequired => "The field is required",
            Self::FieldTooLong => "The field is longer than its limit",
            Self::FieldTooShort => "The field is shorter than its least length",
            Self::FieldInvalidCharacter => "The field holds a character that cannot be stored",
            Self::FieldInvalidColor => "The colour is not of the form #rrggbb",
            Self::FieldInvalidDay => "The day cannot be stored",
            Self::FieldInvalidTime => {
                "The time cannot be stored: the clocks skip it when summer time starts"
            }
            Self::FieldInvalidEmail => "The e-mail address is not valid",
            Self::FieldUnknownImage => "The record never had this image",
            Self::FieldUnavailableRecord => {
                "The field names a record that does not exist or is in the trash"
            }
            Self::FieldOutOfRange => "The number is outside the range that the field takes",
            Self::FieldInvalidLink => {
                "The link is neither a path of the site nor an absolute http(s) address"
            }
            Self::FieldInvalidLibraryImage => "The field names no image of the media library",
            Self::FieldInvalidLibraryPdf => "The field names no PDF file of the media library",
            Self::FieldOutsideLibraryFolder => {
                "The media library's file is not in the folder that the field takes its files from"
            }
            Self::FieldMissingLibraryFile => "The media library has no file at this path",
            Self::FieldNotPdf => "The file's content is not a PDF",
            Self::InvalidRevertOf => "The record has no such revision to revert to",
            Self::RecordChanged => {
                "The record was saved again after the version that this save is based on"
            }
            Self::LabelNameTaken => {
                "A label that is not in the trash already has this name, compared without regard \
                 to case"
            }
            Self::LabelRestoreNameTaken => {
                "The label cannot be restored: a live label has its name (compared without case)"
            }
            Self::AuthorHasLivePosts => {
                "The author cannot be deleted: posts that are not in the trash have it"
            }
            Self::AuthorHasPosts => {
                "The author cannot be deleted for good: posts, live or in the trash, have it"
            }
            Self::PostDateRequired => "The post's date is required",
            Self::PostPublishedLocked => {
                "Publishing a post, and saving, deleting or restoring a published one, need the \
                 permission `publish posts`"
            }
            Self::PostFeaturedRequiresPublish => {
                "Changing whether a post is featured needs the permission `publish posts`"
            }
            // The refusal sends its own text, which names the field
            // (`dtos::admin::posts`); these are the fallbacks.
            Self::PostAuthorRequired => "A published post needs an author that is not in the trash",
            Self::PostIndexImageRequired => "A post needs an index image",
            Self::PostNotDraft => {
                "Only a draft has a preview link to replace; the post is published"
            }
            Self::PostRestoreAuthorTrashed => {
                "The post cannot be restored while its author is in the trash; restore the author first"
            }
            Self::PageSlugInvalid => {
                "The slug may hold only the lowercase letters a to z, the digits and hyphens"
            }
            Self::PageSlugTaken => "A page that is not in the trash already has this slug",
            Self::PageCloneSlugTaken => {
                "Other saves took the slug of the copy meanwhile; nothing was copied, so copy again"
            }
            Self::PageHasLiveMenuItems => {
                "The page cannot be moved to the trash while menu items link it"
            }
            Self::PageHasMenuItems => {
                "The page cannot be deleted for good while menu items, also in the trash, link it"
            }
            Self::PageRestoreSlugTaken => {
                "The page cannot be restored while a page that is not in the trash has its slug"
            }
            // The refusal sends its own text, which names the field
            // (`dtos::admin::menu_items`); these are the fallbacks.
            Self::MenuKindMismatch => {
                "The field has a value, but the menu item's kind does not use it"
            }
            Self::MenuInternalLinkInvalid => {
                "An internal link must start with a single / and hold no white space"
            }
            Self::MenuExternalLinkInvalid => {
                "An external link must be an absolute http:// or https:// address with a host"
            }
            Self::MenuCycle => {
                "A menu item cannot be placed under itself or under one of its own items"
            }
            Self::MenuMaxDepth => "The menu has at most two levels",
            Self::MenuHasChildren => {
                "The menu item cannot be moved to the trash while menu items are under it"
            }
            Self::MenuHasAnyChildren => {
                "The menu item cannot be deleted for good while menu items, also in the trash, are under it"
            }
            Self::MenuRestoreParentTrashed => {
                "The menu item cannot be restored while the item that it was under is in the trash"
            }
            Self::MenuRestoreMaxDepth => {
                "The menu item cannot be restored under its item: the menu has at most two levels"
            }
            Self::MenuRestorePageTrashed => {
                "The menu item cannot be restored while the page that it links is in the trash"
            }
            Self::EventEndsBeforeStart => "The event's end is before its start",
            Self::CanteenDishCount => "A canteen day has at least two and at most three dishes",
            Self::CanteenDishRepeated => "A dish is on a canteen day once",
            Self::CanteenDateTaken => "Another canteen day has this date",
            Self::CanteenDateOutsideWeek => "The day is not a Monday to Friday of the week",
            Self::CanteenDateRepeated => "The week save names this day in another row too",
            Self::DishHasLiveDays => {
                "The dish cannot be moved to the trash while canteen days use it"
            }
            Self::DishHasDays => {
                "The dish cannot be deleted for good while canteen days, also in the trash, use it"
            }
            Self::CanteenRestoreDateTaken => {
                "The canteen day cannot be restored while another canteen day has its date"
            }
            Self::CanteenRestoreDishTrashed => {
                "The canteen day cannot be restored while one of its dishes is in the trash; \
                 restore the dish first"
            }
            Self::DishNameTaken => {
                "A dish of this course has this name already, compared without regard to case and \
                 accents"
            }
            Self::SiteSettingsTooManyPhones => "The site settings hold too many phone numbers",
            Self::SiteSettingsPhoneInvalid => {
                "A phone number must hold at least one digit, and only the digits, spaces and the \
                 characters + ( ) / -"
            }
            Self::SiteSettingsOmIdentifierInvalid => "The OM identifier must be exactly six digits",
            Self::UserEmailTaken => {
                "Another account already has this e-mail address, compared without regard to case"
            }
            Self::UserOwnEmail => {
                "The own e-mail address changes only in the own account, with the current password"
            }
            Self::UserOwnGrants => "An account cannot change its own roles or extra grants",
            Self::UserAdminRole => {
                "Only a holder of the admin role gives or takes it, or changes the roles of an \
                 account that holds it"
            }
            Self::UserGrantNotHeld => {
                "A role or an extra grant that gives a permission can be given only by an account \
                 that holds the permission"
            }
            Self::UserLastAdmin => {
                "The last active admin cannot lose the admin role, be deactivated or be deleted"
            }
            Self::UserAdminAccount => {
                "Only an account with the admin role can do this to an account that has it"
            }
            Self::UserOwnCredential => {
                "No account issues a credential for itself; it changes its own password"
            }
            Self::UserMoreRights => {
                "A credential, or a two-factor sign-in reset, is only for an account whose every \
                 permission the account that does it holds"
            }
            Self::UserOwnState => "An account cannot deactivate, activate or delete itself",
            Self::UserOwnUnlock => "An account cannot clear its own sign-in lock",
            Self::UserAdminUnlock => {
                "Only an account with the admin role can clear the sign-in lock of an account that \
                 has it"
            }
            Self::UserMoreRightsUnlock => {
                "A sign-in lock can be cleared only for an account whose every permission the \
                 account that clears it holds"
            }
            Self::UserOwnTotpReset => {
                "An account cannot reset its own two-factor sign-in; it turns it off on its own \
                 account page"
            }
            Self::MediaInvalidPath => "The path is not one of the media library",
            Self::MediaInvalidName => {
                "The name holds a slash, a backslash or a control character, or starts with a dot"
            }
            Self::MediaNameTooLong => "The name is longer than 255 bytes",
            Self::MediaNameTaken => "The folder already has an entry with this name",
            Self::MediaTypeNotAllowed => "The media library does not accept this type of file",
            Self::MediaFileExists => {
                "The folder already has a file with this name; choose to replace it or to keep both"
            }
            Self::MediaTopFolder => {
                "The media library's top folder, uploads, cannot be renamed, moved or deleted"
            }
            Self::MediaFixedFolder => {
                "A folder that backend3 names by its path, such as uploads/diaktoll of the Diáktoll \
                 issues' PDFs, cannot be renamed, moved or deleted"
            }
            Self::MediaMoveIntoItself => {
                "A folder cannot be moved into itself or into a folder below it"
            }
            Self::MediaExtensionChanged => "A renamed file keeps the extension of its old name",
            Self::MediaRestoreTaken => {
                "Another entry has the former path of the item now; rename or delete it first"
            }
            Self::MediaRestoreFolderMissing => {
                "The folder that held the item is gone; restore or create it first"
            }
            Self::MediaNamedByIssues => {
                "Diáktoll issues name the file, or a file in the folder, by its path; choose \
                 another file there first"
            }
            Self::MediaNamedByBanners => {
                "Partner banners name the file, or a file in the folder, by its path; choose \
                 another image there first"
            }
            Self::PasswordTooShort => "The new password has fewer than 12 characters",
            Self::PasswordTooLong => "The new password has more than 128 characters",
            Self::PasswordUnchanged => "The new password is the same as the current one",
            Self::TotpAlreadyEnabled => {
                "Two-factor sign-in is on already; turn it off before a new set-up"
            }
            Self::TotpNotEnabled => "Two-factor sign-in is off already",
            Self::TotpNotStarted => "No two-factor set-up was started; start one first",
            Self::TotpCodeMalformed => "The code is not six digits",
            Self::TotpCodeWrong => {
                "The code is not the authenticator app's current code for the new secret"
            }
            Self::TotpRecoveryCodeMalformed => "The recovery code is not ten letters and digits",
            Self::ResetInvalidOrExpired => "The reset link is invalid or has expired",
        }
    }
}

/// A value for a placeholder of the Hungarian message template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ErrorParam {
    /// A text value, for example a slug.
    Text(String),
    /// A number, for example a count of days. Values stay below 2^53, the
    /// largest integer JSON readers handle exactly (ADR 0005 §3).
    Number(i64),
}

/// The admin API error body: `{ error, description, field, params }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct ErrorEnvelope {
    /// The stable error code.
    pub error: ErrorCode,
    /// English free text for script clients and logs.
    pub description: String,
    /// The request field the error belongs to, spelt as the DTO serializes
    /// it, or `null` for an error on the whole request. A field of one item
    /// of a list is named by its path, such as `phones.0.number`.
    pub field: Option<String>,
    /// Named values for the placeholders of the message; `{}` when none.
    #[ts(type = "Record<string, string | number>")]
    pub params: BTreeMap<String, ErrorParam>,
}

impl ErrorEnvelope {
    /// An envelope for `code` with its default description, no field and no
    /// parameters.
    ///
    /// - `code`: the error code to report.
    #[must_use]
    pub fn new(code: ErrorCode) -> Self {
        Self {
            error: code,
            description: code.default_description().to_owned(),
            field: None,
            params: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn not_found_envelope_serializes_exactly() {
        let envelope = ErrorEnvelope::new(ErrorCode::NotFound);
        assert_eq!(
            serde_json::to_value(&envelope).expect("serializes"),
            json!({
                "error": "not_found",
                "description": "Resource was not found",
                "field": null,
                "params": {}
            })
        );
    }

    #[test]
    fn field_and_params_serialize_in_key_order() {
        let mut envelope = ErrorEnvelope::new(ErrorCode::NotFound);
        envelope.field = Some("parentId".to_owned());
        envelope
            .params
            .insert("slug".to_owned(), ErrorParam::Text("hirek".to_owned()));
        envelope
            .params
            .insert("days".to_owned(), ErrorParam::Number(12));
        assert_eq!(
            serde_json::to_string(&envelope).expect("serializes"),
            r#"{"error":"not_found","description":"Resource was not found","field":"parentId","params":{"days":12,"slug":"hirek"}}"#
        );
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "a table, not logic: one row per error code, all in one place for review"
    )]
    fn codes_map_to_statuses() {
        for (code, status, wire) in [
            (ErrorCode::NotFound, 404, "not_found"),
            (ErrorCode::InvalidCredentials, 401, "invalid_credentials"),
            (ErrorCode::InvalidBody, 422, "invalid_body"),
            (ErrorCode::BodyTooLarge, 413, "body_too_large"),
            (ErrorCode::ImageAltMissing, 422, "image_alt_missing"),
            (ErrorCode::ImageSrcRejected, 422, "image_src_rejected"),
            (ErrorCode::EmbedRejected, 422, "embed_rejected"),
            (ErrorCode::IframeContent, 422, "iframe_content"),
            (ErrorCode::ContentTooLarge, 422, "content_too_large"),
            (ErrorCode::ContentTooDeep, 422, "content_too_deep"),
            (
                ErrorCode::ContentNotNormalisable,
                422,
                "content_not_normalisable",
            ),
            (ErrorCode::Unauthorized, 401, "unauthorized"),
            (ErrorCode::Forbidden, 403, "forbidden"),
            (
                ErrorCode::PasswordChangeRequired,
                403,
                "password_change_required",
            ),
            (ErrorCode::OriginMismatch, 403, "origin_mismatch"),
            (ErrorCode::TooManyAttempts, 429, "too_many_attempts"),
            (ErrorCode::ImageNotAllowed, 422, "image_not_allowed"),
            (ErrorCode::ImageTypeMismatch, 422, "image_type_mismatch"),
            (ErrorCode::ImageCorrupt, 422, "image_corrupt"),
            (ErrorCode::ImageTooManyPixels, 422, "image_too_many_pixels"),
            (
                ErrorCode::ImageAnimationTooLarge,
                422,
                "image_animation_too_large",
            ),
            (ErrorCode::ImageTooManyScans, 422, "image_too_many_scans"),
            (ErrorCode::InsufficientStorage, 507, "insufficient_storage"),
            (ErrorCode::InvalidPage, 422, "invalid_page"),
            (ErrorCode::InvalidPerPage, 422, "invalid_per_page"),
            (ErrorCode::InvalidSort, 422, "invalid_sort"),
            (ErrorCode::InvalidOrder, 422, "invalid_order"),
            (ErrorCode::UnknownFilter, 422, "unknown_filter"),
            (ErrorCode::InvalidFilter, 422, "invalid_filter"),
            (ErrorCode::SearchTermTooLong, 422, "search.term_too_long"),
            (ErrorCode::SearchInvalidTerm, 422, "search.invalid_term"),
            (ErrorCode::FieldRequired, 422, "field_required"),
            (ErrorCode::FieldTooLong, 422, "field_too_long"),
            (ErrorCode::FieldTooShort, 422, "field_too_short"),
            (
                ErrorCode::FieldInvalidCharacter,
                422,
                "field_invalid_character",
            ),
            (ErrorCode::FieldInvalidColor, 422, "field_invalid_color"),
            (ErrorCode::FieldInvalidDay, 422, "field_invalid_day"),
            (ErrorCode::FieldInvalidTime, 422, "field_invalid_time"),
            (ErrorCode::FieldInvalidEmail, 422, "field_invalid_email"),
            (ErrorCode::FieldUnknownImage, 422, "field_unknown_image"),
            (
                ErrorCode::FieldUnavailableRecord,
                422,
                "field_unavailable_record",
            ),
            (ErrorCode::FieldOutOfRange, 422, "field_out_of_range"),
            (ErrorCode::FieldInvalidLink, 422, "field_invalid_link"),
            (
                ErrorCode::FieldInvalidLibraryImage,
                422,
                "field_invalid_library_image",
            ),
            (
                ErrorCode::FieldInvalidLibraryPdf,
                422,
                "field_invalid_library_pdf",
            ),
            (
                ErrorCode::FieldOutsideLibraryFolder,
                422,
                "field_outside_library_folder",
            ),
            (
                ErrorCode::FieldMissingLibraryFile,
                422,
                "field_missing_library_file",
            ),
            (ErrorCode::FieldNotPdf, 422, "field_not_pdf"),
            (ErrorCode::InvalidRevertOf, 422, "invalid_revert_of"),
            (ErrorCode::RecordChanged, 409, "record_changed"),
            (ErrorCode::LabelNameTaken, 409, "label.name_taken"),
            (
                ErrorCode::LabelRestoreNameTaken,
                409,
                "label.restore_name_taken",
            ),
            (ErrorCode::AuthorHasLivePosts, 409, "author.has_live_posts"),
            (ErrorCode::AuthorHasPosts, 409, "author.has_posts"),
            (ErrorCode::PostDateRequired, 422, "post.date_required"),
            (ErrorCode::PostPublishedLocked, 403, "post.published_locked"),
            (
                ErrorCode::PostFeaturedRequiresPublish,
                403,
                "post.featured_requires_publish",
            ),
            (ErrorCode::PostAuthorRequired, 422, "post.author_required"),
            (
                ErrorCode::PostIndexImageRequired,
                422,
                "post.index_image_required",
            ),
            (ErrorCode::PostNotDraft, 409, "post.not_draft"),
            (
                ErrorCode::PostRestoreAuthorTrashed,
                409,
                "post.restore_author_trashed",
            ),
            (ErrorCode::PageSlugInvalid, 422, "page.slug_invalid"),
            (ErrorCode::PageSlugTaken, 409, "page.slug_taken"),
            (ErrorCode::PageCloneSlugTaken, 409, "page.clone_slug_taken"),
            (
                ErrorCode::PageHasLiveMenuItems,
                409,
                "page.has_live_menu_items",
            ),
            (ErrorCode::PageHasMenuItems, 409, "page.has_menu_items"),
            (
                ErrorCode::PageRestoreSlugTaken,
                409,
                "page.restore_slug_taken",
            ),
            (ErrorCode::MenuKindMismatch, 422, "menu.kind_mismatch"),
            (
                ErrorCode::MenuInternalLinkInvalid,
                422,
                "menu.internal_link_invalid",
            ),
            (
                ErrorCode::MenuExternalLinkInvalid,
                422,
                "menu.external_link_invalid",
            ),
            (ErrorCode::MenuCycle, 422, "menu.cycle"),
            (ErrorCode::MenuMaxDepth, 422, "menu.max_depth"),
            (ErrorCode::MenuHasChildren, 409, "menu.has_children"),
            (ErrorCode::MenuHasAnyChildren, 409, "menu.has_any_children"),
            (
                ErrorCode::MenuRestoreParentTrashed,
                409,
                "menu.restore_parent_trashed",
            ),
            (
                ErrorCode::MenuRestoreMaxDepth,
                409,
                "menu.restore_max_depth",
            ),
            (
                ErrorCode::MenuRestorePageTrashed,
                409,
                "menu.restore_page_trashed",
            ),
            (
                ErrorCode::EventEndsBeforeStart,
                422,
                "event.ends_before_start",
            ),
            (ErrorCode::CanteenDishCount, 422, "canteen.dish_count"),
            (ErrorCode::CanteenDishRepeated, 422, "canteen.dish_repeated"),
            (ErrorCode::CanteenDateTaken, 409, "canteen.date_taken"),
            (
                ErrorCode::CanteenDateOutsideWeek,
                422,
                "canteen.date_outside_week",
            ),
            (ErrorCode::CanteenDateRepeated, 422, "canteen.date_repeated"),
            (ErrorCode::DishHasLiveDays, 409, "dish.has_live_days"),
            (ErrorCode::DishHasDays, 409, "dish.has_days"),
            (
                ErrorCode::CanteenRestoreDateTaken,
                409,
                "canteen.restore_date_taken",
            ),
            (
                ErrorCode::CanteenRestoreDishTrashed,
                409,
                "canteen.restore_dish_trashed",
            ),
            (ErrorCode::DishNameTaken, 409, "dish.name_taken"),
            (
                ErrorCode::SiteSettingsTooManyPhones,
                422,
                "site_settings.too_many_phones",
            ),
            (
                ErrorCode::SiteSettingsPhoneInvalid,
                422,
                "site_settings.phone_invalid",
            ),
            (
                ErrorCode::SiteSettingsOmIdentifierInvalid,
                422,
                "site_settings.om_identifier_invalid",
            ),
            (ErrorCode::UserEmailTaken, 409, "user.email_taken"),
            (ErrorCode::UserOwnEmail, 403, "user.own_email"),
            (ErrorCode::UserOwnGrants, 403, "user.own_grants"),
            (ErrorCode::UserAdminRole, 403, "user.admin_role"),
            (ErrorCode::UserGrantNotHeld, 403, "user.grant_not_held"),
            (ErrorCode::UserLastAdmin, 403, "user.last_admin"),
            (ErrorCode::UserAdminAccount, 403, "user.admin_account"),
            (ErrorCode::UserOwnCredential, 403, "user.own_credential"),
            (ErrorCode::UserMoreRights, 403, "user.more_rights"),
            (ErrorCode::UserOwnState, 403, "user.own_state"),
            (ErrorCode::UserOwnUnlock, 403, "user.own_unlock"),
            (ErrorCode::UserAdminUnlock, 403, "user.admin_unlock"),
            (
                ErrorCode::UserMoreRightsUnlock,
                403,
                "user.more_rights_unlock",
            ),
            (ErrorCode::UserOwnTotpReset, 403, "user.own_totp_reset"),
            (ErrorCode::MediaInvalidPath, 422, "media.invalid_path"),
            (ErrorCode::MediaInvalidName, 422, "media.invalid_name"),
            (ErrorCode::MediaNameTooLong, 422, "media.name_too_long"),
            (ErrorCode::MediaNameTaken, 409, "media.name_taken"),
            (
                ErrorCode::MediaTypeNotAllowed,
                422,
                "media.type_not_allowed",
            ),
            (ErrorCode::MediaFileExists, 409, "media.file_exists"),
            (ErrorCode::MediaTopFolder, 422, "media.top_folder"),
            (ErrorCode::MediaFixedFolder, 422, "media.fixed_folder"),
            (
                ErrorCode::MediaMoveIntoItself,
                422,
                "media.move_into_itself",
            ),
            (
                ErrorCode::MediaExtensionChanged,
                422,
                "media.extension_changed",
            ),
            (ErrorCode::MediaRestoreTaken, 409, "media.restore_taken"),
            (
                ErrorCode::MediaRestoreFolderMissing,
                409,
                "media.restore_folder_missing",
            ),
            (ErrorCode::MediaNamedByIssues, 409, "media.named_by_issues"),
            (
                ErrorCode::MediaNamedByBanners,
                409,
                "media.named_by_banners",
            ),
            (ErrorCode::PasswordTooShort, 422, "password.too_short"),
            (ErrorCode::PasswordTooLong, 422, "password.too_long"),
            (ErrorCode::PasswordUnchanged, 422, "password.unchanged"),
            (ErrorCode::TotpAlreadyEnabled, 409, "totp.already_enabled"),
            (ErrorCode::TotpNotEnabled, 409, "totp.not_enabled"),
            (ErrorCode::TotpNotStarted, 409, "totp.not_started"),
            (ErrorCode::TotpCodeMalformed, 422, "totp.code_malformed"),
            (ErrorCode::TotpCodeWrong, 422, "totp.code_wrong"),
            (
                ErrorCode::TotpRecoveryCodeMalformed,
                422,
                "totp.recovery_code_malformed",
            ),
            (
                ErrorCode::ResetInvalidOrExpired,
                422,
                "reset.invalid_or_expired",
            ),
        ] {
            assert_eq!(code.status(), status, "{code:?}");
            assert_eq!(serde_json::to_value(code).expect("serializes"), json!(wire));
            assert!(!code.default_description().is_empty(), "{code:?}");
        }
    }

    #[test]
    fn the_sign_in_failure_envelope_serializes_exactly() {
        assert_eq!(
            serde_json::to_string(&ErrorEnvelope::new(ErrorCode::InvalidCredentials))
                .expect("serializes"),
            r#"{"error":"invalid_credentials","description":"The e-mail address or the password is wrong","field":null,"params":{}}"#
        );
    }

    #[test]
    fn the_body_envelopes_serialize_exactly() {
        assert_eq!(
            serde_json::to_string(&ErrorEnvelope::new(ErrorCode::InvalidBody)).expect("serializes"),
            r#"{"error":"invalid_body","description":"The request body is not the JSON this endpoint takes","field":null,"params":{}}"#
        );
        assert_eq!(
            serde_json::to_string(&ErrorEnvelope::new(ErrorCode::BodyTooLarge))
                .expect("serializes"),
            r#"{"error":"body_too_large","description":"The request body is larger than the limit","field":null,"params":{}}"#
        );
    }

    #[test]
    fn the_session_envelope_serializes_exactly() {
        assert_eq!(
            serde_json::to_string(&ErrorEnvelope::new(ErrorCode::Unauthorized))
                .expect("serializes"),
            r#"{"error":"unauthorized","description":"There is no valid admin session; sign in again","field":null,"params":{}}"#
        );
    }

    #[test]
    fn the_permission_envelope_serializes_exactly() {
        assert_eq!(
            serde_json::to_string(&ErrorEnvelope::new(ErrorCode::Forbidden)).expect("serializes"),
            r#"{"error":"forbidden","description":"The signed-in account may not perform this operation","field":null,"params":{}}"#
        );
    }

    #[test]
    fn the_origin_envelope_serializes_exactly() {
        assert_eq!(
            serde_json::to_string(&ErrorEnvelope::new(ErrorCode::OriginMismatch))
                .expect("serializes"),
            r#"{"error":"origin_mismatch","description":"The request does not come from the admin's origin; a write with the session cookie must carry it in the Origin header","field":null,"params":{}}"#
        );
    }

    #[test]
    fn typescript_declarations() {
        assert_eq!(
            ErrorCode::decl(&ts_rs::Config::default()),
            r#"type ErrorCode = "not_found" | "invalid_credentials" | "invalid_body" | "body_too_large" | "image_alt_missing" | "image_src_rejected" | "embed_rejected" | "iframe_content" | "content_too_large" | "content_too_deep" | "content_not_normalisable" | "unauthorized" | "forbidden" | "password_change_required" | "origin_mismatch" | "too_many_attempts" | "server_busy" | "image_not_allowed" | "image_type_mismatch" | "image_corrupt" | "image_too_many_pixels" | "image_animation_too_large" | "image_too_many_scans" | "insufficient_storage" | "invalid_page" | "invalid_per_page" | "invalid_sort" | "invalid_order" | "unknown_filter" | "invalid_filter" | "search.term_too_long" | "search.invalid_term" | "field_required" | "field_too_long" | "field_too_short" | "field_invalid_character" | "field_invalid_color" | "field_invalid_day" | "field_invalid_time" | "field_invalid_email" | "field_unknown_image" | "field_unavailable_record" | "field_out_of_range" | "field_invalid_link" | "field_invalid_library_image" | "field_invalid_library_pdf" | "field_outside_library_folder" | "field_missing_library_file" | "field_not_pdf" | "invalid_revert_of" | "record_changed" | "label.name_taken" | "label.restore_name_taken" | "author.has_live_posts" | "author.has_posts" | "post.date_required" | "post.published_locked" | "post.featured_requires_publish" | "post.author_required" | "post.index_image_required" | "post.not_draft" | "post.restore_author_trashed" | "page.slug_invalid" | "page.slug_taken" | "page.clone_slug_taken" | "page.has_live_menu_items" | "page.has_menu_items" | "page.restore_slug_taken" | "menu.kind_mismatch" | "menu.internal_link_invalid" | "menu.external_link_invalid" | "menu.cycle" | "menu.max_depth" | "menu.has_children" | "menu.has_any_children" | "menu.restore_parent_trashed" | "menu.restore_max_depth" | "menu.restore_page_trashed" | "event.ends_before_start" | "canteen.dish_count" | "canteen.dish_repeated" | "canteen.date_taken" | "canteen.date_outside_week" | "canteen.date_repeated" | "dish.has_live_days" | "dish.has_days" | "canteen.restore_date_taken" | "canteen.restore_dish_trashed" | "dish.name_taken" | "site_settings.too_many_phones" | "site_settings.phone_invalid" | "site_settings.om_identifier_invalid" | "user.email_taken" | "user.own_email" | "user.own_grants" | "user.admin_role" | "user.grant_not_held" | "user.last_admin" | "user.admin_account" | "user.own_credential" | "user.more_rights" | "user.own_state" | "user.own_unlock" | "user.admin_unlock" | "user.more_rights_unlock" | "user.own_totp_reset" | "media.invalid_path" | "media.invalid_name" | "media.name_too_long" | "media.name_taken" | "media.type_not_allowed" | "media.file_exists" | "media.top_folder" | "media.fixed_folder" | "media.move_into_itself" | "media.extension_changed" | "media.restore_taken" | "media.restore_folder_missing" | "media.named_by_issues" | "media.named_by_banners" | "password.too_short" | "password.too_long" | "password.unchanged" | "totp.already_enabled" | "totp.not_enabled" | "totp.not_started" | "totp.code_malformed" | "totp.code_wrong" | "totp.recovery_code_malformed" | "reset.invalid_or_expired";"#
        );
        let envelope = ErrorEnvelope::decl(&ts_rs::Config::default());
        assert!(envelope.contains("error: ErrorCode"), "{envelope}");
        assert!(envelope.contains("field: string | null"), "{envelope}");
        assert!(
            envelope.contains("params: Record<string, string | number>"),
            "{envelope}"
        );
    }
}
