//! Wire types of the menu items of the „Információk menü”, „menüpontok”
//! (parity MENU-01 to MENU-03; ADR 0018 §3).
//!
//! `GET /api/admin/menu-items` answers a `ListResponse<MenuItemResponse>`
//! (`super::list`), and so does `GET /api/admin/menu-items/tree`, with every
//! live item for the tree screen (ADR 0018 §3.4); the admin nests them by
//! `parent_id`. `GET /api/admin/menu-items/{id}` answers one
//! [`MenuItemResponse`]. `POST /api/admin/menu-items` reads a
//! [`MenuItemCreateRequest`] and `PUT /api/admin/menu-items/{id}` a
//! [`MenuItemEditRequest`], each through the write contract of `super::write`
//! (only its declared members, from a JSON object only, parity SHR-10), and
//! both answer the saved item as a [`MenuItemResponse`]. Only a create names
//! the parent: an edit never moves an item (ADR 0018 §3.3), so its body has
//! no `parent_id`, and one that sends it is refused whole. A move,
//! `POST /api/admin/menu-items/{id}/move`, reads a [`MenuItemMoveRequest`]
//! the same way and answers the whole tree, as the tree route does (ADR 0018
//! §3.3).
//!
//! A refused property is answered with [`menu_item_input_envelope`], a
//! refused parent of a create with [`menu_parent_envelope`], and a refused
//! parent of a move with [`menu_move_envelope`]; a page or a parent that is
//! missing or in the trash is the shared `field_unavailable_record`.
//!
//! `DELETE /api/admin/menu-items/{id}` (into the trash) and
//! `POST /api/admin/menu-items/{id}/restore` read no body and answer the
//! item as a [`MenuItemResponse`]. The list of the trash (`trashed=true`)
//! sends each item with `deleted`, when and by whom it was deleted
//! (`super::trash`); no other answer has the member. A delete or a purge
//! that items under the item are in the way of is answered with
//! [`has_children_envelope`], and a refused restore with
//! [`restore_refused_envelope`] (ADR 0011 §3, §6, ADR 0018 §3.3).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use std::collections::BTreeMap;

use super::{
    error::{ErrorCode, ErrorEnvelope, ErrorParam},
    trash::DeletionResponse,
    write::{deserialize_object, field_error_envelope},
};
use crate::domain::{
    input::{FieldError, FieldRule},
    menu::{
        self, MOVE_PARENT_FIELD, MenuItemInputError, MenuMoveError, MenuParentError,
        MenuRestoreError, PARENT_ID_FIELD,
    },
    trash::Dependents,
};

/// What a menu item links: a page of the site (`page_link`), a path of the
/// public site (`internal_link`), or the address of another site
/// (`external_link`).
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../admin/src/bindings/")]
pub enum MenuItemKind {
    /// A page of the site, by `page_id`.
    PageLink,
    /// A path of the public site, in `link`.
    InternalLink,
    /// The address of another site, in `link`.
    ExternalLink,
}

impl From<MenuItemKind> for menu::MenuItemKind {
    /// The domain's kind of the wire's.
    ///
    /// - `kind`: the kind as the request sent it.
    fn from(kind: MenuItemKind) -> Self {
        match kind {
            MenuItemKind::PageLink => Self::PageLink,
            MenuItemKind::InternalLink => Self::InternalLink,
            MenuItemKind::ExternalLink => Self::ExternalLink,
        }
    }
}

impl From<menu::MenuItemKind> for MenuItemKind {
    /// The wire's kind of the domain's.
    ///
    /// - `kind`: the stored kind.
    fn from(kind: menu::MenuItemKind) -> Self {
        match kind {
            menu::MenuItemKind::PageLink => Self::PageLink,
            menu::MenuItemKind::InternalLink => Self::InternalLink,
            menu::MenuItemKind::ExternalLink => Self::ExternalLink,
        }
    }
}

/// A menu item as the admin reads it, in the „Információk menü” list and on
/// the item's own form: its properties, its target with what the list shows
/// of it, and its place in the menu.
///
/// Its field names are the ones the list sorts on (`sort=name`,
/// `sort=position`).
// The doc comment above is exported into the TypeScript binding. The other
// audit columns are left out, as the history reads them from the revisions
// (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MenuItemResponse {
    /// The menu item's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The label that the site shows.
    pub name: String,
    /// What the item links.
    pub kind: MenuItemKind,
    /// The linked page of a `page_link`, `null` for the other kinds.
    #[ts(type = "number | null")]
    pub page_id: Option<i64>,
    /// The linked page's title, `null` for the other kinds.
    pub page_title: Option<String>,
    /// Whether the linked page is hidden, or in the trash: the public menu
    /// leaves such an item out (ADR 0018 §3.5). `false` for the other kinds.
    pub page_hidden: bool,
    /// The path or address of an `internal_link` or an `external_link`,
    /// `null` for a `page_link`.
    pub link: Option<String>,
    /// The menücsoport the item belongs to, `null` for a top-level item.
    #[ts(type = "number | null")]
    pub parent_id: Option<i64>,
    /// The menücsoport's name, `null` for a top-level item.
    pub parent_name: Option<String>,
    /// The item's place among the live items of its parent, from 0: the
    /// public menu's order.
    pub position: i32,
    /// The version of the record that this answer shows, its `updated_at` as
    /// an RFC 3339 instant in UTC: an update sends it back unchanged as
    /// `version` (ADR 0064). Compare it only for equality, as text.
    #[ts(type = "string")]
    pub version: DateTime<Utc>,
    /// The last change, as an RFC 3339 instant in UTC.
    #[ts(type = "string")]
    pub updated_at: DateTime<Utc>,
    /// When and by whom it was deleted: only in the list of the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deleted: Option<DeletionResponse>,
}

/// The body of `POST /api/admin/menu-items`: a new menu item, which is added
/// last among the items of its parent.
///
/// Read only from a JSON object with exactly these members; `page_id`, `link`
/// and `parent_id` may be `null` but not left out. The server trims the
/// texts. The name has 1 to 100 characters. A `page_link` names a page that
/// is not in the trash, a hidden one included, and sends `link: null`; an
/// `internal_link` sends a path that starts with a single `/`, and an
/// `external_link` an absolute `http://` or `https://` address, each up to
/// 255 characters and without white space, with `page_id: null`. The parent
/// is a top-level item that is not in the trash, or `null` for a new
/// top-level item.
// The doc comment above is exported into the TypeScript binding. The members
// are spelt as the `*_FIELD` constants of `domain::menu`, the `field` of a
// refusal; the tests below hold the two together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MenuItemCreateRequest {
    /// The label that the site shows.
    pub name: String,
    /// What the item links.
    pub kind: MenuItemKind,
    /// The linked page of a `page_link`; `null` for the other kinds.
    #[ts(type = "number | null")]
    pub page_id: Option<i64>,
    /// The path or address of a link; `null` for a `page_link`.
    pub link: Option<String>,
    /// The menücsoport to add the item to; `null` for the top level.
    #[ts(type = "number | null")]
    pub parent_id: Option<i64>,
}

/// The members of a [`MenuItemCreateRequest`], read by serde's derive, which
/// refuses a repeated, missing or wrongly typed member, an unknown kind, and,
/// through `deny_unknown_fields`, an unknown member (parity SHR-10).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuItemCreateFields {
    name: String,
    kind: MenuItemKind,
    // Required, though they may be `null`: serde reads a missing `Option` as
    // `None`, and `deserialize_with` refuses it, so a script that does not
    // know a member is told so instead of adding an item it did not mean,
    // such as a top-level one.
    #[serde(deserialize_with = "Option::deserialize")]
    page_id: Option<i64>,
    #[serde(deserialize_with = "Option::deserialize")]
    link: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    parent_id: Option<i64>,
}

impl<'de> Deserialize<'de> for MenuItemCreateRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let MenuItemCreateFields {
            name,
            kind,
            page_id,
            link,
            parent_id,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members name, kind, page_id, link and parent_id",
        )?;
        Ok(Self {
            name,
            kind,
            page_id,
            link,
            parent_id,
        })
    }
}

/// The body of `PUT /api/admin/menu-items/{id}`: the menu item's name and
/// target. An edit never moves the item, so the body has no `parent_id`.
///
/// Read only from a JSON object with exactly these members, beside those of
/// every update (`version`, and `revert_of` for a revert); `page_id` and
/// `link` may be `null` but not left out. The rules of each member are those
/// of a create.
// The doc comment above is exported into the TypeScript binding.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MenuItemEditRequest {
    /// The label that the site shows.
    pub name: String,
    /// What the item links.
    pub kind: MenuItemKind,
    /// The linked page of a `page_link`; `null` for the other kinds.
    #[ts(type = "number | null")]
    pub page_id: Option<i64>,
    /// The path or address of a link; `null` for a `page_link`.
    pub link: Option<String>,
}

/// The members of a [`MenuItemEditRequest`], read as those of a create but
/// without `parent_id`, which `deny_unknown_fields` refuses (ADR 0018 §3.3).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuItemEditFields {
    name: String,
    kind: MenuItemKind,
    #[serde(deserialize_with = "Option::deserialize")]
    page_id: Option<i64>,
    #[serde(deserialize_with = "Option::deserialize")]
    link: Option<String>,
}

impl<'de> Deserialize<'de> for MenuItemEditRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let MenuItemEditFields {
            name,
            kind,
            page_id,
            link,
        } = deserialize_object(
            deserializer,
            "a JSON object with the members name, kind, page_id and link",
        )?;
        Ok(Self {
            name,
            kind,
            page_id,
            link,
        })
    }
}

/// The body of `POST /api/admin/menu-items/{id}/move`: where the menu item
/// goes, among the items of a menücsoport or of the top level (ADR 0018
/// §3.3), with the items under it. The answer is the whole tree, as
/// `GET /api/admin/menu-items/tree` sends it.
///
/// Read only from a JSON object with exactly these members; `parentId` may
/// be `null` but not left out. The item's own parent reorders it among its
/// siblings; another one takes it there, if the menu allows it (ADR 0018
/// §3.2). `index` is its place among its new siblings, counted without it,
/// from 0; a smaller one puts it first and a larger one last.
// The doc comment above is exported into the TypeScript binding. The members
// are spelt as ADR 0018 §3.3 spells them, the `MOVE_*_FIELD` constants of
// `domain::menu`, the `field` of a refusal; the tests below hold the two
// together.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct MenuItemMoveRequest {
    /// The menücsoport that the item goes to, its own or another one; `null`
    /// for the top level.
    #[ts(rename = "parentId", type = "number | null")]
    pub parent_id: Option<i64>,
    /// The item's place among its new siblings, from 0, clamped to the list.
    #[ts(type = "number")]
    pub index: i64,
}

/// The members of a [`MenuItemMoveRequest`], read by serde's derive, which
/// refuses a repeated, missing or wrongly typed member, an index that is no
/// integer, and, through `deny_unknown_fields`, an unknown member.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuItemMoveFields {
    // Required, though it may be `null`: a script that leaves it out must
    // not move an item that it took for a top-level one.
    #[serde(rename = "parentId", deserialize_with = "Option::deserialize")]
    parent_id: Option<i64>,
    index: i64,
}

impl<'de> Deserialize<'de> for MenuItemMoveRequest {
    /// Reads the request from a JSON object only
    /// ([`deserialize_object`] says why).
    ///
    /// - `deserializer`: the JSON body.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let MenuItemMoveFields { parent_id, index } = deserialize_object(
            deserializer,
            "a JSON object with the members parentId and index",
        )?;
        Ok(Self { parent_id, index })
    }
}

/// The admin error envelope for a move that names a parent that the item
/// cannot be moved to (ADR 0018 §3.2, §3.3): a `422` on `parentId`.
///
/// - `error`: the refusal of the move (`domain::menu::MenuMoveError::of_tree`).
///
/// A parent that is missing or in the trash is the shared
/// `field_unavailable_record`, as for a create; the item itself or one of the
/// items under it is `menu.cycle`, and a parent under which the item or one
/// of the items under it would be deeper than the menu's two levels
/// `menu.max_depth`, each with the domain's English description, which names
/// the member.
#[must_use]
pub fn menu_move_envelope(error: MenuMoveError) -> ErrorEnvelope {
    let code = match error {
        MenuMoveError::UnavailableParent => {
            return field_error_envelope(&FieldError::new(
                MOVE_PARENT_FIELD,
                FieldRule::UnavailableRecord,
            ));
        }
        MenuMoveError::Cycle => ErrorCode::MenuCycle,
        MenuMoveError::MaxDepth => ErrorCode::MenuMaxDepth,
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(MOVE_PARENT_FIELD.to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The admin error envelope for a menu item save that was refused before
/// the database was asked (ADR 0021 §4): a `422` on the refused field.
///
/// - `error`: the refusal of `domain::menu::MenuItemInput::check`.
///
/// A shared rule is answered as every resource answers it
/// ([`field_error_envelope`]); the menu's own rules get the menu's codes,
/// with the domain's English description, which names the field.
#[must_use]
pub fn menu_item_input_envelope(error: &MenuItemInputError) -> ErrorEnvelope {
    let code = match error {
        MenuItemInputError::Field(error) => return field_error_envelope(error),
        MenuItemInputError::KindMismatch { .. } => ErrorCode::MenuKindMismatch,
        MenuItemInputError::InternalLinkInvalid => ErrorCode::MenuInternalLinkInvalid,
        MenuItemInputError::ExternalLinkInvalid => ErrorCode::MenuExternalLinkInvalid,
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(error.field().to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The admin error envelope for a parent that a menu item save names but
/// cannot have (ADR 0018 §3.2): a `422` on `parent_id`.
///
/// - `error`: the refusal of `domain::menu::check_parent`.
///
/// A parent that is missing or in the trash is the shared
/// `field_unavailable_record`, as every other unavailable record is; the
/// item itself is `menu.cycle`, which a create never meets (it names no item;
/// a move answers with [`menu_move_envelope`]), and a parent too deep for the
/// menu's two levels `menu.max_depth`.
#[must_use]
pub fn menu_parent_envelope(error: MenuParentError) -> ErrorEnvelope {
    let code = match error {
        MenuParentError::Unavailable => {
            return field_error_envelope(&FieldError::new(
                PARENT_ID_FIELD,
                FieldRule::UnavailableRecord,
            ));
        }
        MenuParentError::Cycle => ErrorCode::MenuCycle,
        MenuParentError::MaxDepth => ErrorCode::MenuMaxDepth,
    };
    ErrorEnvelope {
        description: error.to_string(),
        field: Some(PARENT_ID_FIELD.to_owned()),
        ..ErrorEnvelope::new(code)
    }
}

/// The admin error envelope for a delete or a purge of a menu item that
/// other items are under (ADR 0011 §3, §6, ADR 0018 §3.3).
///
/// - `error`: [`ErrorCode::MenuHasChildren`] for the delete, refused by the
///   live items, [`ErrorCode::MenuHasAnyChildren`] for the purge, refused by
///   every item, those in the trash included.
/// - `items`: the items under it, which the Hungarian message names.
///
/// `field` is `null`: neither step sends a field, so the admin shows the
/// message as a notification. `params` are `count` and `items`, as a page's
/// refusals name the menu items that link it.
#[must_use]
pub fn has_children_envelope(error: ErrorCode, items: &Dependents) -> ErrorEnvelope {
    ErrorEnvelope {
        params: BTreeMap::from([
            ("count".to_owned(), ErrorParam::Number(items.total)),
            ("items".to_owned(), ErrorParam::Text(items.named())),
        ]),
        ..ErrorEnvelope::new(error)
    }
}

/// The admin error envelope for a restore of a menu item that the menu
/// cannot take back (ADR 0011 §3, ADR 0090 "Follow-up work"), a `409` that
/// names the row in the way.
///
/// - `reason`: why: `menu.restore_parent_trashed` for a parent in the trash,
///   `menu.restore_max_depth` for a parent that has moved under another item,
///   `menu.restore_page_trashed` for a page in the trash.
/// - `name`: the parent's name for the first two, as `parent`, and the
///   page's title for the third, as `page`.
///
/// `None` for [`MenuRestoreError::Defect`], which is no refusal of the
/// request but a defect of the stored rows. `field` is `null`: a restore
/// sends no field.
#[must_use]
pub fn restore_refused_envelope(reason: MenuRestoreError, name: &str) -> Option<ErrorEnvelope> {
    let (code, param) = match reason {
        MenuRestoreError::ParentTrashed => (ErrorCode::MenuRestoreParentTrashed, "parent"),
        MenuRestoreError::MaxDepth => (ErrorCode::MenuRestoreMaxDepth, "parent"),
        MenuRestoreError::PageTrashed => (ErrorCode::MenuRestorePageTrashed, "page"),
        MenuRestoreError::Defect(_) => return None,
    };
    Some(ErrorEnvelope {
        params: BTreeMap::from([(param.to_owned(), ErrorParam::Text(name.to_owned()))]),
        ..ErrorEnvelope::new(code)
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::menu::{
        KIND_FIELD, LINK_FIELD, MOVE_INDEX_FIELD, NAME_FIELD, PAGE_ID_FIELD,
    };
    use crate::dtos::admin::history::ActorResponse;

    #[test]
    fn a_menu_item_serializes_with_its_target_place_and_version() {
        let item = MenuItemResponse {
            id: 8,
            name: "Iskolatörténet".to_owned(),
            kind: MenuItemKind::PageLink,
            page_id: Some(3),
            page_title: Some("Az iskola története".to_owned()),
            page_hidden: true,
            link: None,
            parent_id: Some(7),
            parent_name: Some("Rólunk".to_owned()),
            position: 1,
            version: "2026-12-10T08:15:30.123456Z".parse().expect("RFC 3339"),
            updated_at: "2026-12-10T08:15:30.123456Z".parse().expect("RFC 3339"),
            deleted: None,
        };
        assert_eq!(
            serde_json::to_value(&item).expect("serializes"),
            json!({
                "id": 8,
                "name": "Iskolatörténet",
                "kind": "page_link",
                "page_id": 3,
                "page_title": "Az iskola története",
                "page_hidden": true,
                "link": null,
                "parent_id": 7,
                "parent_name": "Rólunk",
                "position": 1,
                "version": "2026-12-10T08:15:30.123456Z",
                "updated_at": "2026-12-10T08:15:30.123456Z",
            })
        );
    }

    #[test]
    fn a_menu_item_in_the_trash_serializes_with_its_deletion() {
        let item = MenuItemResponse {
            id: 8,
            name: "Iskolatörténet".to_owned(),
            kind: MenuItemKind::InternalLink,
            page_id: None,
            page_title: None,
            page_hidden: false,
            link: Some("/tortenet".to_owned()),
            parent_id: None,
            parent_name: None,
            position: 3,
            version: "2026-12-10T08:15:30Z".parse().expect("RFC 3339"),
            updated_at: "2026-12-10T08:15:30Z".parse().expect("RFC 3339"),
            deleted: Some(DeletionResponse {
                at: "2026-12-11T09:00:00Z".parse().expect("RFC 3339"),
                by: ActorResponse::System,
            }),
        };
        let json = serde_json::to_value(&item).expect("serializes");
        assert_eq!(
            json["deleted"],
            json!({"at": "2026-12-11T09:00:00Z", "by": {"kind": "system"}})
        );
        // Optional in TypeScript: only the list of the trash sends it.
        let declaration = MenuItemResponse::decl(&ts_rs::Config::default());
        assert!(
            declaration.contains("deleted?: DeletionResponse"),
            "{declaration}"
        );
    }

    #[test]
    fn items_under_an_item_are_a_409_with_their_names_and_their_number() {
        let items = Dependents {
            total: 6,
            names: vec!["Történet".to_owned(), "Névadónk".to_owned()],
        };
        for (code, wire) in [
            (ErrorCode::MenuHasChildren, "menu.has_children"),
            (ErrorCode::MenuHasAnyChildren, "menu.has_any_children"),
        ] {
            assert_eq!(code.status(), 409);
            assert_eq!(
                serde_json::to_value(has_children_envelope(code, &items)).expect("serializes"),
                json!({
                    "error": wire,
                    "description": code.default_description(),
                    "field": null,
                    "params": {"count": 6, "items": "„Történet”, „Névadónk”, …"},
                })
            );
        }
    }

    #[test]
    fn a_refused_restore_is_a_409_without_a_field_that_names_the_row_in_the_way() {
        for (reason, wire, param) in [
            (
                MenuRestoreError::ParentTrashed,
                "menu.restore_parent_trashed",
                "parent",
            ),
            (
                MenuRestoreError::MaxDepth,
                "menu.restore_max_depth",
                "parent",
            ),
            (
                MenuRestoreError::PageTrashed,
                "menu.restore_page_trashed",
                "page",
            ),
        ] {
            let envelope = restore_refused_envelope(reason, "Rólunk").expect("a refusal");
            assert_eq!(envelope.error.status(), 409);
            assert_eq!(
                serde_json::to_value(&envelope).expect("serializes"),
                json!({
                    "error": wire,
                    "description": envelope.error.default_description(),
                    "field": null,
                    "params": {param: "Rólunk"},
                })
            );
        }
        // A menu that is no tree is a defect of the rows, never the
        // request's: no envelope, so the handler answers `500`.
        assert_eq!(
            restore_refused_envelope(
                MenuRestoreError::Defect(crate::domain::tree::TreeMoveError::BrokenAncestry),
                "Rólunk"
            ),
            None
        );
    }

    #[test]
    fn the_kinds_are_spelt_as_the_domain_spells_them() {
        for kind in menu::MenuItemKind::ALL {
            let wire = MenuItemKind::from(kind);
            assert_eq!(menu::MenuItemKind::from(wire), kind);
            assert_eq!(
                serde_json::to_value(wire).expect("serializes"),
                json!(kind.as_str())
            );
        }
        let declaration = MenuItemKind::decl(&ts_rs::Config::default());
        assert!(
            declaration.contains(r#""page_link" | "internal_link" | "external_link""#),
            "{declaration}"
        );
    }

    #[test]
    fn the_ids_are_numbers_in_typescript() {
        // ADR 0005 §3: no 64-bit integer becomes a `bigint`.
        let declaration = MenuItemResponse::decl(&ts_rs::Config::default());
        for member in [
            "id: number",
            "page_id: number | null",
            "parent_id: number | null",
            "page_title: string | null",
            "kind: MenuItemKind",
        ] {
            assert!(declaration.contains(member), "{member}: {declaration}");
        }
        assert!(!declaration.contains("bigint"), "{declaration}");
        let create = MenuItemCreateRequest::decl(&ts_rs::Config::default());
        for member in [
            "name: string",
            "kind: MenuItemKind",
            "page_id: number | null",
            "link: string | null",
            "parent_id: number | null",
        ] {
            assert!(create.contains(member), "{member}: {create}");
        }
        let edit = MenuItemEditRequest::decl(&ts_rs::Config::default());
        assert!(!edit.contains("parent_id"), "{edit}");
    }

    #[test]
    fn a_create_has_exactly_the_five_members_spelt_as_the_fields() {
        let body = json!({
            NAME_FIELD: " Rólunk ",
            KIND_FIELD: "internal_link",
            PAGE_ID_FIELD: null,
            LINK_FIELD: " /hirek",
            PARENT_ID_FIELD: 7,
        });
        assert_eq!(
            serde_json::from_value::<MenuItemCreateRequest>(body).expect("valid"),
            MenuItemCreateRequest {
                name: " Rólunk ".to_owned(),
                kind: MenuItemKind::InternalLink,
                page_id: None,
                link: Some(" /hirek".to_owned()),
                parent_id: Some(7),
            }
        );
    }

    #[test]
    fn an_edit_has_the_four_members_and_never_a_parent() {
        let mut body = json!({"name": "Rólunk", "kind": "page_link", "page_id": 3, "link": null});
        assert_eq!(
            serde_json::from_value::<MenuItemEditRequest>(body.clone()).expect("valid"),
            MenuItemEditRequest {
                name: "Rólunk".to_owned(),
                kind: MenuItemKind::PageLink,
                page_id: Some(3),
                link: None,
            }
        );
        // ADR 0018 §3.3: an update never moves an item.
        for parent in [json!(null), json!(7)] {
            body[PARENT_ID_FIELD] = parent;
            let error =
                serde_json::from_value::<MenuItemEditRequest>(body.clone()).expect_err("no parent");
            assert!(
                error.to_string().contains("unknown field `parent_id`"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_request_refuses_every_member_it_does_not_declare() {
        // SHR-10: what ra-core's record holds besides the members, the
        // columns of other slices, the audit and trash columns, a typo, and
        // backend1's spelling of the kind.
        for extra in [
            "id",
            "page_title",
            "page_hidden",
            "parent_name",
            "position",
            "version",
            "updated_at",
            "created_by",
            "deleted_at",
            "type",
            "Name",
        ] {
            let mut body = json!({
                "name": "Rólunk",
                "kind": "page_link",
                "page_id": 3,
                "link": null,
                "parent_id": null,
            });
            body[extra] = json!(null);
            let error = serde_json::from_value::<MenuItemCreateRequest>(body).expect_err(extra);
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{extra}`")),
                "{extra}: {error}"
            );
        }
    }

    #[test]
    fn a_request_refuses_a_missing_repeated_or_mistyped_member_and_non_objects() {
        const VALID: &str =
            r#"{"name":"Rólunk","kind":"page_link","page_id":3,"link":null,"parent_id":null}"#;
        serde_json::from_str::<MenuItemCreateRequest>(VALID).expect("valid");
        for (member, replacement) in [
            (r#""name":"Rólunk","#, ""),
            (r#""name":"Rólunk""#, r#""name":null"#),
            (r#""name":"Rólunk""#, r#""name":5"#),
            (r#""name":"Rólunk""#, r#""name":"Rólunk","name":"Más""#),
            (r#""kind":"page_link","#, ""),
            (r#""kind":"page_link""#, r#""kind":"link""#),
            (r#""kind":"page_link""#, r#""kind":"PageLink""#),
            (r#""kind":"page_link""#, r#""kind":null"#),
            // Left out, a page or a link could be lost unnoticed.
            (r#""page_id":3,"#, ""),
            (r#""page_id":3"#, r#""page_id":"3""#),
            (r#""page_id":3"#, r#""page_id":3.5"#),
            (r#","link":null"#, ""),
            (r#""link":null"#, r#""link":["/hirek"]"#),
            // Left out, the item would land at the top level.
            (r#","parent_id":null"#, ""),
            (r#""parent_id":null"#, r#""parent_id":"7""#),
        ] {
            assert!(VALID.contains(member), "{member}");
            let body = VALID.replacen(member, replacement, 1);
            assert!(
                serde_json::from_str::<MenuItemCreateRequest>(&body).is_err(),
                "{body}"
            );
        }
        for body in [r#"["Rólunk"]"#, r#""Rólunk""#, "null", "{}", "5"] {
            assert!(
                serde_json::from_str::<MenuItemCreateRequest>(body).is_err(),
                "{body}"
            );
            assert!(
                serde_json::from_str::<MenuItemEditRequest>(body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn a_refused_property_is_a_422_on_its_field() {
        let shared = menu_item_input_envelope(&MenuItemInputError::Field(FieldError::new(
            NAME_FIELD,
            FieldRule::TooLong { max: 100 },
        )));
        assert_eq!(shared.error.status(), 422);
        assert_eq!(
            serde_json::to_value(&shared).expect("serializes"),
            json!({
                "error": "field_too_long",
                "description": "name is longer than 100 characters once trimmed",
                "field": "name",
                "params": {"max": 100},
            })
        );
        for (error, code, field) in [
            (
                MenuItemInputError::KindMismatch { field: LINK_FIELD },
                "menu.kind_mismatch",
                "link",
            ),
            (
                MenuItemInputError::KindMismatch {
                    field: PAGE_ID_FIELD,
                },
                "menu.kind_mismatch",
                "page_id",
            ),
            (
                MenuItemInputError::InternalLinkInvalid,
                "menu.internal_link_invalid",
                "link",
            ),
            (
                MenuItemInputError::ExternalLinkInvalid,
                "menu.external_link_invalid",
                "link",
            ),
        ] {
            let envelope = menu_item_input_envelope(&error);
            assert_eq!(envelope.error.status(), 422);
            assert_eq!(
                serde_json::to_value(&envelope).expect("serializes"),
                json!({
                    "error": code,
                    "description": error.to_string(),
                    "field": field,
                    "params": {},
                })
            );
        }
    }

    #[test]
    fn a_refused_parent_is_a_422_on_the_parent() {
        for (error, code) in [
            (MenuParentError::Unavailable, "field_unavailable_record"),
            (MenuParentError::Cycle, "menu.cycle"),
            (MenuParentError::MaxDepth, "menu.max_depth"),
        ] {
            let envelope = menu_parent_envelope(error);
            assert_eq!(envelope.error.status(), 422);
            let value = serde_json::to_value(&envelope).expect("serializes");
            assert_eq!(value["error"], code, "{error:?}");
            assert_eq!(value["field"], "parent_id", "{error:?}");
            assert_eq!(value["params"], json!({}), "{error:?}");
        }
        assert_eq!(
            menu_parent_envelope(MenuParentError::MaxDepth).description,
            MenuParentError::MaxDepth.to_string()
        );
    }

    #[test]
    fn a_move_has_exactly_the_two_members_spelt_as_adr_0018_spells_them() {
        let body = json!({MOVE_PARENT_FIELD: 7, MOVE_INDEX_FIELD: 2});
        assert_eq!(
            serde_json::from_value::<MenuItemMoveRequest>(body).expect("valid"),
            MenuItemMoveRequest {
                parent_id: Some(7),
                index: 2,
            }
        );
        // The top level, and any integer as the index: the model clamps it.
        for index in [i64::MIN, -1, 0, 1_000_000, i64::MAX] {
            assert_eq!(
                serde_json::from_value::<MenuItemMoveRequest>(
                    json!({"parentId": null, "index": index})
                )
                .expect("valid"),
                MenuItemMoveRequest {
                    parent_id: None,
                    index,
                }
            );
        }
        let declaration = MenuItemMoveRequest::decl(&ts_rs::Config::default());
        for member in ["parentId: number | null", "index: number"] {
            assert!(declaration.contains(member), "{member}: {declaration}");
        }
        assert!(!declaration.contains("parent_id"), "{declaration}");
        assert!(!declaration.contains("bigint"), "{declaration}");
    }

    #[test]
    fn a_move_refuses_a_missing_repeated_mistyped_or_unknown_member_and_non_objects() {
        const VALID: &str = r#"{"parentId":7,"index":2}"#;
        serde_json::from_str::<MenuItemMoveRequest>(VALID).expect("valid");
        for (member, replacement) in [
            // Left out, the item could be taken for a top-level one.
            (r#""parentId":7,"#, ""),
            (r#""parentId":7"#, r#""parentId":"7""#),
            (r#""parentId":7"#, r#""parentId":7.5"#),
            (r#""parentId":7"#, r#""parent_id":7"#),
            (r#""parentId":7"#, r#""parentId":7,"parentId":8"#),
            (r#","index":2"#, ""),
            (r#""index":2"#, r#""index":null"#),
            (r#""index":2"#, r#""index":"2""#),
            (r#""index":2"#, r#""index":1.5"#),
            (r#""index":2"#, r#""index":1e30"#),
            (r#""index":2"#, r#""index":2,"index":3"#),
            // What ra-core's record or a script might add.
            (r#""index":2"#, r#""index":2,"id":4"#),
            (r#""index":2"#, r#""index":2,"position":2"#),
            (
                r#""index":2"#,
                r#""index":2,"version":"2026-12-10T08:15:30Z""#,
            ),
        ] {
            assert!(VALID.contains(member), "{member}");
            let body = VALID.replacen(member, replacement, 1);
            assert!(
                serde_json::from_str::<MenuItemMoveRequest>(&body).is_err(),
                "{body}"
            );
        }
        for body in ["[7, 2]", r#""up""#, "null", "{}", "2"] {
            assert!(
                serde_json::from_str::<MenuItemMoveRequest>(body).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn a_refused_move_is_a_422_on_parent_id() {
        for (error, code) in [
            (MenuMoveError::UnavailableParent, "field_unavailable_record"),
            (MenuMoveError::Cycle, "menu.cycle"),
            (MenuMoveError::MaxDepth, "menu.max_depth"),
        ] {
            let envelope = menu_move_envelope(error);
            assert_eq!(envelope.error.status(), 422);
            let value = serde_json::to_value(&envelope).expect("serializes");
            assert_eq!(value["error"], code, "{error:?}");
            assert_eq!(value["field"], "parentId", "{error:?}");
            assert_eq!(value["params"], json!({}), "{error:?}");
        }
        assert_eq!(
            serde_json::to_value(menu_move_envelope(MenuMoveError::Cycle)).expect("serializes"),
            json!({
                "error": "menu.cycle",
                "description": MenuMoveError::Cycle.to_string(),
                "field": "parentId",
                "params": {},
            })
        );
    }
}
