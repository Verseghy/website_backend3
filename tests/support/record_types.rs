//! The record types under the safety net of ADR 0011, one [`RecordType`] each.
//!
//! Every record type has its own model and request tests, which show that it
//! keeps the rules. This list is for what those cannot show: that no type, no
//! table and no public endpoint was left out. [`gaps`] compares it with what
//! the application itself lists (the access table, the route table, the
//! registry of the global trash, the revision snapshots, the owned files, the
//! public routes and the live schema) and names what has no line here, so a
//! type that somebody adds later cannot skip the checks that read the list:
//!
//! - `tests/requests/safety_net.rs` takes every type through its life over the
//!   HTTP API (`super::safety_net_run`),
//! - `tests/schema/audit_columns.rs` reads the audit columns of its table,
//! - `tests/requests/public_global.rs` asks that each type which a public
//!   endpoint shows has soft-deleted twins among its fixtures.
//!
//! **A new record type** gets a line in [`RECORD_TYPES`] and its test in
//! `tests/requests/safety_net.rs` (recipe 2 of the project skill). **A new
//! public endpoint** gets a line in [`PUBLIC_ADDRESSES`], and its template goes
//! into `shown_by`, or `inside`, of every type whose records it shows. **Every
//! other table** gets a line in [`OTHER_TABLES`], and what writes no record
//! type gets one in [`OTHER_RESOURCES`] or [`OTHER_WRITES`].
//!
//! Where a type differs from the rule, its line says so with the reason; the
//! run has no exception of its own. What the run does not take although
//! ADR 0011 asks for it (the children of a menu item, the guards of an
//! account, the move of a file, a post's gallery and its draft's preview) is
//! named in the type's line, with the test that has it.
//!
//! ADR 0011 §1 and the application's lists name the same types. One of them,
//! the media library, has no table of its own: its files are on a volume.
//!
//! Every record is invented.

use std::collections::{BTreeMap, BTreeSet};

use backend3::{
    controllers::{
        admin::{routes::table, trash::REGISTRY},
        v1::{
            archive::{INDEX_ROUTE as ARCHIVE, MONTH_ROUTE as ARCHIVE_MONTH},
            authors::{POSTS_ROUTE as AUTHOR_POSTS, ROUTE as AUTHOR},
            banners::ROUTE as BANNERS,
            canteen::{CURRENT_ROUTE as CANTEEN_CURRENT, ROUTE as CANTEEN_WEEK},
            colleagues::ROUTE as COLLEAGUES,
            diaktoll::ROUTE as DIAKTOLL,
            events::ROUTE as EVENTS,
            labels::{POSTS_ROUTE as LABEL_POSTS, ROUTE as LABEL},
            menu::ROUTE as MENU,
            notices::ROUTE as NOTICES,
            openapi::DOCUMENT_ROUTE as DOCUMENT,
            pages::ROUTE as PAGE,
            posts::{LIST_ROUTE as POSTS, ROUTE as POST, SEARCH_ROUTE as SEARCH},
            site_settings::ROUTE as SETTINGS,
        },
    },
    domain::{
        activity::Action,
        authz::{AccessAction, RESOURCE_ACCESS},
        owned_files::FILE_OWNERS,
        site_settings::RECORD_ID,
    },
};
use loco_rs::app::AppContext;
use serde_json::{Value, json};

use super::{form_rules::Encoding, public_routes, repository_root};

/// The sitemap, the one public output that is no `/api/v1` route: the file
/// that the `GenerateSitemap` job writes (ADR 0019 §4).
pub const SITEMAP: &str = "sitemap.xml";

/// The post's day, the only one with a post, so its month in the archive's
/// index is the post's.
const POST_DAY: &str = "2026-09-15";

/// The canteen day's date, in the ISO week of `public_samples::SUITE_NOW`,
/// which `GET /api/v1/canteen/current` starts with. No other record has it.
const CANTEEN_DATE: &str = "2026-10-16";

/// The page's slug, which its own answer, the menu and the sitemap show.
const PAGE_SLUG: &str = "minta-oldal";

/// The folder of the media library that the file is uploaded to.
pub const LIBRARY_FOLDER: &str = "uploads/docs";

/// The name that the file is uploaded with (`form_rules::Bench::send`).
pub const UPLOADED_NAME: &str = "kep.gif";

/// The name that the file is renamed to.
pub const RENAMED_NAME: &str = "Minta media.gif";

/// The files of the media library that a record of the list names, below
/// `media.root`, with their first bytes; the records' writes ask that they are
/// there and what they are.
pub const LIBRARY_FILES: [(&str, &[u8]); 2] = [
    ("uploads/partnerek/minta.png", b"\x89PNG\r\n\x1a\n"),
    ("uploads/diaktoll/minta.pdf", b"%PDF-1.7\n"),
];

/// The name in the [`World`] of a dish that the run writes itself, since a
/// canteen day has two at least (ADR 0018 §4.1). Its name is no mark.
pub const ANOTHER_DISH: &str = "another dish";

/// The ids of the records that a run created, by their type's name.
#[derive(Debug, Default)]
pub struct World(BTreeMap<&'static str, i64>);

impl World {
    /// The id of the record of the type `name`.
    ///
    /// # Panics
    ///
    /// When the run has created none yet: a type whose line asks for another
    /// one's record stands after it in [`RECORD_TYPES`].
    #[must_use]
    pub fn id(&self, name: &str) -> i64 {
        *self
            .0
            .get(name)
            .unwrap_or_else(|| panic!("{name}: no record yet; the list has it too late"))
    }

    /// Keeps the id of the record of the type `name`.
    pub fn insert(&mut self, name: &'static str, id: i64) {
        self.0.insert(name, id);
    }
}

/// How the admin API writes the records of a type.
#[derive(Clone, Copy)]
pub enum Writes {
    /// `POST` of the type's path, then `PUT` of `<path>/<id>`.
    Records {
        /// How the create sends its body.
        encoding: Encoding,
        /// The body of the create.
        create: fn(&World) -> Value,
    },
    /// `PUT` of the type's path: it has one record, which the first save
    /// creates.
    OneRecord {
        /// The one record's id.
        id: i64,
        /// Its first body.
        first: fn() -> Value,
        /// Why there is one.
        reason: &'static str,
    },
    /// The routes of the media library, which name a live file by its path and
    /// one in the trash by its trash id.
    Library {
        /// Why it has routes of its own.
        reason: &'static str,
    },
}

/// Whether the records of a type have revisions.
#[derive(Clone, Copy)]
pub enum Revisions {
    /// One for the create, for every update and for every revert.
    Kept,
    /// None, and why.
    None(&'static str),
}

/// Whether the records of a type have a trash.
#[derive(Clone, Copy)]
pub enum Trash {
    /// Delete and restore.
    Kept,
    /// None: a record cannot be deleted, and why.
    None(&'static str),
}

/// What the permanent delete does.
#[derive(Clone, Copy)]
pub enum Purge {
    /// Removes the row and its revisions.
    Removes,
    /// Removes the revisions and what the row says about the person, the type's
    /// marks among it, and keeps the row, and why.
    Anonymises(&'static str),
    /// There is none, and why.
    None(&'static str),
}

/// A file that a record owns (`domain::owned_files::FILE_OWNERS`), which its
/// permanent delete removes by a job.
#[derive(Clone, Copy)]
pub struct OwnedFile {
    /// What follows the record's path in the upload's route.
    pub route: &'static str,
    /// The field of the record that names the file.
    pub field: &'static str,
}

/// Where a record is shown only as a part of another one.
#[derive(Clone, Copy)]
pub struct Inside {
    /// The type of the record that carries it.
    pub carrier: &'static str,
    /// The public outputs that show it there, and not by itself: none of them
    /// shows it while the carrier is in the trash.
    pub outputs: &'static [&'static str],
}

/// One record type of ADR 0011 §1.
#[derive(Clone, Copy)]
pub struct RecordType {
    /// Its name in the access table, the trash, the revisions and the activity
    /// log.
    pub name: &'static str,
    /// Its table; `None` for the media library, whose files are on a volume.
    pub table: Option<&'static str>,
    /// Its path in the admin API.
    pub path: &'static str,
    /// How a record is made and saved.
    pub writes: Writes,
    /// The members of an update's body, which the record's own read has too.
    pub edited: &'static [&'static str],
    /// One of them, and the value that the update gives it.
    pub change: (&'static str, fn() -> Value),
    /// The file it owns, if it owns one, which the run gives it.
    pub file: Option<OwnedFile>,
    /// The other columns that name files it owns, which the run leaves empty,
    /// and the test that fills them.
    pub other_files: &'static [(&'static str, &'static str)],
    /// The entry that the create writes beside `create`, and why.
    pub also_logs: Option<(Action, &'static str)>,
    /// Its revisions.
    pub revisions: Revisions,
    /// Its trash.
    pub trash: Trash,
    /// Its permanent delete.
    pub purge: Purge,
    /// The types whose record needs this one: its delete is refused while
    /// theirs is live, and its permanent delete until theirs is gone too
    /// (ADR 0011 §3, §6).
    pub needed_by: &'static [&'static str],
    /// The types whose record is not shown while this one is in the trash,
    /// though it is live itself.
    pub hides: &'static [&'static str],
    /// The texts of its record, any of which a public answer that shows the
    /// record holds, and no other answer. The run must come across each of
    /// them, so that a mistyped one is no record that nothing shows.
    pub marks: fn(&World) -> Vec<String>,
    /// The public outputs that show its record by itself: route templates and
    /// [`SITEMAP`].
    pub shown_by: &'static [&'static str],
    /// The ones that show it inside another record: a post's label.
    pub inside: Option<Inside>,
    /// Why no public output shows its record, for a type that has neither of
    /// the two above.
    pub not_shown: Option<&'static str>,
    /// The public routes that name its record in their path, which answer
    /// `404` while it is in the trash.
    pub addressed_by: &'static [&'static str],
}

/// What the lines of most types share, for the rest of a line.
pub const ORDINARY: RecordType = RecordType {
    name: "",
    table: None,
    path: "",
    writes: Writes::Records {
        encoding: Encoding::Json,
        create: |_| Value::Null,
    },
    edited: &[],
    change: ("", || Value::Null),
    file: None,
    other_files: &[],
    also_logs: None,
    revisions: Revisions::Kept,
    trash: Trash::Kept,
    purge: Purge::Removes,
    needed_by: &[],
    hides: &[],
    marks: |_| Vec::new(),
    shown_by: &[],
    inside: None,
    not_shown: None,
    addressed_by: &[],
};

impl RecordType {
    /// Every public output that shows its live record.
    pub fn outputs(&self) -> impl Iterator<Item = &'static str> {
        let inside = self
            .inside
            .as_ref()
            .map_or(&[][..], |inside| inside.outputs);
        self.shown_by.iter().chain(inside).copied()
    }
}

/// Every record type of ADR 0011 §1. The records of a run are created in this
/// order, so a type stands after the types that its body names.
pub const RECORD_TYPES: &[RecordType] = &[
    RecordType {
        name: "labels",
        table: Some("labels"),
        path: "/api/admin/labels",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| json!({"name": "Minta labels", "color": "#1E88E5"}),
        },
        edited: &["name", "color"],
        change: ("color", || json!("#00897B")),
        marks: |_| vec!["Minta labels".to_owned()],
        shown_by: &[LABEL],
        inside: Some(Inside {
            carrier: "posts",
            outputs: &[
                POSTS,
                SEARCH,
                POST,
                AUTHOR_POSTS,
                LABEL_POSTS,
                ARCHIVE_MONTH,
            ],
        }),
        addressed_by: &[LABEL, LABEL_POSTS],
        ..ORDINARY
    },
    RecordType {
        name: "authors",
        table: Some("authors"),
        path: "/api/admin/authors",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| json!({"name": "Minta authors", "description": null}),
        },
        edited: &["name", "description", "image"],
        change: ("description", || json!("Szakkör")),
        file: Some(OwnedFile {
            route: "image",
            field: "image",
        }),
        needed_by: &["posts"],
        marks: |_| vec!["Minta authors".to_owned()],
        shown_by: &[AUTHOR],
        inside: Some(Inside {
            carrier: "posts",
            outputs: &[
                POSTS,
                SEARCH,
                POST,
                AUTHOR_POSTS,
                LABEL_POSTS,
                ARCHIVE_MONTH,
            ],
        }),
        addressed_by: &[AUTHOR, AUTHOR_POSTS],
        ..ORDINARY
    },
    RecordType {
        name: "posts",
        table: Some("posts"),
        path: "/api/admin/posts",
        writes: Writes::Records {
            encoding: Encoding::Multipart,
            create: |world| {
                json!({
                    "title": "Minta posts", "description": null, "date": POST_DAY,
                    "label_ids": [world.id("labels")], "author_id": world.id("authors"),
                    "color": "#1E88E5", "featured": false, "published": true,
                })
            },
        },
        edited: &[
            "title",
            "description",
            "date",
            "label_ids",
            "author_id",
            "color",
            "featured",
            "published",
            "index_image",
            "images",
        ],
        change: ("description", || json!("Leírás")),
        file: Some(OwnedFile {
            route: "index_image",
            field: "index_image",
        }),
        other_files: &[(
            "images",
            "the gallery takes its files through a route of its own, and its purge is in \
             tests/requests/admin_posts_trash.rs (the_images_stay_until_the_purge...)",
        )],
        also_logs: Some((
            Action::Publish,
            "a save that publishes a post has an entry for that too, about the same revision \
             (models::posts, \"Publishing and unpublishing\")",
        )),
        marks: |world| {
            vec![
                "Minta posts".to_owned(),
                r#""year":2026,"month":9"#.to_owned(),
                format!("/posts/{}<", world.id("posts")),
            ]
        },
        // The run's post is published, so nothing asks here for the preview of
        // a draft by its token, which ADR 0011 §3 lists too: that a draft in
        // the trash has none is in tests/requests/public_post_preview.rs
        // (a_token_that_opens_nothing_is_the_404_of_a_missing_post).
        shown_by: &[
            POSTS,
            SEARCH,
            POST,
            AUTHOR_POSTS,
            LABEL_POSTS,
            ARCHIVE_MONTH,
            ARCHIVE,
            SITEMAP,
        ],
        addressed_by: &[POST],
        ..ORDINARY
    },
    RecordType {
        name: "pages",
        table: Some("pages"),
        path: "/api/admin/pages",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| {
                json!({
                    "title": "Minta pages", "slug": PAGE_SLUG, "internal_note": null,
                    "seo_description": null, "published": true,
                })
            },
        },
        edited: &[
            "title",
            "slug",
            "internal_note",
            "seo_description",
            "published",
        ],
        change: ("seo_description", || json!("Leírás")),
        needed_by: &["menu_items"],
        hides: &["menu_items"],
        marks: |_| vec![PAGE_SLUG.to_owned()],
        shown_by: &[PAGE, SITEMAP],
        inside: Some(Inside {
            carrier: "menu_items",
            outputs: &[MENU],
        }),
        addressed_by: &[PAGE],
        ..ORDINARY
    },
    RecordType {
        name: "menu_items",
        table: Some("menu_items"),
        path: "/api/admin/menu-items",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |world| {
                json!({
                    "name": "Minta menu_items", "kind": "page_link", "page_id": world.id("pages"),
                    "link": null, "parent_id": null,
                })
            },
        },
        edited: &["name", "kind", "page_id", "link"],
        change: ("name", || json!("Másik menüpont")),
        // A menu item is needed by its children too (ADR 0011 §3, §6), records
        // of its own type, and the run has one record of each: the refused
        // delete and purge are in tests/requests/admin_menu_items_trash.rs
        // (items_under_an_item_refuse_its_delete_and_its_purge...).
        marks: |_| vec!["Minta menu_items".to_owned()],
        shown_by: &[MENU],
        ..ORDINARY
    },
    RecordType {
        name: "dishes",
        table: Some("dishes"),
        path: "/api/admin/dishes",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| json!({"name": "Minta dishes", "course": "soup"}),
        },
        edited: &["name", "course"],
        change: ("course", || json!("dessert")),
        needed_by: &["canteen_days"],
        marks: |_| vec!["Minta dishes".to_owned()],
        inside: Some(Inside {
            carrier: "canteen_days",
            outputs: &[CANTEEN_WEEK, CANTEEN_CURRENT],
        }),
        ..ORDINARY
    },
    RecordType {
        name: "canteen_days",
        table: Some("canteen_days"),
        path: "/api/admin/canteen-days",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |world| {
                json!({
                    "date": CANTEEN_DATE,
                    "dish_ids": [world.id("dishes"), world.id(ANOTHER_DISH)],
                })
            },
        },
        edited: &["date", "dish_ids"],
        change: ("date", || json!("2026-10-15")),
        marks: |_| vec![CANTEEN_DATE.to_owned()],
        shown_by: &[CANTEEN_WEEK, CANTEEN_CURRENT],
        ..ORDINARY
    },
    RecordType {
        name: "events",
        table: Some("events"),
        path: "/api/admin/events",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| {
                json!({
                    "title": "Minta events", "description": null, "color": "#1E88E5",
                    "starts_at": "2026-10-20 08:00:00", "ends_at": "2026-10-20 09:00:00",
                })
            },
        },
        edited: &["title", "description", "color", "starts_at", "ends_at"],
        change: ("ends_at", || json!("2026-10-20 10:00:00")),
        marks: |_| vec!["Minta events".to_owned()],
        shown_by: &[EVENTS],
        ..ORDINARY
    },
    RecordType {
        name: "colleagues",
        table: Some("colleagues"),
        path: "/api/admin/colleagues",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| {
                json!({
                    "name": "Minta colleagues", "jobs": null, "subjects": null, "roles": null,
                    "category": "teachers", "awards": null,
                })
            },
        },
        edited: &[
            "name", "jobs", "subjects", "roles", "category", "awards", "image",
        ],
        change: ("subjects", || json!("fizika")),
        file: Some(OwnedFile {
            route: "image",
            field: "image",
        }),
        marks: |_| vec!["Minta colleagues".to_owned()],
        shown_by: &[COLLEAGUES],
        ..ORDINARY
    },
    RecordType {
        name: "notices",
        table: Some("notices"),
        path: "/api/admin/notices",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| {
                json!({
                    "message": "Minta notices", "link": null, "priority": "low",
                    "visible_until": null,
                })
            },
        },
        edited: &["message", "link", "priority", "visible_until"],
        change: ("link", || json!("/hirek")),
        marks: |_| vec!["Minta notices".to_owned()],
        shown_by: &[NOTICES],
        ..ORDINARY
    },
    RecordType {
        name: "banners",
        table: Some("banners"),
        path: "/api/admin/banners",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| {
                json!({
                    "image": LIBRARY_FILES[0].0, "alt": "Minta banners",
                    "link": "https://example.test/", "height": null, "visible": true,
                })
            },
        },
        edited: &["image", "alt", "link", "height", "visible"],
        change: ("height", || json!(80)),
        marks: |_| vec!["Minta banners".to_owned()],
        shown_by: &[BANNERS],
        ..ORDINARY
    },
    RecordType {
        name: "diaktoll_issues",
        table: Some("diaktoll_issues"),
        path: "/api/admin/diaktoll-issues",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| {
                json!({
                    "title": "Minta diaktoll_issues", "date": "2026-09-01",
                    "pdf": LIBRARY_FILES[1].0, "cover_image": null, "published": true,
                })
            },
        },
        edited: &["title", "date", "pdf", "cover_image", "published"],
        change: ("date", || json!("2026-09-02")),
        marks: |_| vec!["Minta diaktoll_issues".to_owned()],
        shown_by: &[DIAKTOLL],
        ..ORDINARY
    },
    RecordType {
        name: "users",
        table: Some("users"),
        path: "/api/admin/users",
        writes: Writes::Records {
            encoding: Encoding::Json,
            create: |_| json!({"name": "Minta users", "email": "minta@example.test"}),
        },
        edited: &["name", "email", "roles", "extra_permissions"],
        change: ("name", || json!("Másik Minta")),
        purge: Purge::Anonymises(
            "other records and the log name the account by its id, so its row stays, without \
             the name, the address and everything else about the person (ADR 0011 §6)",
        ),
        // No record needs an account, but the guards of ADR 0007 §6 refuse the
        // delete of the own account and of an admin's without the role, and
        // keep the last admin: tests/requests/admin_users_trash.rs
        // (each_guard_is_a_403_of_its_own..., of_two_admins_who_delete_each_other...).
        // The run's account has a name and an address; what else the
        // anonymisation takes is in tests/requests/admin_users_anonymise.rs.
        marks: |_| vec!["Minta users".to_owned(), "minta@example.test".to_owned()],
        not_shown: Some("an account is no public record: no answer may ever hold one"),
        ..ORDINARY
    },
    RecordType {
        name: "site_settings",
        table: Some("site_settings"),
        path: "/api/admin/site-settings",
        writes: Writes::OneRecord {
            id: RECORD_ID,
            first: || {
                json!({
                    "address": "Minta site_settings", "phones": [], "contact_email": null,
                    "footer_email": null, "om_identifier": null,
                })
            },
            reason: "the site has one address and one set of contacts (ADR 0019 §5)",
        },
        edited: &[
            "address",
            "phones",
            "contact_email",
            "footer_email",
            "om_identifier",
        ],
        change: ("footer_email", || json!("iroda@example.test")),
        trash: Trash::None("the one record cannot be deleted (ADR 0011 §1)"),
        purge: Purge::None("a record that cannot be deleted has no permanent delete either"),
        marks: |_| vec!["Minta site_settings".to_owned()],
        shown_by: &[SETTINGS],
        ..ORDINARY
    },
    RecordType {
        name: "media",
        path: "/api/admin/media",
        writes: Writes::Library {
            reason: "a live file has a path and no id, and its entry tells its paths; only an \
                     item of the trash has an id (ADR 0015 §5, ADR 0110, ADR 0111 §2)",
        },
        revisions: Revisions::None(
            "a file has no fields to keep; the log tells each step (ADR 0011 §1)",
        ),
        // The rename stands for the update. The move, which is another request
        // with the same kind of entry, is in tests/requests/admin_media_relocate.rs
        // (a_rename_and_a_move_answer_the_entry_and_record_both_paths). A file
        // that a banner or an issue names is not deleted at all (ADR 0111 §1):
        // tests/requests/admin_media_references.rs.
        marks: |_| vec![UPLOADED_NAME.to_owned(), RENAMED_NAME.to_owned()],
        not_shown: Some("the media server hands the file out, not this API (ADR 0015 §1)"),
        ..ORDINARY
    },
];

/// Where a public output is asked for the records of a run: the address that
/// a `/api/v1` route template gets.
pub type PublicAddress = (&'static str, fn(&World) -> String);

/// Every `/api/v1` route with an address that reaches the records of a run.
/// [`gaps`] holds the list to the route table, and asks that a type's line
/// names each route or [`WITHOUT_RECORDS`] says why none does.
pub const PUBLIC_ADDRESSES: &[PublicAddress] = &[
    (DOCUMENT, |_| DOCUMENT.to_owned()),
    (SETTINGS, |_| SETTINGS.to_owned()),
    (POSTS, |_| POSTS.to_owned()),
    (SEARCH, |_| format!("{SEARCH}?q=minta")),
    (POST, |world| {
        POST.replace("{id}", &world.id("posts").to_string())
    }),
    (ARCHIVE, |_| ARCHIVE.to_owned()),
    (ARCHIVE_MONTH, |_| {
        ARCHIVE_MONTH
            .replace("{year}", "2026")
            .replace("{month}", "9")
    }),
    (AUTHOR, |world| {
        AUTHOR.replace("{id}", &world.id("authors").to_string())
    }),
    (AUTHOR_POSTS, |world| {
        AUTHOR_POSTS.replace("{id}", &world.id("authors").to_string())
    }),
    (LABEL, |world| {
        LABEL.replace("{id}", &world.id("labels").to_string())
    }),
    (LABEL_POSTS, |world| {
        LABEL_POSTS.replace("{id}", &world.id("labels").to_string())
    }),
    (PAGE, |_| PAGE.replace("{slug}", PAGE_SLUG)),
    (MENU, |_| MENU.to_owned()),
    (CANTEEN_CURRENT, |_| CANTEEN_CURRENT.to_owned()),
    (CANTEEN_WEEK, |_| {
        CANTEEN_WEEK
            .replace("{isoYear}", "2026")
            .replace("{isoWeek}", "42")
    }),
    (EVENTS, |_| {
        EVENTS.replace("{year}", "2026").replace("{month}", "10")
    }),
    (COLLEAGUES, |_| COLLEAGUES.to_owned()),
    (NOTICES, |_| NOTICES.to_owned()),
    (BANNERS, |_| BANNERS.to_owned()),
    (DIAKTOLL, |_| DIAKTOLL.to_owned()),
];

/// The public endpoints that show no record of any type, and why.
const WITHOUT_RECORDS: &[(&str, &str)] =
    &[(DOCUMENT, "the document describes the API and has no record")];

/// The resources of the access table that an account can write and that are no
/// record type, and why.
const OTHER_RESOURCES: &[(&str, &str)] = &[
    (
        "canteen_weeks",
        "the week editor saves canteen days, each with the revision and the entry of its own type \
         (ADR 0018 §4.4)",
    ),
    (
        "trash",
        "the global trash takes the steps of the types that have one (ADR 0011 §8)",
    ),
];

/// The routes that write and serve no resource of the access table, by the
/// start of their path, and why.
const OTHER_WRITES: &[(&str, &str)] = &[
    (
        "/api/admin/auth/",
        "the sign-in and the credentials are account events, which the log alone keeps \
         (ADR 0011 §4)",
    ),
    (
        "/api/admin/account",
        "the own account is a record of the type users, and its credentials are account events \
         (ADR 0011 §4)",
    ),
    (
        "/api/admin/posts/{id}/editor-images",
        "an image for a post's body is a file of the media library, with its entry (editor.md §10.1)",
    ),
    (
        "/api/admin/pages/{id}/editor-images",
        "an image for a page's body is a file of the media library, with its entry (editor.md §10.1)",
    ),
];

/// A table that is no record type's.
#[derive(Clone, Copy)]
pub struct OtherTable {
    /// Its name.
    pub table: &'static str,
    /// Why it is none.
    pub reason: &'static str,
    /// The columns of ADR 0011 §2 that it has all the same.
    pub audit_columns: &'static [&'static str],
}

/// Shortens the lines of [`OTHER_TABLES`].
const fn other(table: &'static str, reason: &'static str) -> OtherTable {
    OtherTable {
        table,
        reason,
        audit_columns: &[],
    }
}

/// Why a join table is no record type.
const JOIN: &str =
    "a join table, which the revision and the entry of its parent tell (ADR 0011 §1)";

/// Why a table of the account's credentials is no record type.
const CREDENTIAL: &str =
    "a side table of the account, whose events the log alone keeps (ADR 0011 §4)";

/// Why a table of counters is no record type.
const COUNTER: &str = "counters of the server, which nobody edits";

/// Every table that is no record type's.
pub const OTHER_TABLES: &[OtherTable] = &[
    other("post_labels", JOIN),
    other("canteen_day_dishes", JOIN),
    other("user_roles", JOIN),
    other("user_permissions", JOIN),
    other(
        "roles",
        "the four roles, which a migration writes (ADR 0007 §2)",
    ),
    OtherTable {
        audit_columns: &["created_at"],
        ..other("password_reset_tokens", CREDENTIAL)
    },
    OtherTable {
        audit_columns: &["created_at"],
        ..other("user_recovery_codes", CREDENTIAL)
    },
    OtherTable {
        audit_columns: &["created_at", "created_by"],
        ..other(
            "revisions",
            "the history itself, which is written once and never changed (ADR 0011 §4)",
        )
    },
    other(
        "activity_log",
        "the log itself, which is written once and never changed (ADR 0011 §5)",
    ),
    other("login_throttle_accounts", COUNTER),
    other("login_throttle_addresses", COUNTER),
    other("media_storage_scans", COUNTER),
    other("media_storage_folders", COUNTER),
    other("public_read_counts", COUNTER),
    other("seaql_migrations", "the migrator's own list"),
];

/// The list that the suite holds against the application, so that the tests of
/// the checks can hand them a faulty one.
#[derive(Clone)]
pub struct Registry {
    /// [`RECORD_TYPES`].
    pub types: Vec<&'static RecordType>,
    /// [`PUBLIC_ADDRESSES`].
    pub public: Vec<PublicAddress>,
    /// [`WITHOUT_RECORDS`].
    pub without_records: Vec<(&'static str, &'static str)>,
    /// [`OTHER_RESOURCES`].
    pub other_resources: Vec<(&'static str, &'static str)>,
    /// [`OTHER_WRITES`].
    pub other_writes: Vec<(&'static str, &'static str)>,
    /// [`OTHER_TABLES`].
    pub other_tables: Vec<OtherTable>,
}

impl Registry {
    /// The committed lists.
    #[must_use]
    pub fn committed() -> Self {
        Self {
            types: RECORD_TYPES.iter().collect(),
            public: PUBLIC_ADDRESSES.to_vec(),
            without_records: WITHOUT_RECORDS.to_vec(),
            other_resources: OTHER_RESOURCES.to_vec(),
            other_writes: OTHER_WRITES.to_vec(),
            other_tables: OTHER_TABLES.to_vec(),
        }
    }

    /// The line of the type `name`.
    ///
    /// # Panics
    ///
    /// When there is none.
    #[must_use]
    pub fn of(&self, name: &str) -> &'static RecordType {
        self.types
            .iter()
            .copied()
            .find(|kind| kind.name == name)
            .unwrap_or_else(|| panic!("no record type {name}"))
    }

    /// This list with the line of the type `name` as `change` makes it, for the
    /// tests of the checks.
    ///
    /// # Panics
    ///
    /// When there is no such line.
    #[must_use]
    pub fn with_line(mut self, name: &str, change: impl FnOnce(&mut RecordType)) -> Self {
        let place = self.types.iter().position(|kind| kind.name == name);
        let place = place.unwrap_or_else(|| panic!("no record type {name}"));
        let mut line = *self.types[place];
        change(&mut line);
        // The committed lines are `'static`, and a test's own lives as long.
        self.types[place] = Box::leak(Box::new(line));
        self
    }
}

/// A route of the admin API that writes.
#[derive(Debug, Clone)]
pub struct WritingRoute {
    /// Its method and path, for the message.
    pub name: String,
    /// Its path.
    pub path: String,
    /// The resources of the access table that it serves.
    pub resources: Vec<String>,
}

/// What the application itself says about its record types.
#[derive(Debug, Clone)]
pub struct Application {
    /// The actions of each row of the access table.
    pub access: BTreeMap<String, BTreeSet<AccessAction>>,
    /// The admin's routes that write.
    pub writes: Vec<WritingRoute>,
    /// The types of the global trash.
    pub trashed: BTreeSet<String>,
    /// The types with a revision snapshot.
    pub snapshots: BTreeSet<String>,
    /// The columns that name owned files, each with its type.
    pub file_owners: BTreeSet<(String, String)>,
    /// The templates of the public API's routes.
    pub public_routes: BTreeSet<String>,
    /// The tables of the live schema.
    pub tables: BTreeSet<String>,
}

impl Application {
    /// Reads the application's lists.
    ///
    /// - `ctx`: the test's context, for the routes.
    /// - `tables`: the tables of the live schema.
    #[must_use]
    pub fn read(ctx: &AppContext, tables: BTreeSet<String>) -> Self {
        let actions = |rules: &[backend3::domain::authz::ActionRule]| {
            rules.iter().map(|rule| rule.action).collect()
        };
        Self {
            access: RESOURCE_ACCESS
                .iter()
                .map(|row| (row.resource.to_owned(), actions(row.rules)))
                .collect(),
            writes: table()
                .iter()
                .filter(|route| !matches!(route.method().as_str(), "GET" | "HEAD" | "OPTIONS"))
                .map(|route| WritingRoute {
                    name: format!("{} {}", route.method(), route.path()),
                    path: route.path(),
                    resources: route
                        .serves()
                        .iter()
                        .map(|served| served.resource.to_owned())
                        .collect(),
                })
                .collect(),
            trashed: REGISTRY
                .iter()
                .map(|kind| kind.resource().to_owned())
                .collect(),
            snapshots: snapshot_types(),
            file_owners: FILE_OWNERS
                .iter()
                .map(|owner| (owner.entity.to_owned(), owner.column.to_owned()))
                .collect(),
            public_routes: public_routes(ctx).into_iter().collect(),
            tables,
        }
    }
}

/// The `ENTITY_TYPE` of every `RevisionSnapshot` of `src/domain/`, read from
/// the source: a trait's implementations cannot be listed at run time. The
/// test modules, which stand last in their files, are left out.
fn snapshot_types() -> BTreeSet<String> {
    const DECLARATION: &str = "    const ENTITY_TYPE: &'static str = \"";
    let folder = repository_root().join("src/domain");
    let files = std::fs::read_dir(&folder).expect("src/domain");
    files
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .flat_map(|path| {
            let source = std::fs::read_to_string(&path).expect("a source file");
            let code = source.split("#[cfg(test)]\nmod tests").next();
            code.unwrap_or_default()
                .lines()
                .filter_map(|line| line.strip_prefix(DECLARATION)?.strip_suffix("\";"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The actions of an access row that change a record.
const WRITING_ACTIONS: [AccessAction; 6] = [
    AccessAction::Create,
    AccessAction::Edit,
    AccessAction::Publish,
    AccessAction::Delete,
    AccessAction::Restore,
    AccessAction::Purge,
];

/// What `registry` and `application` do not both have: a type, a route, a
/// table or a public endpoint without a line, and a line without one.
#[must_use]
pub fn gaps(registry: &Registry, application: &Application) -> Vec<String> {
    let names: BTreeSet<&str> = registry.types.iter().map(|kind| kind.name).collect();
    let is_known = |name: &str| {
        names.contains(name)
            || registry
                .other_resources
                .iter()
                .any(|(other, _)| *other == name)
    };
    let mut found = Vec::new();
    for (resource, actions) in &application.access {
        if !is_known(resource)
            && WRITING_ACTIONS
                .iter()
                .any(|action| actions.contains(action))
        {
            found.push(format!(
                "{resource}: the access table offers a write of it, and it has no line"
            ));
        }
    }
    for route in &application.writes {
        for resource in &route.resources {
            if !is_known(resource) {
                found.push(format!(
                    "{}: writes the resource {resource}, which has no line",
                    route.name
                ));
            }
        }
        let is_other = |(start, _): &(&str, &str)| route.path.starts_with(start);
        if route.resources.is_empty() && !registry.other_writes.iter().any(is_other) {
            found.push(format!(
                "{}: writes no resource of the access table, and has no reason",
                route.name
            ));
        }
    }
    let owners = application.file_owners.iter();
    let owners: BTreeSet<String> = owners.map(|(name, _)| name.clone()).collect();
    let lists = [
        ("the global trash has", &application.trashed),
        ("the revision snapshots have", &application.snapshots),
        ("the owned files have", &owners),
    ];
    for (list, types) in lists {
        for name in types.iter().filter(|name| !names.contains(name.as_str())) {
            found.push(format!("{name}: {list} it, and it has no line"));
        }
    }
    for kind in &registry.types {
        found.extend(contradictions(kind, application));
        found.extend(owned_columns(kind, application));
    }
    found.extend(stale_exceptions(registry, application));
    found.extend(unregistered_tables(registry, &application.tables));
    found.extend(unregistered_routes(registry, &application.public_routes));
    found.extend(faulty_lines(registry));
    found.extend(unseen_public_sides(registry));
    found
}

/// Where the line of `kind` says something else than the application's lists.
fn contradictions(kind: &RecordType, application: &Application) -> Vec<String> {
    let name = kind.name;
    let Some(actions) = application.access.get(name) else {
        return vec![format!("{name}: the access table has no such resource")];
    };
    let offers = |action| actions.contains(&action);
    let trash = matches!(kind.trash, Trash::Kept);
    let purge = !matches!(kind.purge, Purge::None(_));
    let revisions = matches!(kind.revisions, Revisions::Kept);
    [
        (
            "trash",
            trash,
            "the global trash",
            application.trashed.contains(name),
        ),
        (
            "trash",
            trash,
            "the access table's delete",
            offers(AccessAction::Delete),
        ),
        (
            "trash",
            trash,
            "the access table's restore",
            offers(AccessAction::Restore),
        ),
        (
            "permanent delete",
            purge,
            "the access table",
            offers(AccessAction::Purge),
        ),
        (
            "revisions",
            revisions,
            "the revision snapshots",
            application.snapshots.contains(name),
        ),
        (
            "revisions",
            revisions,
            "the access table's history",
            offers(AccessAction::History),
        ),
    ]
    .into_iter()
    .filter(|(_, line, _, is_there)| line != is_there)
    .map(|(rule, line, list, is_there)| {
        let word = |says: bool| if says { "yes" } else { "no" };
        format!(
            "{name}, {rule}: its line says {}, {list} {}",
            word(line),
            word(is_there)
        )
    })
    .collect()
}

/// The columns with owned files that only one of the line of `kind` and the
/// registry of the owned files has.
fn owned_columns(kind: &RecordType, application: &Application) -> Vec<String> {
    let name = kind.name;
    let run = kind.file.iter().map(|file| file.field);
    let others = kind.other_files.iter().map(|(column, _)| *column);
    let line: BTreeSet<&str> = run.chain(others).collect();
    let owned: BTreeSet<&str> = application
        .file_owners
        .iter()
        .filter(|(owner, _)| owner == name)
        .map(|(_, column)| column.as_str())
        .collect();
    let missing = owned
        .difference(&line)
        .map(|column| format!("{name}.{column}: the owned files have it, its line does not"));
    let stale = line
        .difference(&owned)
        .map(|column| format!("{name}.{column}: its line has it, the owned files do not"));
    missing.chain(stale).collect()
}

/// The other resources and writes that the application does not have, so that a
/// reason does not wait there for a later route.
fn stale_exceptions(registry: &Registry, application: &Application) -> Vec<String> {
    let resources = registry
        .other_resources
        .iter()
        .filter(|(name, _)| !application.access.contains_key(*name));
    let writes = registry.other_writes.iter().filter(|(start, _)| {
        !application
            .writes
            .iter()
            .any(|route| route.resources.is_empty() && route.path.starts_with(start))
    });
    resources
        .chain(writes)
        .map(|(name, _)| format!("{name}: it has a reason, but the application has no such write"))
        .collect()
}

/// The tables that are neither a type's nor among the others, and the reverse.
fn unregistered_tables(registry: &Registry, tables: &BTreeSet<String>) -> Vec<String> {
    let registered: Vec<&str> = registry
        .types
        .iter()
        .filter_map(|kind| kind.table)
        .chain(registry.other_tables.iter().map(|other| other.table))
        .collect();
    let missing = tables
        .iter()
        .filter(|table| !registered.contains(&table.as_str()))
        .map(|table| format!("the table {table} has no line"));
    let stale = registered
        .iter()
        .filter(|table| !tables.contains(**table))
        .map(|table| format!("the table {table} has a line, but the schema has none"));
    missing.chain(stale).collect()
}

/// The public routes without an address, and the reverse.
fn unregistered_routes(registry: &Registry, routes: &BTreeSet<String>) -> Vec<String> {
    let registered: BTreeSet<&str> = registry.public.iter().map(|(route, _)| *route).collect();
    let missing = routes
        .iter()
        .filter(|route| !registered.contains(route.as_str()))
        .map(|route| format!("{route}: the public endpoint has no address"));
    let stale = registered
        .iter()
        .filter(|route| !routes.contains(**route))
        .map(|route| format!("{route}: it has an address, but the API has no such endpoint"));
    missing.chain(stale).collect()
}

/// The lines that name what the registry does not have, and the ones without a
/// reason.
fn faulty_lines(registry: &Registry) -> Vec<String> {
    let mut found = Vec::new();
    let is_type = |name: &str| registry.types.iter().any(|kind| kind.name == name);
    let is_output = |output: &str| {
        output == SITEMAP || registry.public.iter().any(|(route, _)| *route == output)
    };
    let mut reasons: Vec<(&str, &str)> = Vec::new();
    for kind in &registry.types {
        let name = kind.name;
        let carrier = kind.inside.as_ref().map(|inside| &inside.carrier);
        for other in kind.needed_by.iter().chain(kind.hides).chain(carrier) {
            if !is_type(other) {
                found.push(format!(
                    "{name}: it names the type {other}, which has no line"
                ));
            }
        }
        for output in kind.outputs().chain(kind.addressed_by.iter().copied()) {
            if !is_output(output) {
                found.push(format!(
                    "{name}: it names the output {output}, which has no address"
                ));
            }
        }
        if let Writes::OneRecord { reason, .. } | Writes::Library { reason } = kind.writes {
            reasons.push((name, reason));
        }
        if let Revisions::None(reason) = kind.revisions {
            reasons.push((name, reason));
        }
        if let Trash::None(reason) = kind.trash {
            reasons.push((name, reason));
        }
        if let Purge::None(reason) | Purge::Anonymises(reason) = kind.purge {
            reasons.push((name, reason));
        }
        reasons.extend(kind.also_logs.map(|(_, reason)| (name, reason)));
        reasons.extend(kind.other_files.iter().map(|(_, reason)| (name, *reason)));
        reasons.extend(kind.not_shown.map(|reason| (name, reason)));
    }
    reasons.extend(registry.without_records.iter().copied());
    reasons.extend(registry.other_resources.iter().copied());
    reasons.extend(registry.other_writes.iter().copied());
    reasons.extend(
        registry
            .other_tables
            .iter()
            .map(|other| (other.table, other.reason)),
    );
    found.extend(
        reasons
            .into_iter()
            .filter(|(_, reason)| reason.is_empty())
            .map(|(name, _)| format!("{name}: it differs without a reason")),
    );
    found
}

/// Where the list would let a record on the public side pass unseen: a type
/// that the run cannot recognise or that nothing shows without a reason, and an
/// output that no type's line names. The run compares what it sees with the
/// lines, so a line that leaves both out would agree with an endpoint that
/// shows no record at the address of the run.
fn unseen_public_sides(registry: &Registry) -> Vec<String> {
    let mut found = Vec::new();
    let mut world = World::default();
    let names = registry.types.iter().map(|kind| kind.name);
    for (name, id) in names.chain([ANOTHER_DISH]).zip(1..) {
        world.insert(name, id);
    }
    for kind in &registry.types {
        let name = kind.name;
        if (kind.marks)(&world).is_empty() {
            found.push(format!(
                "{name}: it has no mark that a public answer could be searched for"
            ));
        }
        match (kind.outputs().next(), kind.not_shown) {
            (None, None) => found.push(format!(
                "{name}: no public output shows it, and its line does not say why"
            )),
            (Some(output), Some(_)) => found.push(format!(
                "{name}: its line names {output}, and says why no output shows it"
            )),
            _ => {}
        }
    }
    let shown: BTreeSet<&str> = registry
        .types
        .iter()
        .flat_map(|kind| kind.outputs())
        .collect();
    let has_reason = |output: &str| {
        let mut others = registry.without_records.iter();
        others.any(|(route, _)| *route == output)
    };
    let routes = registry.public.iter().map(|(route, _)| *route);
    for output in routes.chain([SITEMAP]) {
        match (shown.contains(output), has_reason(output)) {
            (false, false) => found.push(format!(
                "{output}: no type's line says that it shows its record"
            )),
            (true, true) => found.push(format!(
                "{output}: a type's line names it, and it has a reason to show no record"
            )),
            _ => {}
        }
    }
    for (route, _) in &registry.without_records {
        if registry.public.iter().all(|(public, _)| public != route) {
            found.push(format!(
                "{route}: it has a reason to show no record, but no address"
            ));
        }
    }
    found
}
