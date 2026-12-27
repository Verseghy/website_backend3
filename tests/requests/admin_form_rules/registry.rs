//! What the admin API writes, for the checks of `support::form_rules`: one
//! [`Form`] per write with fields, and every other write, table, column and
//! CHECK with the reason why it is none.
//!
//! **A new resource** gets its forms here: how a valid record is written,
//! and its fields, a text one with the domain module's own constant as its
//! limit. Which of them the server requires goes into
//! `tests/fixtures/form_fields.json`, which the admin's tests read too. The
//! check says what is missing, by route, member, column or CHECK. The valid
//! body of an update holds a value in every optional field, so that an empty
//! one changes the row. A field that breaks a shared rule on purpose is an
//! [`Exception`] with what the server does instead and the document that says
//! so; nothing else belongs into that list.
//!
//! Every record, name and address is invented.

use std::fs;

use axum::http::Method;
use backend3::{
    domain::{
        authors, banners, canteen, colleagues, diaktoll, dishes, events, labels, library_refs,
        media_rules, menu, notices, pages, posts, site_settings, slug, users,
    },
    dtos::admin::{
        account::AccountRequest,
        auth::{ChangePasswordRequest, LoginRequest, TokenRequest},
        authors::{AuthorEditRequest, AuthorRequest},
        banners::{BannerMoveRequest, BannerRequest},
        canteen_days::CanteenDayRequest,
        canteen_weeks::{CanteenWeekDayRequest, CanteenWeekRequest, LoadedCanteenDay},
        colleagues::{ColleagueEditRequest, ColleagueRequest},
        credentials::ResetPasswordRequest,
        diaktoll::DiaktollIssueRequest,
        dishes::DishRequest,
        events::EventRequest,
        labels::LabelRequest,
        media::{
            MediaDeleteRequest, MediaFolderRequest, MediaMoveRequest, MediaReferencesRequest,
            MediaRenameRequest,
        },
        menu_items::{MenuItemCreateRequest, MenuItemEditRequest, MenuItemMoveRequest},
        notices::NoticeRequest,
        pages::{PageEditRequest, PageRequest},
        posts::{PostEditRequest, PostRequest},
        site_settings::{SitePhone, SiteSettingsRequest},
        trash::{TrashIdsRequest, TrashRecordRef, TrashStepRequest},
        two_factor::{RecoveryCodesRequest, TotpConfirmRequest, TotpDisableRequest},
        users::{UserEditRequest, UserRequest},
        write::VersionRequest,
    },
};
use chrono::{Days, NaiveDate};
use serde_json::{Value, json};

use crate::support::{
    TempMedia,
    form_rules::{
        Bench, Encoding, Exception, Field, Form, Home, Inputs, Instead, Kind, OtherBody,
        OtherWrite, Refusal, Registry, Row, Rule, Unit, free_text, members,
    },
};

/// The password of the account that calls every write.
pub const PASSWORD: &str = "helyes jelszó 2026";

/// An id that no row of a test's database has.
const NO_RECORD: i64 = 2_147_483_647;

/// A version that no record has.
const NO_VERSION: &str = "2000-01-01T00:00:00Z";

/// The document of every issue.
const PDF: &str = "uploads/diaktoll/proba.pdf";

/// The records that the forms name or edit.
struct Records {
    author: i64,
    colleague: i64,
    post: i64,
    label: i64,
    page: i64,
    parent: i64,
    /// One more than a canteen day holds.
    dishes: [i64; canteen::MAX_DISHES + 1],
}

/// An e-mail address of exactly `length` characters.
fn email(serial: usize, length: usize) -> String {
    const DOMAIN: &str = "@example.test";
    let local = format!("{serial}{}", "a".repeat(length));
    format!("{}{DOMAIN}", &local[..length - DOMAIN.len()])
}

/// A slug of exactly `length` characters.
fn page_slug(serial: usize, length: usize) -> String {
    format!("{serial}{}", "-az0".repeat(length))[..length].to_owned()
}

/// A path of the public site of exactly `length` characters.
fn internal_link(serial: usize, length: usize) -> String {
    format!("/{}", free_text(serial, length - 1))
}

/// An address of another site of exactly `length` characters.
fn external_link(serial: usize, length: usize) -> String {
    const SITE: &str = "https://example.test/";
    format!("{SITE}{}", free_text(serial, length - SITE.len()))
}

/// An OM identifier's digits, `length` of them.
fn digits(serial: usize, length: usize) -> String {
    format!("{serial:0length$}")
}

/// A phone number of exactly `length` characters, of those that one may hold.
fn phone_number(serial: usize, length: usize) -> String {
    format!("{serial}{}", "/12-3 (4)+5".repeat(length))[..length - 1].to_owned() + "6"
}

/// A name of exactly `length` bytes, in NFC as the server stores it.
fn name_in_bytes(serial: usize, length: usize) -> String {
    let mut name = serial.to_string();
    while name.len() + 'á'.len_utf8() <= length {
        name.push('á');
    }
    if name.len() < length {
        name.push('x');
    }
    name
}

/// A path of the media library of exactly `length` characters, below
/// `folder` and with `extension`, in folders of names that a disk can hold.
fn library_path(folder: &str, extension: &str, serial: usize, length: usize) -> String {
    const FOLDER_NAME: usize = 100;
    let mut path = format!("{folder}/{serial}");
    let name_end = length - extension.len();
    while path.len() < name_end {
        let at_end = path.len() + 1 == name_end;
        let is_slash = path.len() % FOLDER_NAME == 0 && !at_end && !path.ends_with('/');
        path.push(if is_slash { '/' } else { 'a' });
    }
    path + extension
}

/// An image of the library of exactly `length` characters.
fn library_image(serial: usize, length: usize) -> String {
    library_path("uploads", ".png", serial, length)
}

/// A document of the Diáktoll folder of exactly `length` characters.
fn issue_pdf(serial: usize, length: usize) -> String {
    library_path("uploads/diaktoll", ".pdf", serial, length)
}

/// A day of its own for each serial number, from 2027 on.
fn day(serial: usize) -> String {
    let first = NaiveDate::from_ymd_opt(2027, 1, 1).expect("a day");
    let days = Days::new(u64::try_from(serial).expect("a small number"));
    (first + days).format("%Y-%m-%d").to_string()
}

/// A field with a path of the media library, which is kept byte for byte.
fn library_field(path: &'static str, sample: fn(usize, usize) -> String) -> Field {
    Field::formatted(path, library_refs::PATH_MAX_CHARS, sample).with_text(|text| {
        text.kept_as_typed = Some(
            "a file's name may begin or end with a space, so a path is never trimmed \
             (domain::library_refs); the admin's picker sends it",
        );
    })
}

/// A name of the media library, counted in bytes as the file system does.
fn media_name() -> Field {
    Field::formatted("name", media_rules::MAX_SEGMENT_BYTES, name_in_bytes).with_text(|text| {
        text.unit = Unit::Bytes;
        text.too_long = "media.name_too_long";
        text.nul = "media.invalid_name";
    })
}

/// A refusal of `code` at `field` for `set`, which would break the CHECK
/// `check`.
fn refusal(
    field: &'static str,
    code: &'static str,
    check: Option<&'static str>,
    set: Vec<(&'static str, Value)>,
) -> Refusal {
    Refusal {
        field,
        set,
        code,
        check,
    }
}

/// The forms of a resource, which differ in little.
struct Resource {
    /// The table, which is also the ra-core resource.
    table: &'static str,
    /// The path of its list.
    path: &'static str,
    /// The path of a record, as the route table writes it.
    record: &'static str,
}

impl Resource {
    /// The create form.
    fn create(
        &self,
        members: Vec<String>,
        fields: Vec<Field>,
        body: impl Fn(usize) -> Value + 'static,
    ) -> Form {
        let path = self.path;
        Form {
            resource: self.table,
            write: "create",
            method: Method::POST,
            route: self.path,
            path: Box::new(move |_| path.to_owned()),
            body: Box::new(body),
            encoding: Encoding::Json,
            version: None,
            row: Row::Answered(self.table),
            fields,
            declares: vec![("", members)],
            inputs: Inputs::Listed {
                resource: self.table,
                form: "create",
                state: None,
            },
            refusals: Vec::new(),
        }
    }

    /// The edit form of record `id`.
    fn edit(
        &self,
        id: i64,
        members: Vec<String>,
        fields: Vec<Field>,
        body: impl Fn(usize) -> Value + 'static,
    ) -> Form {
        let path = format!("{}/{id}", self.path);
        Form {
            resource: self.table,
            write: "edit",
            method: Method::PUT,
            route: self.record,
            path: Box::new({
                let path = path.clone();
                move |_| path.clone()
            }),
            body: Box::new(body),
            encoding: Encoding::Json,
            version: Some(path),
            row: Row::Of(self.table, id),
            fields,
            declares: vec![("", members)],
            inputs: Inputs::Listed {
                resource: self.table,
                form: "edit",
                state: None,
            },
            refusals: Vec::new(),
        }
    }
}

impl Form {
    /// The same form in one of its states, which the messages name as
    /// `write`.
    fn in_state(mut self, write: &'static str, name: &'static str) -> Self {
        self.write = write;
        if let Inputs::Listed { state, .. } = &mut self.inputs {
            *state = Some(name);
        }
        self
    }

    /// The same form with refusals of its own.
    fn refusing(mut self, refusals: Vec<Refusal>) -> Self {
        self.refusals = refusals;
        self
    }
}

/// Uploads a small image to a record and returns the record as the server
/// answers it then. An update may bring this image back after it was cleared,
/// because the record's revisions show it (ADR 0011).
///
/// - `record`: the record's path.
/// - `upload`: the last segment of the upload's path.
async fn with_image(bench: &Bench<'_>, record: &str, upload: &str) -> Value {
    let version = bench.read(record).await["version"].clone();
    let body = json!({"version": version, "overwrite": false});
    let path = format!("{record}/{upload}");
    bench.create(&path, Encoding::Multipart, &body).await;
    bench.read(record).await
}

/// `body` with the members of `more`.
fn with(mut body: Value, more: Value) -> Value {
    let (Value::Object(members), Value::Object(more)) = (&mut body, more) else {
        panic!("two objects");
    };
    members.extend(more);
    body
}

/// Labels, authors and dishes: a name and little else.
async fn small_resources(bench: &Bench<'_>, forms: &mut Vec<Form>) {
    let labels = Resource {
        table: "labels",
        path: "/api/admin/labels",
        record: "/api/admin/labels/{id}",
    };
    let label = |serial: usize| json!({"name": format!("Címke {serial}"), "color": "#1E88E5"});
    let fields = || {
        vec![
            Field::text("name", labels::NAME_MAX_CHARS),
            Field::new("color", Kind::Color).checked_by("labels_color_format"),
        ]
    };
    let id = bench.create(labels.path, Encoding::Json, &label(1)).await;
    forms.push(labels.create(members::<LabelRequest>(), fields(), label));
    forms.push(labels.edit(id, members::<LabelRequest>(), fields(), label));

    let authors = Resource {
        table: "authors",
        path: "/api/admin/authors",
        record: "/api/admin/authors/{id}",
    };
    let author = |serial: usize| {
        json!({"name": format!("Szerző {serial}"),
               "description": format!("Leírás {serial}")})
    };
    let mut fields = vec![
        Field::text("name", authors::NAME_MAX_CHARS),
        Field::text("description", authors::DESCRIPTION_MAX_CHARS),
    ];
    let id = bench.create(authors.path, Encoding::Json, &author(1)).await;
    let image = with_image(bench, &format!("{}/{id}", authors.path), "image").await["image"].take();
    forms.push(authors.create(members::<AuthorRequest>(), fields.clone(), author));
    fields.push(Field::new("image", Kind::Address { list: false }));
    forms.push(
        authors.edit(id, members::<AuthorEditRequest>(), fields, move |serial| {
            with(author(serial), json!({"image": image}))
        }),
    );

    let dishes = Resource {
        table: "dishes",
        path: "/api/admin/dishes",
        record: "/api/admin/dishes/{id}",
    };
    let dish = |serial: usize| json!({"name": format!("Étel {serial}"), "course": "soup"});
    let fields = || {
        vec![
            Field::text("name", dishes::NAME_MAX_CHARS),
            Field::new("course", Kind::Choice).checked_by("dishes_course_known"),
        ]
    };
    let id = bench.create(dishes.path, Encoding::Json, &dish(1)).await;
    forms.push(dishes.create(members::<DishRequest>(), fields(), dish));
    forms.push(dishes.edit(id, members::<DishRequest>(), fields(), dish));
    // „Új étel” of the dish picker creates the same record from the slot.
    let picker = Resource {
        path: "/api/admin/dishes/picker",
        ..dishes
    };
    let mut inline = picker.create(members::<DishRequest>(), fields(), dish);
    inline.write = "create in the picker";
    inline.inputs = Inputs::Unlisted {
        reason: "the picker makes the dish from the typed term and the slot's course: it has no \
                 input of its own that could show a marker",
        required: &["name", "course"],
    };
    forms.push(inline);
}

/// The posts, as a draft and as a published one.
async fn posts(bench: &Bench<'_>, records: &Records, forms: &mut Vec<Form>) {
    let posts = Resource {
        table: "posts",
        path: "/api/admin/posts",
        record: "/api/admin/posts/{id}",
    };
    let (author, label) = (records.author, records.label);
    let post = move |published: bool| {
        move |serial: usize| {
            json!({
                "title": format!("Hír {serial}"),
                "description": format!("Leírás {serial}"),
                "date": "2026-09-01",
                "label_ids": [label],
                "author_id": author,
                "color": "#1E88E5",
                "featured": false,
                "published": published,
                // Not a member of the create: the file part
                // (`form_rules::FILE_MEMBER`).
                "index_image": "file",
            })
        }
    };
    let fields = |published: bool| {
        let author = Field::new("author_id", Kind::Record { list: false });
        vec![
            Field::text("title", posts::TITLE_MAX_CHARS),
            Field::text("description", posts::DESCRIPTION_MAX_CHARS),
            Field::new("date", Kind::Day)
                .required_with("post.date_required")
                .checked_by("posts_published_has_date"),
            Field::new("label_ids", Kind::Record { list: true }).stored_in(Home::Rows {
                table: "post_labels",
                column: "label_id",
            }),
            if published {
                // An author who is not there is none (ADR 0018 §1.3).
                author
                    .required_with("post.author_required")
                    .unavailable_with("post.author_required")
                    .checked_by("posts_published_has_author")
            } else {
                author
            },
            Field::new("color", Kind::Color).checked_by("posts_color_format"),
            Field::new("featured", Kind::Switch),
            Field::new("published", Kind::Switch),
        ]
    };
    for (published, state, create, edit) in [
        (false, "draft", "create (draft)", "edit (draft)"),
        (true, "published", "create (published)", "edit (published)"),
    ] {
        let mut created = fields(published);
        created.push(
            Field::new("index_image", Kind::File)
                .required_with("post.index_image_required")
                .checked_by("posts_published_has_index_image"),
        );
        let mut form = posts
            .create(members::<PostRequest>(), created, post(published))
            .in_state(create, state);
        form.encoding = Encoding::Multipart;
        forms.push(form);

        let id = bench
            .create(posts.path, Encoding::Multipart, &post(published)(1))
            .await;
        let loaded = with_image(bench, &format!("{}/{id}", posts.path), "images").await;
        let stored = json!({"index_image": loaded["index_image"], "images": loaded["images"],
                            "content": "<p>Szöveg</p>"});
        let mut edited = fields(published);
        edited.extend([
            Field::new("index_image", Kind::Address { list: false })
                .required_with("post.index_image_required"),
            Field::new("images", Kind::Address { list: true }),
            body_field(),
        ]);
        forms.push(
            posts
                .edit(
                    id,
                    members::<PostEditRequest>(),
                    edited,
                    move |serial: usize| with(post(published)(serial), stored.clone()),
                )
                .in_state(edit, state),
        );
    }
}

/// The rich-text body of a post or a page.
fn body_field() -> Field {
    Field::new(
        "content",
        Kind::AsTyped(
            "a rich-text body is stored as the sanitiser writes it, with its own limit and its \
             own refusals (ADR 0013, ADR 0094; tests/requests/admin_posts_body.rs)",
        ),
    )
}

/// The pages.
async fn pages(bench: &Bench<'_>, forms: &mut Vec<Form>) {
    let pages = Resource {
        table: "pages",
        path: "/api/admin/pages",
        record: "/api/admin/pages/{id}",
    };
    let page = |serial: usize| {
        json!({"title": format!("Oldal {serial}"), "slug": format!("url-nev-{serial}"),
               "internal_note": format!("Megjegyzés {serial}"),
               "seo_description": format!("Leírás {serial}"), "published": false})
    };
    let mut fields = vec![
        Field::text("title", pages::TITLE_MAX_CHARS),
        Field::formatted("slug", slug::SLUG_MAX_CHARS, page_slug),
        Field::text("internal_note", pages::INTERNAL_NOTE_MAX_CHARS),
        Field::text("seo_description", pages::SEO_DESCRIPTION_MAX_CHARS),
        Field::new("published", Kind::Switch),
    ];
    let refusals = || {
        vec![
            refusal(
                "title",
                "field_too_short",
                None,
                vec![("title", json!("A"))],
            ),
            refusal(
                "slug",
                "page.slug_invalid",
                Some("pages_slug_format"),
                vec![("slug", json!("Nagy Betű"))],
            ),
        ]
    };
    let id = bench.create(pages.path, Encoding::Json, &page(1)).await;
    forms.push(
        pages
            .create(members::<PageRequest>(), fields.clone(), page)
            .refusing(refusals()),
    );
    fields.push(body_field());
    forms.push(
        pages
            .edit(id, members::<PageEditRequest>(), fields, move |serial| {
                with(page(serial), json!({"content": "<p>Szöveg</p>"}))
            })
            .refusing(refusals()),
    );
}

/// The menu items, one form for each kind, whose target is another field.
async fn menu_items(bench: &Bench<'_>, records: &Records, forms: &mut Vec<Form>) {
    const PAGE_CHECK: &str = "menu_items_page_link_has_page";
    const LINK_CHECK: &str = "menu_items_other_kinds_have_link";
    let items = Resource {
        table: "menu_items",
        path: "/api/admin/menu-items",
        record: "/api/admin/menu-items/{id}",
    };
    let (page, parent) = (records.page, records.parent);
    let item = move |kind: &'static str| {
        move |serial: usize| {
            json!({
                "name": format!("Menüpont {serial}"),
                "kind": kind,
                "page_id": (kind == "page_link").then_some(page),
                "link": match kind {
                    "internal_link" => json!("/hirek"),
                    "external_link" => json!("https://example.test/"),
                    _ => Value::Null,
                },
            })
        }
    };
    let link =
        |sample| Field::formatted("link", menu::LINK_MAX_CHARS, sample).checked_by(LINK_CHECK);
    let mismatch = "menu.kind_mismatch";
    let other_target = |field: &'static str, check, value| {
        vec![refusal(field, mismatch, Some(check), vec![(field, value)])]
    };
    for (kind, create, edit) in [
        ("page_link", "create (page_link)", "edit (page_link)"),
        (
            "internal_link",
            "create (internal_link)",
            "edit (internal_link)",
        ),
        (
            "external_link",
            "create (external_link)",
            "edit (external_link)",
        ),
    ] {
        let (target, hidden, refusals) = match kind {
            "page_link" => (
                Field::new("page_id", Kind::Record { list: false }).checked_by(PAGE_CHECK),
                "link",
                other_target("link", LINK_CHECK, json!("/hirek")),
            ),
            "internal_link" => (
                link(internal_link),
                "page_id",
                other_target("page_id", PAGE_CHECK, json!(page)),
            ),
            _ => (
                link(external_link),
                "page_id",
                other_target("page_id", PAGE_CHECK, json!(page)),
            ),
        };
        // The form of a kind neither shows nor fills the other target.
        let shown = |members: Vec<String>| members.into_iter().filter(move |name| name != hidden);
        let mut fields = vec![
            Field::text("name", menu::NAME_MAX_CHARS),
            Field::new("kind", Kind::Choice).checked_by("menu_items_kind_known"),
            target,
        ];
        let id = bench
            .create(
                items.path,
                Encoding::Json,
                &with(item(kind)(1), json!({"parent_id": null})),
            )
            .await;
        forms.push(
            items
                .edit(
                    id,
                    shown(members::<MenuItemEditRequest>()).collect(),
                    fields.clone(),
                    item(kind),
                )
                .in_state(edit, kind)
                .refusing(refusals.clone()),
        );
        fields.push(Field::new("parent_id", Kind::Record { list: false }));
        forms.push(
            items
                .create(
                    shown(members::<MenuItemCreateRequest>()).collect(),
                    fields,
                    move |serial| with(item(kind)(serial), json!({"parent_id": parent})),
                )
                .in_state(create, kind)
                .refusing(refusals),
        );
    }
}

/// Colleagues and accounts.
async fn people(bench: &Bench<'_>, forms: &mut Vec<Form>) {
    let colleagues = Resource {
        table: "colleagues",
        path: "/api/admin/colleagues",
        record: "/api/admin/colleagues/{id}",
    };
    let colleague = |serial: usize| {
        json!({"name": format!("Próba {serial}"), "jobs": format!("Munkakör {serial}"),
               "subjects": format!("Tantárgy {serial}"), "roles": format!("Szerep {serial}"),
               "category": "teachers", "awards": format!("Díj {serial}")})
    };
    let mut fields = vec![
        Field::text("name", colleagues::NAME_MAX_CHARS),
        Field::text("jobs", colleagues::TEXT_MAX_CHARS),
        Field::text("subjects", colleagues::TEXT_MAX_CHARS),
        Field::text("roles", colleagues::TEXT_MAX_CHARS),
        Field::new("category", Kind::Choice).checked_by("colleagues_category_known"),
        Field::text("awards", colleagues::TEXT_MAX_CHARS),
    ];
    let id = bench
        .create(colleagues.path, Encoding::Json, &colleague(1))
        .await;
    let record = format!("{}/{id}", colleagues.path);
    let image = with_image(bench, &record, "image").await["image"].take();
    forms.push(colleagues.create(members::<ColleagueRequest>(), fields.clone(), colleague));
    fields.push(Field::new("image", Kind::Address { list: false }));
    forms.push(colleagues.edit(
        id,
        members::<ColleagueEditRequest>(),
        fields,
        move |serial| with(colleague(serial), json!({"image": image})),
    ));

    let accounts = Resource {
        table: "users",
        path: "/api/admin/users",
        record: "/api/admin/users/{id}",
    };
    let account = |serial: usize| json!({"name": format!("Próba {serial}"), "email": format!("proba-{serial}@example.test")});
    let mut fields = vec![
        Field::text("name", users::NAME_MAX_CHARS),
        Field::formatted("email", users::EMAIL_MAX_CHARS, email),
    ];
    let id = bench
        .create(accounts.path, Encoding::Json, &account(1))
        .await;
    forms.push(accounts.create(members::<UserRequest>(), fields.clone(), account));
    fields.extend([
        Field::new("roles", Kind::Set).stored_in(Home::Rows {
            table: "user_roles",
            column: "role_id",
        }),
        Field::new("extra_permissions", Kind::Set)
            .stored_in(Home::Rows {
                table: "user_permissions",
                column: "permission",
            })
            .checked_by("user_permissions_permission_known"),
    ]);
    forms.push(
        accounts.edit(id, members::<UserEditRequest>(), fields, move |serial| {
            with(
                account(serial),
                json!({"roles": ["writer"], "extra_permissions": ["view logs"]}),
            )
        }),
    );
}

/// Makes the value of one member for a serial number.
type Make = Box<dyn Fn(usize) -> Value>;

/// „Fiókom”: the calling account's own name and address, with the password
/// for a new address.
fn own_account(user_id: i64, email_now: &str, forms: &mut Vec<Form>) {
    let email_now = email_now.to_owned();
    let states: [(&str, &str, Make); 2] = [
        (
            "edit (stored e-mail)",
            "stored_email",
            Box::new(move |_| json!(email_now)),
        ),
        (
            "edit (new e-mail)",
            "new_email",
            Box::new(|serial| json!(format!("sajat-{serial}@example.test"))),
        ),
    ];
    for (write, state, own_email) in states {
        forms.push(Form {
            resource: "account",
            write,
            method: Method::PUT,
            route: "/api/admin/account",
            path: Box::new(|_| "/api/admin/account".to_owned()),
            body: Box::new(move |serial| {
                json!({"name": format!("Próba {serial}"), "email": own_email(serial),
                       "current_password": PASSWORD})
            }),
            encoding: Encoding::Json,
            version: Some("/api/admin/auth/me".to_owned()),
            row: Row::Of("users", user_id),
            // The password first: its cases need the address of the state.
            fields: vec![
                Field::new("current_password", Kind::AsTyped(PASSWORDS))
                    .stored_in(Home::Nowhere("it is only compared (ADR 0006 §5)")),
                Field::text("name", users::NAME_MAX_CHARS),
                Field::formatted("email", users::EMAIL_MAX_CHARS, email),
            ],
            declares: vec![("", members::<AccountRequest>())],
            inputs: Inputs::Listed {
                resource: "account",
                form: "edit",
                state: Some(state),
            },
            refusals: Vec::new(),
        });
    }
}

/// Why a password is never trimmed.
const PASSWORDS: &str = "a password is taken as typed, white space included, so that it stays the \
                         one that the person knows (ADR 0006; domain::password_rule)";

/// The canteen's days.
async fn canteen_days(bench: &Bench<'_>, records: &Records, forms: &mut Vec<Form>) {
    let days = Resource {
        table: "canteen_days",
        path: "/api/admin/canteen-days",
        record: "/api/admin/canteen-days/{id}",
    };
    let dishes = records.dishes;
    let canteen_day = move |serial: usize| json!({"date": day(serial), "dish_ids": dishes[..canteen::MAX_DISHES]});
    let fields = || {
        let dish = Home::Rows {
            table: "canteen_day_dishes",
            column: "dish_id",
        };
        let slot = |path| Field::new(path, Kind::Record { list: false }).stored_in(dish);
        vec![
            Field::new("date", Kind::Day),
            Field::new("dish_ids", Kind::Set)
                .stored_in(dish)
                .required_with("canteen.dish_count"),
            slot("dish_ids.0"),
            slot("dish_ids.1"),
            slot("dish_ids.2"),
        ]
    };
    let refusals = || {
        vec![refusal(
            "dish_ids",
            "canteen.dish_count",
            Some("canteen_day_dishes_position_slot"),
            vec![("dish_ids", json!(dishes))],
        )]
    };
    let id = bench
        .create(days.path, Encoding::Json, &canteen_day(1))
        .await;
    // The edit first: a day belongs to one record, and the create's records
    // keep the days at the edge of the calendar.
    forms.push(
        days.edit(id, members::<CanteenDayRequest>(), fields(), canteen_day)
            .refusing(refusals()),
    );
    forms.push(
        days.create(members::<CanteenDayRequest>(), fields(), canteen_day)
            .refusing(refusals()),
    );
}

/// The events of the home page's calendar.
async fn events(bench: &Bench<'_>, forms: &mut Vec<Form>) {
    let events = Resource {
        table: "events",
        path: "/api/admin/events",
        record: "/api/admin/events/{id}",
    };
    let event = |serial: usize| {
        json!({"title": format!("Esemény {serial}"), "description": format!("Leírás {serial}"),
               "color": "#1E88E5", "starts_at": "2026-09-01 08:00:00",
               "ends_at": "2026-09-01 09:00:00"})
    };
    let fields = || {
        vec![
            Field::text("title", events::TITLE_MAX_CHARS),
            Field::text("description", events::DESCRIPTION_MAX_CHARS),
            Field::new("color", Kind::Color).checked_by("events_color_format"),
            Field::new(
                "starts_at",
                Kind::WallTime {
                    edges: &["0001-01-01 00:00:00"],
                },
            ),
            Field::new(
                "ends_at",
                Kind::WallTime {
                    edges: &["9999-12-31 23:59:59"],
                },
            ),
        ]
    };
    let refusals = || {
        vec![refusal(
            "ends_at",
            "event.ends_before_start",
            Some("events_ends_after_start"),
            vec![("ends_at", json!("2026-09-01 07:59:59"))],
        )]
    };
    let id = bench.create(events.path, Encoding::Json, &event(1)).await;
    forms.push(
        events
            .create(members::<EventRequest>(), fields(), event)
            .refusing(refusals()),
    );
    forms.push(
        events
            .edit(id, members::<EventRequest>(), fields(), event)
            .refusing(refusals()),
    );
}

/// The notices of the home page.
async fn notices(bench: &Bench<'_>, forms: &mut Vec<Form>) {
    let notices = Resource {
        table: "notices",
        path: "/api/admin/notices",
        record: "/api/admin/notices/{id}",
    };
    let notice = |serial: usize| {
        json!({"message": format!("Értesítés {serial}"), "link": format!("/hirek/{serial}"),
               "priority": "low", "visible_until": "2026-09-01 08:00:00"})
    };
    let fields = || {
        vec![
            Field::text("message", notices::MESSAGE_MAX_CHARS),
            Field::formatted("link", notices::LINK_MAX_CHARS, internal_link),
            Field::new("priority", Kind::Choice).checked_by("notices_priority_known"),
            Field::new(
                "visible_until",
                Kind::WallTime {
                    edges: &["0001-01-01 00:00:00", "9999-12-31 23:59:59"],
                },
            ),
        ]
    };
    let id = bench.create(notices.path, Encoding::Json, &notice(1)).await;
    forms.push(notices.create(members::<NoticeRequest>(), fields(), notice));
    forms.push(notices.edit(id, members::<NoticeRequest>(), fields(), notice));
}

/// The partner banners of the home page.
async fn banners(bench: &Bench<'_>, forms: &mut Vec<Form>) {
    let banners = Resource {
        table: "banners",
        path: "/api/admin/banners",
        record: "/api/admin/banners/{id}",
    };
    let banner = |serial: usize| {
        json!({"image": "uploads/partnerek/logo.png", "alt": format!("Partner {serial}"),
               "link": "https://example.test/", "height": 80, "visible": true})
    };
    let fields = || {
        vec![
            library_field("image", library_image),
            Field::text("alt", banners::ALT_MAX_CHARS),
            Field::formatted("link", banners::LINK_MAX_CHARS, external_link),
            Field::new(
                "height",
                Kind::Number {
                    min: banners::HEIGHT_MIN,
                    max: banners::HEIGHT_MAX,
                },
            )
            .checked_by("banners_height_in_range"),
            Field::new("visible", Kind::Switch),
        ]
    };
    let refusals = || {
        vec![refusal(
            "image",
            "field_invalid_library_image",
            Some("banners_image_in_uploads"),
            vec![("image", json!("masik/logo.png"))],
        )]
    };
    let id = bench.create(banners.path, Encoding::Json, &banner(1)).await;
    forms.push(
        banners
            .create(members::<BannerRequest>(), fields(), banner)
            .refusing(refusals()),
    );
    forms.push(
        banners
            .edit(id, members::<BannerRequest>(), fields(), banner)
            .refusing(refusals()),
    );
}

/// The issues of the Diáktoll.
async fn diaktoll_issues(bench: &Bench<'_>, forms: &mut Vec<Form>) {
    let issues = Resource {
        table: "diaktoll_issues",
        path: "/api/admin/diaktoll-issues",
        record: "/api/admin/diaktoll-issues/{id}",
    };
    let issue = |serial: usize| {
        json!({"title": format!("Szám {serial}"), "date": "2026-09-01", "pdf": PDF,
               "cover_image": "uploads/diaktoll/borito.png", "published": false})
    };
    let fields = || {
        vec![
            Field::text("title", diaktoll::TITLE_MAX_CHARS),
            Field::new("date", Kind::Day),
            library_field("pdf", issue_pdf).with_text(|text| {
                text.unreachable_limit = Some((
                    "the document must exist, and no file system holds a path that long",
                    "field_missing_library_file",
                ));
            }),
            library_field("cover_image", library_image),
            Field::new("published", Kind::Switch),
        ]
    };
    let refusals = || {
        vec![
            refusal(
                "pdf",
                "field_outside_library_folder",
                Some("diaktoll_issues_pdf_in_folder"),
                vec![("pdf", json!("uploads/docs/proba.pdf"))],
            ),
            refusal(
                "cover_image",
                "field_invalid_library_image",
                Some("diaktoll_issues_cover_image_in_uploads"),
                vec![("cover_image", json!("masik/borito.png"))],
            ),
        ]
    };
    let id = bench.create(issues.path, Encoding::Json, &issue(1)).await;
    forms.push(
        issues
            .create(members::<DiaktollIssueRequest>(), fields(), issue)
            .refusing(refusals()),
    );
    forms.push(
        issues
            .edit(id, members::<DiaktollIssueRequest>(), fields(), issue)
            .refusing(refusals()),
    );
}

/// The one record of the site settings.
fn site_settings(forms: &mut Vec<Form>) {
    const ROUTE: &str = "/api/admin/site-settings";
    let phones = |count: usize| {
        let phone = json!({"number": "56/123-456", "label": "Titkárság"});
        json!(vec![phone; count])
    };
    forms.push(Form {
        resource: "site_settings",
        write: "edit",
        method: Method::PUT,
        route: ROUTE,
        path: Box::new(|_| ROUTE.to_owned()),
        body: Box::new(move |serial| {
            json!({"address": format!("Próba utca {serial}."), "phones": phones(2),
                   "contact_email": format!("kapcsolat-{serial}@example.test"),
                   "footer_email": format!("lablec-{serial}@example.test"),
                   "om_identifier": digits(serial, site_settings::OM_IDENTIFIER_DIGITS)})
        }),
        encoding: Encoding::Json,
        version: Some(ROUTE.to_owned()),
        row: Row::Of("site_settings", 1),
        fields: vec![
            Field::text("address", site_settings::ADDRESS_MAX_CHARS),
            Field::new("phones", Kind::Set),
            Field::formatted(
                "phones.0.number",
                site_settings::NUMBER_MAX_CHARS,
                phone_number,
            ),
            Field::text("phones.0.label", site_settings::LABEL_MAX_CHARS),
            Field::formatted("contact_email", site_settings::EMAIL_MAX_CHARS, email),
            Field::formatted("footer_email", site_settings::EMAIL_MAX_CHARS, email),
            Field::formatted("om_identifier", site_settings::OM_IDENTIFIER_DIGITS, digits),
        ],
        declares: vec![
            ("", members::<SiteSettingsRequest>()),
            ("phones.0", members::<SitePhone>()),
        ],
        inputs: Inputs::Listed {
            resource: "site_settings",
            form: "edit",
            state: None,
        },
        refusals: vec![
            refusal(
                "phones",
                "site_settings.too_many_phones",
                None,
                vec![("phones", phones(site_settings::PHONES_MAX + 1))],
            ),
            refusal(
                "phones.1.number",
                "field_required",
                None,
                vec![("phones.1.number", json!(" "))],
            ),
            refusal(
                "om_identifier",
                "site_settings.om_identifier_invalid",
                Some("site_settings_om_identifier_format"),
                vec![("om_identifier", json!("12345"))],
            ),
        ],
    });
}

/// The names of the media library: a new folder's, and a renamed entry's.
fn media_names(volume: &TempMedia, forms: &mut Vec<Form>) {
    const IN_VOLUME: Row = Row::None("the library is the media volume, not a table (ADR 0015 §5)");
    let form = |write, form, route: &'static str, declares, body| Form {
        resource: "media",
        write,
        method: Method::POST,
        route,
        path: Box::new(move |_| route.to_owned()),
        body,
        encoding: Encoding::Json,
        version: None,
        row: IN_VOLUME,
        fields: vec![media_name()],
        declares: vec![("", declares)],
        inputs: Inputs::Listed {
            resource: "media",
            form,
            state: None,
        },
        refusals: Vec::new(),
    };
    // The folder or the entry is the one that the page shows, not a field.
    let named = |members: Vec<String>| members.into_iter().filter(|name| name == "name").collect();
    forms.push(form(
        "create a folder",
        "create",
        "/api/admin/media/folders",
        named(members::<MediaFolderRequest>()),
        Box::new(|serial| json!({"parent": "uploads/docs", "name": format!("Mappa {serial}")})),
    ));
    let root = volume.settings().root.clone();
    forms.push(form(
        "rename",
        "edit",
        "/api/admin/media/rename",
        named(members::<MediaRenameRequest>()),
        Box::new(move |serial| {
            // An entry of its own for each request, which the rename moves.
            let path = format!("uploads/docs/regi-{serial}");
            fs::create_dir_all(root.join(&path)).expect("create the folder");
            json!({"path": path, "name": format!("Új {serial}")})
        }),
    ));
}

/// A write that reads JSON without a field.
fn json_write(
    method: Method,
    route: &str,
    reason: &'static str,
    sample: Value,
    declares: Vec<(&'static str, Vec<String>)>,
) -> OtherWrite {
    OtherWrite {
        method,
        route: format!("/api/admin{route}"),
        reason,
        sent_to: None,
        body: OtherBody::Json {
            encoding: Encoding::Json,
            sample,
            declares,
            left_out: &[],
        },
    }
}

/// A write that reads no JSON.
fn plain_write(route: &str, reason: &'static str, body: OtherBody) -> OtherWrite {
    OtherWrite {
        method: Method::POST,
        route: format!("/api/admin{route}"),
        reason,
        sent_to: None,
        body,
    }
}

/// The trash steps that every resource with a trash has (ADR 0011).
fn trash_steps(route: &'static str) -> Vec<OtherWrite> {
    const ONE: &str = "a trash step of the record that the path names";
    const MANY: &str = "a trash step of the records that the ids name";
    let mut steps = vec![OtherWrite {
        method: Method::DELETE,
        route: format!("/api/admin/{route}/{{id}}"),
        reason: ONE,
        sent_to: None,
        body: OtherBody::Nothing,
    }];
    for step in ["restore", "purge"] {
        let route = format!("/{route}/{{id}}/{step}");
        steps.push(plain_write(&route, ONE, OtherBody::Nothing));
    }
    for step in ["delete", "restore"] {
        steps.push(json_write(
            Method::POST,
            &format!("/{route}/{step}"),
            MANY,
            json!({"ids": [NO_RECORD]}),
            vec![("", members::<TrashIdsRequest>())],
        ));
    }
    steps
}

/// The credentials: every value is only compared or hashed.
fn credentials() -> Vec<OtherWrite> {
    const SIGN_IN: &str = "a credential is compared with the stored account and never stored; \
                           an unknown one is refused as such, whatever it holds (ADR 0006 §4)";
    const NEW_PASSWORD: &str = "a new password is hashed as typed, with the length rule of \
                                domain::password_rule (ADR 0006 §5)";
    const SECOND_FACTOR: &str = "a password and a one-time code, only compared (ADR 0006 §6)";
    let password = "nem ez a jelszó";
    let post = |route, reason, sample, members| {
        json_write(Method::POST, route, reason, sample, vec![("", members)])
    };
    let mut writes = vec![
        post(
            "/auth/login",
            SIGN_IN,
            json!({"email": "senki@example.test", "password": password}),
            members::<LoginRequest>(),
        ),
        post(
            "/auth/token",
            SIGN_IN,
            json!({"email": "senki@example.test", "password": password, "code": "123456"}),
            members::<TokenRequest>(),
        ),
        post(
            "/auth/reset-password",
            NEW_PASSWORD,
            json!({"token": "nincs ilyen", "new_password": "egy új jelszó 2026"}),
            members::<ResetPasswordRequest>(),
        ),
        post(
            "/auth/change-password",
            NEW_PASSWORD,
            json!({"current_password": password, "new_password": "egy új jelszó 2026"}),
            members::<ChangePasswordRequest>(),
        ),
        post(
            "/account/totp/confirm",
            SECOND_FACTOR,
            json!({"current_password": password, "code": "123456"}),
            members::<TotpConfirmRequest>(),
        ),
        post(
            "/account/totp/recovery-codes",
            SECOND_FACTOR,
            json!({"current_password": password, "code": "123456"}),
            members::<RecoveryCodesRequest>(),
        ),
    ];
    let mut disable = post(
        "/account/totp/disable",
        SECOND_FACTOR,
        json!({"current_password": password, "code": "123456"}),
        members::<TotpDisableRequest>(),
    );
    if let OtherBody::Json { left_out, .. } = &mut disable.body {
        // A body holds the code or a recovery code, never both.
        *left_out = &["recovery_code"];
    }
    writes.push(disable);
    writes.push(plain_write(
        "/auth/totp",
        "the second step of the sign-in reads one code, and only behind the cookie of the first \
         (ADR 0006 §4)",
        OtherBody::CheckedIn("tests/requests/auth_totp.rs"),
    ));
    writes.extend(
        [
            "/auth/logout",
            "/auth/refresh",
            "/account/totp/start",
            "/users/{id}/reset-link",
            "/users/{id}/temporary-password",
            "/users/{id}/totp-reset",
            "/users/{id}/unlock",
        ]
        .map(|route| plain_write(route, "a step without a body", OtherBody::Nothing)),
    );
    writes
}

/// The media library's requests that name entries by their paths alone.
fn media_paths() -> Vec<OtherWrite> {
    const PATHS: &str = "the paths of entries that the page shows, compared byte for byte \
                         (domain::media_paths)";
    vec![
        json_write(
            Method::POST,
            "/media/move",
            PATHS,
            json!({"path": "uploads/docs/nincs", "folder": "uploads"}),
            vec![("", members::<MediaMoveRequest>())],
        ),
        json_write(
            Method::POST,
            "/media/delete",
            PATHS,
            json!({"paths": ["uploads/docs/nincs"]}),
            vec![("", members::<MediaDeleteRequest>())],
        ),
        json_write(
            Method::POST,
            "/media/references",
            PATHS,
            json!({"paths": ["uploads/docs/nincs"]}),
            vec![("", members::<MediaReferencesRequest>())],
        ),
    ]
}

/// The steps of one record or of the library that carry no text of a person.
fn steps() -> Vec<OtherWrite> {
    const STATE: &str = "a state step, which states only the version it is based on (ADR 0064)";
    const PLACE: &str = "a move: a place in the order, which the server brings into its range";
    let mut writes = vec![
        json_write(
            Method::POST,
            "/users/bulk-deactivate",
            STATE,
            json!({"ids": [NO_RECORD]}),
            vec![("", members::<TrashIdsRequest>())],
        ),
        json_write(
            Method::POST,
            "/menu-items/{id}/move",
            PLACE,
            json!({"parentId": NO_RECORD, "index": 0}),
            vec![("", members::<MenuItemMoveRequest>())],
        ),
        json_write(
            Method::POST,
            "/banners/{id}/move",
            PLACE,
            json!({"index": 0}),
            vec![("", members::<BannerMoveRequest>())],
        ),
        OtherWrite {
            sent_to: Some("/api/admin/canteen-weeks/2026/40".to_owned()),
            ..json_write(
                Method::PUT,
                "/canteen-weeks/{iso_year}/{iso_week}",
                "the week's grid has one row per weekday of the path and only dishes to choose: \
                 no text, and no field that is required, because an empty weekday is a day \
                 without a menu; its rules are checked in \
                 tests/requests/admin_canteen_weeks_save.rs",
                json!({"days": [{"date": "2026-09-28",
                                 "loaded": {"id": NO_RECORD, "version": NO_VERSION},
                                 "dish_ids": [NO_RECORD, null, null]}]}),
                vec![
                    ("", members::<CanteenWeekRequest>()),
                    ("days.0", members::<CanteenWeekDayRequest>()),
                    ("days.0.loaded", members::<LoadedCanteenDay>()),
                ],
            )
        },
    ];
    writes.extend(media_paths());
    for step in ["deactivate", "activate"] {
        writes.push(json_write(
            Method::POST,
            &format!("/users/{{id}}/{step}"),
            STATE,
            version_sample(),
            vec![("", members::<VersionRequest>())],
        ));
    }
    for step in ["restore", "purge"] {
        writes.push(json_write(
            Method::POST,
            &format!("/trash/{step}"),
            "a trash step of records of any resource",
            json!({"records": [{"resource": "labels", "id": NO_RECORD}]}),
            vec![
                ("", members::<TrashStepRequest>()),
                ("records.0", members::<TrashRecordRef>()),
            ],
        ));
    }
    writes.push(json_write(
        Method::POST,
        "/media/restore",
        "a trash step of the library's entries",
        json!({"ids": [NO_RECORD]}),
        vec![("", members::<TrashIdsRequest>())],
    ));
    writes.extend(
        [
            "/posts/{id}/preview-token",
            "/pages/{id}/clone",
            "/media/{id}/restore",
            "/media/{id}/purge",
        ]
        .map(|route| plain_write(route, "a step without a body", OtherBody::Nothing)),
    );
    writes
}

/// A body that states a version alone.
fn version_sample() -> Value {
    json!({"version": NO_VERSION, "overwrite": false})
}

/// The uploads.
///
/// - `records`: the records that get the images.
fn uploads(records: &Records) -> Vec<OtherWrite> {
    let mut writes = Vec::new();
    for (route, id) in [
        ("/authors/{id}/image", records.author),
        ("/colleagues/{id}/image", records.colleague),
        ("/posts/{id}/index_image", records.post),
        ("/posts/{id}/images", records.post),
    ] {
        let mut upload = json_write(
            Method::POST,
            route,
            "a file, after the version it is based on (ADR 0064 §4)",
            version_sample(),
            vec![("", members::<VersionRequest>())],
        );
        if let OtherBody::Json { encoding, .. } = &mut upload.body {
            *encoding = Encoding::Multipart;
        }
        // The handler looks the record up first (ADR 0064 §4).
        let record = id.to_string();
        upload.sent_to = Some(upload.route.replace("{id}", &record));
        writes.push(upload);
    }
    writes.extend(
        [
            "/posts/{id}/editor-images",
            "/pages/{id}/editor-images",
            "/media/files",
        ]
        .map(|route| {
            plain_write(
                route,
                "a file alone; the name it is stored under follows the name rule of a new \
                 folder (tests/requests/admin_media_upload.rs)",
                OtherBody::File,
            )
        }),
    );
    writes
}

/// The resources that have a trash, by the segment of their routes.
const WITH_TRASH: [&str; 13] = [
    "labels",
    "authors",
    "posts",
    "pages",
    "menu-items",
    "colleagues",
    "events",
    "notices",
    "dishes",
    "banners",
    "canteen-days",
    "diaktoll-issues",
    "users",
];

/// Every write of the admin API and everything it stores, with the records
/// that the forms name or edit, created through the API.
///
/// - `bench`: the server and an account that may call every write.
/// - `volume`: the media volume of the test.
/// - `email_now`: the address of that account, whose password is
///   [`PASSWORD`].
pub async fn registry(bench: &Bench<'_>, volume: &TempMedia, email_now: &str) -> Registry {
    let document = volume.settings().root.join(PDF);
    fs::create_dir_all(document.parent().expect("a folder")).expect("create the folder");
    fs::write(&document, b"%PDF-1.7").expect("write the document");

    let create = |path: &'static str, body: Value| async move {
        bench.create(path, Encoding::Json, &body).await
    };
    let dish = |name: &str, course: &str| {
        create("/api/admin/dishes", json!({"name": name, "course": course}))
    };
    let records = Records {
        author: create(
            "/api/admin/authors",
            json!({"name": "Alma szakkör", "description": null}),
        )
        .await,
        colleague: create(
            "/api/admin/colleagues",
            json!({"name": "Minta Tanár", "jobs": null, "subjects": null, "roles": null,
                   "category": "teachers", "awards": null}),
        )
        .await,
        post: bench
            .create(
                "/api/admin/posts",
                Encoding::Multipart,
                &json!({"title": "Tanévnyitó", "description": null, "date": "2026-09-01",
                        "label_ids": [], "author_id": null, "color": "#1E88E5",
                        "featured": false, "published": false}),
            )
            .await,
        label: create(
            "/api/admin/labels",
            json!({"name": "Hírek", "color": "#1E88E5"}),
        )
        .await,
        page: create(
            "/api/admin/pages",
            json!({"title": "Információ", "slug": null, "published": true}),
        )
        .await,
        parent: create(
            "/api/admin/menu-items",
            json!({"name": "Iskola", "kind": "internal_link", "page_id": null,
                   "link": "/iskola", "parent_id": null}),
        )
        .await,
        dishes: [
            dish("Gulyásleves", "soup").await,
            dish("Rakott krumpli", "main_dish").await,
            dish("Palacsinta", "dessert").await,
            dish("Almás pite", "dessert").await,
        ],
    };

    let mut forms = Vec::new();
    small_resources(bench, &mut forms).await;
    posts(bench, &records, &mut forms).await;
    pages(bench, &mut forms).await;
    menu_items(bench, &records, &mut forms).await;
    people(bench, &mut forms).await;
    canteen_days(bench, &records, &mut forms).await;
    events(bench, &mut forms).await;
    notices(bench, &mut forms).await;
    banners(bench, &mut forms).await;
    diaktoll_issues(bench, &mut forms).await;
    site_settings(&mut forms);
    media_names(volume, &mut forms);
    own_account(bench.user_id, email_now, &mut forms);

    let mut others = steps();
    others.extend(uploads(&records));
    others.extend(credentials());
    others.extend(WITH_TRASH.into_iter().flat_map(trash_steps));
    Registry {
        forms,
        others,
        other_tables: other_tables(),
        other_columns: other_columns(),
        other_checks: other_checks(),
        exceptions: exceptions(),
    }
}

/// The tables that no form writes.
fn other_tables() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "activity_log",
            "the server's own log of every write (ADR 0011)",
        ),
        (
            "revisions",
            "the server's own copy of every save (ADR 0011)",
        ),
        (
            "roles",
            "the four roles, which a migration writes (ADR 0007)",
        ),
        (
            "password_reset_tokens",
            "one-time links that the server makes (ADR 0006 §5)",
        ),
        (
            "user_recovery_codes",
            "codes that the server makes (ADR 0006 §6)",
        ),
        (
            "login_throttle_accounts",
            "counters of the sign-in (ADR 0023)",
        ),
        (
            "login_throttle_addresses",
            "counters of the sign-in (ADR 0023)",
        ),
        (
            "media_storage_scans",
            "the daily measurement of the uploads volume (ADR 0019 §6)",
        ),
        (
            "media_storage_folders",
            "the sums of that measurement, per folder (ADR 0019 §6)",
        ),
        (
            "public_read_counts",
            "counters of the public site's readers (ADR 0019 §6)",
        ),
        ("seaql_migrations", "the migrator's own list"),
    ]
}

/// The columns that no field is stored in, of the tables that hold fields.
fn other_columns() -> Vec<(&'static str, &'static str, &'static str)> {
    const OWNER: &str = "the record that the form saves, whose list the row belongs to";
    const TAG: &str = "the server's own tag of the stored body (ADR 0013 §8)";
    const PLACE: &str = "a move sets it, not a form (ADR 0018 §3)";
    const CREDENTIAL: &str = "a credential step sets it, not a form (ADR 0006)";
    let mut columns = vec![
        ("banners", "position", PLACE),
        ("menu_items", "position", PLACE),
        (
            "posts",
            "content_text",
            "the server makes it from the body (ADR 0020)",
        ),
        ("posts", "preview_token", "the server makes it (ADR 0068)"),
        (
            "posts",
            "publish_at",
            "no form offers a timed publication yet (ADR 0009)",
        ),
        ("users", "pid", "the server makes it"),
        (
            "users",
            "active",
            "a state step sets it, not a form (ADR 0006 §7)",
        ),
        ("users", "last_login_at", "the sign-in sets it"),
        (
            "users",
            "anonymised_at",
            "the permanent delete sets it (ADR 0011)",
        ),
        ("post_labels", "post_id", OWNER),
        ("user_roles", "user_id", OWNER),
        ("user_permissions", "user_id", OWNER),
        ("canteen_day_dishes", "canteen_day_id", OWNER),
        (
            "canteen_day_dishes",
            "position",
            "the dish's place in the list, which the server counts (ADR 0018 §4.1)",
        ),
    ];
    for table in ["posts", "pages"] {
        columns.extend([(table, "content_policy", TAG), (table, "content_mac", TAG)]);
    }
    for column in [
        "password_hash",
        "must_change_password",
        "temp_password_expires_at",
        "temp_password_issued_by",
        "token_version",
        "totp_secret_encrypted",
        "totp_enabled_at",
        "totp_last_step",
    ] {
        columns.push(("users", column, CREDENTIAL));
    }
    columns
}

/// The CHECKs of the tables that hold fields that no request can break.
fn other_checks() -> Vec<(&'static str, &'static str, &'static str)> {
    const MIDNIGHT: &str = "the server makes the midnight from a calendar day (ADR 0010)";
    const LIST: &str = "the server writes the list itself";
    const SHAPE: &str = "no form writes one of its columns alone";
    vec![
        (
            "canteen_days",
            "canteen_days_date_budapest_midnight",
            MIDNIGHT,
        ),
        (
            "diaktoll_issues",
            "diaktoll_issues_date_budapest_midnight",
            MIDNIGHT,
        ),
        ("posts", "posts_date_budapest_midnight", MIDNIGHT),
        ("posts", "posts_images_array", LIST),
        ("site_settings", "site_settings_phones_array", LIST),
        (
            "site_settings",
            "site_settings_single_row",
            "the route names no id",
        ),
        ("users", "users_anonymised_shape", SHAPE),
        (
            "users",
            "users_email_present",
            "an address is required, so no form clears it",
        ),
        ("users", "users_temp_password_issuer_pending", SHAPE),
    ]
}

/// The deviations that stay.
fn exceptions() -> Vec<Exception> {
    const SLUG: &str = "the server makes a new page's slug from its title when none is given \
                        (ADR 0018 §2.3)";
    const TIME: &str = "the DTO reads a wall time and no empty one, so the whole body is refused; \
                        the form does not send an empty time (dtos::admin::events)";
    const KIND: &str = "the DTO reads one of the three kinds and no empty one, so the whole body \
                        is refused; the form's radio buttons always hold one";
    // The titles are „Oldal <number>”, which no other page has.
    let slug_of_title = |body: &Value| {
        let title = body["title"].as_str().expect("the page's title");
        json!(title.to_lowercase().replace(' ', "-"))
    };
    let mut exceptions: Vec<Exception> = [Rule::Empty, Rule::Blank]
        .map(|rule| Exception {
            resource: "pages",
            write: "create",
            field: "slug",
            rule,
            instead: Instead::Saves(slug_of_title),
            reason: SLUG,
        })
        .into();
    let refused = |resource, write, field, reason| Exception {
        resource,
        write,
        field,
        rule: Rule::Empty,
        instead: Instead::RefusesTheBody,
        reason,
    };
    for write in ["create", "edit"] {
        for time in ["starts_at", "ends_at"] {
            exceptions.push(refused("events", write, time, TIME));
        }
    }
    for write in [
        "create (page_link)",
        "create (internal_link)",
        "create (external_link)",
        "edit (page_link)",
        "edit (internal_link)",
        "edit (external_link)",
    ] {
        exceptions.push(refused("menu_items", write, "kind", KIND));
    }
    exceptions
}
