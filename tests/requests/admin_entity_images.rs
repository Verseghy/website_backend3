//! What every entity image shares (parity MEDIA-01, SHR-15, NEW-14; ADR 0011
//! §4, §6, ADR 0015 §3, §6, §7), run through the same steps for each column
//! of the file-owner registry: an author's image, a post's index image and
//! gallery, and a colleague's image.
//!
//! - **The name, the folder, the stored value and the address.** An upload
//!   gets a generated name in the folder that backend1 wrote, the row stores
//!   the legacy shape of the value (`<name>`, `index/<name>` for a post's
//!   index image), and the admin answers the address that the legacy URL
//!   rule gives, `/storage/<disk>/<stored value>`.
//! - **Optimised.** The stored file is the optimiser's, without the
//!   upload's GPS position.
//! - **Replace and clear.** A new upload replaces the image (a gallery's is
//!   added), an edit clears it (a post's index image cannot be cleared, so a
//!   post clears its gallery), and neither removes a file: a revision still
//!   shows it.
//! - **Removed by the purge alone, and only when nothing names it.** A
//!   delete and a restore keep every file; the purge removes the record's
//!   files that no other row names, and leaves the one that another record's
//!   row names.
//!
//! The entity's own tests hold the rest of each upload (`admin_*_image.rs`,
//! `admin_posts_gallery.rs`) and of each trash (`admin_*_trash.rs`). Every
//! account and record is invented, and each entity gets a media volume of
//! its own.

use std::{collections::BTreeSet, fs, path::PathBuf};

use axum::http::{Method, StatusCode};
use axum_test::{TestResponse, TestServer};
use backend3::{
    domain::{
        authors,
        authz::Role,
        colleagues,
        media_rules::{is_entity_image_name, stored_image_path, stored_value},
        owned_files::{FILE_OWNERS, FileOwner},
        posts,
        storage_rules::entity_image_url,
    },
    models::users::Model as User,
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};

use super::{
    admin_authors_image::files,
    admin_authors_trash::use_owned_volume,
    admin_authors_write, admin_colleagues_write,
    admin_media_upload::{part, post_parts},
    admin_posts_write,
};
use crate::support::{
    TempMedia, admin_probe::account_with, image_fixture, trash::call, with_server,
};

/// A column of the file-owner registry, with the routes that write it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Owner {
    /// The registry's line.
    file: FileOwner,
    /// The entity's list route, below which its records are.
    pub(super) list: &'static str,
    /// The upload route below the record's path.
    pub(super) upload: &'static str,
}

/// Every column of the registry, in its order.
pub(super) const OWNERS: [Owner; 4] = [
    Owner {
        file: authors::IMAGE_OWNER,
        list: "/api/admin/authors",
        upload: "image",
    },
    Owner {
        file: colleagues::IMAGE_OWNER,
        list: "/api/admin/colleagues",
        upload: "image",
    },
    Owner {
        file: posts::INDEX_IMAGE_OWNER,
        list: "/api/admin/posts",
        upload: "index_image",
    },
    Owner {
        file: posts::GALLERY_OWNER,
        list: "/api/admin/posts",
        upload: "images",
    },
];

/// An account with the `admin` role, which holds every permission and may
/// purge.
async fn admin(ctx: &AppContext) -> User {
    account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await
}

/// The name that [`create`] gives a record of `owner`, which an edit sends
/// again.
fn name_of(owner: Owner) -> &'static str {
    match owner.file.entity {
        "authors" => "Alma szakkör",
        "colleagues" => "Alma Próba",
        _ => "Képes hír",
    }
}

/// Creates a record of `owner`'s entity through its route and returns its
/// id: an author or a colleague without an image, or a post with the small
/// GIF that a create brings.
pub(super) async fn create(
    (server, ctx): (&TestServer, &AppContext),
    user: &User,
    owner: Owner,
) -> i64 {
    let name = name_of(owner);
    match owner.file.entity {
        "authors" => admin_authors_write::create(server, ctx, user, name, None).await,
        "colleagues" => {
            let body = admin_colleagues_write::teacher(name);
            admin_colleagues_write::create(server, ctx, user, &body).await
        }
        _ => admin_posts_write::create(server, ctx, user, name).await,
    }
}

/// The JPEG with a GPS position that every upload sends.
fn camera() -> Vec<u8> {
    image_fixture("jpeg/camera.jpg")
}

/// Uploads [`camera`] as `Kép 1.JPG` to `owner`'s column of record `id` and
/// returns the new image's address: the column's member of the answer, or
/// the last address of a gallery's.
async fn upload(app: (&TestServer, &AppContext), user: &User, owner: Owner, id: i64) -> String {
    let path = format!("{}/{id}/{}", owner.list, owner.upload);
    let parts = [part("file", "Kép 1.JPG", &camera())];
    let response = post_parts(app, Some(user), &path, &parts).await;
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    address_in(&response.json::<Value>()[owner.file.column], owner)
}

/// The image's address in `member`, a record's member for `owner`'s column:
/// the address itself, or the last one of a gallery.
fn address_in(member: &Value, owner: Owner) -> String {
    let address = match member {
        Value::Array(addresses) => addresses.last(),
        single => Some(single),
    };
    let address = address.and_then(Value::as_str);
    let address = address.unwrap_or_else(|| panic!("{}: {member}", owner.file.column));
    address.to_owned()
}

/// The file name at the end of `address`.
fn name_in(address: &str) -> &str {
    address.rsplit('/').next().expect("a segment")
}

/// The stored values of `owner`'s column in record `id`, in their order:
/// none, one, or a gallery's.
async fn stored(ctx: &AppContext, owner: Owner, id: i64) -> Vec<String> {
    let FileOwner { entity, column, .. } = owner.file;
    let sql = format!("SELECT to_jsonb({column}) FROM {entity} WHERE id = {id}");
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, &sql))
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .expect("the record");
    // A NULL column gives SQL's NULL, not JSON's.
    let value: Option<Value> = row.try_get_by_index(0).expect("a JSON value");
    match value.unwrap_or(Value::Null) {
        Value::Null => Vec::new(),
        Value::String(value) => vec![value],
        Value::Array(values) => values
            .iter()
            .map(|value| value.as_str().expect("a value").to_owned())
            .collect(),
        other => panic!("{sql}: {other}"),
    }
}

/// Makes record `id` name `value` in `owner`'s column, as no route does:
/// another record's file, which the purge must keep.
async fn name_file(ctx: &AppContext, owner: Owner, id: i64, value: &str) {
    let FileOwner { entity, column, .. } = owner.file;
    let value = match column {
        "images" => json!([value]).to_string(),
        _ => value.to_owned(),
    };
    let sql = format!("UPDATE {entity} SET {column} = '{value}' WHERE id = {id}");
    ctx.db
        .execute_unprepared(&sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Clears `owner`'s column of record `id` with an edit, and asserts that the
/// edit was saved. A post's index image cannot be cleared (ADR 0018 §1.2),
/// so it is left as it is.
async fn clear((server, ctx): (&TestServer, &AppContext), user: &User, owner: Owner, id: i64) {
    let name = name_of(owner);
    let path = format!("{}/{id}", owner.list);
    let response = match (owner.file.entity, owner.file.column) {
        ("authors", _) => {
            let body = json!({"name": name, "description": null, "image": null});
            admin_authors_write::send(server, ctx, &Method::PUT, &path, user, &body).await
        }
        ("colleagues", _) => {
            let body = json!({"name": name, "category": "teachers", "image": null});
            admin_colleagues_write::send(server, ctx, &Method::PUT, &path, user, &body).await
        }
        (_, "images") => {
            let mut body = admin_posts_write::post(name);
            body["images"] = json!([]);
            admin_posts_write::send(server, ctx, &Method::PUT, &path, user, &body).await
        }
        _ => return,
    };
    assert_eq!(response.status_code(), StatusCode::OK, "{path}");
    assert_eq!(stored(ctx, owner, id).await, Vec::<String>::new(), "{path}");
}

/// Takes the trash step `step` of record `id` of `owner`'s entity as `user`
/// and asserts that it was done.
async fn step(
    (server, ctx): (&TestServer, &AppContext),
    user: &User,
    owner: Owner,
    step: &str,
    id: i64,
) {
    let record = format!("{}/{id}", owner.list);
    let (method, path, expected) = match step {
        "delete" => (Method::DELETE, record, StatusCode::OK),
        "purge" => (
            Method::POST,
            format!("{record}/purge"),
            StatusCode::NO_CONTENT,
        ),
        step => (Method::POST, format!("{record}/{step}"), StatusCode::OK),
    };
    let response: TestResponse = call(server, ctx, method, &path, Some(user)).await;
    assert_eq!(response.status_code(), expected, "{path}");
}

/// The files on `volume`, as paths below its root.
fn on_volume(volume: &TempMedia) -> BTreeSet<PathBuf> {
    files(volume).into_iter().collect()
}

/// Whether `bytes` hold the corpus file's EXIF GPS pointer (tag 0x8825,
/// LONG, count 1), in either byte order.
fn has_gps(bytes: &[u8]) -> bool {
    let big = [0x88, 0x25, 0x00, 0x04, 0x00, 0x00, 0x00, 0x01];
    let little = [0x25, 0x88, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00];
    bytes
        .windows(8)
        .any(|window| window == big || window == little)
}

#[test]
fn every_column_of_the_file_owner_registry_is_checked_here() {
    // A slice that adds an owned column adds it to `OWNERS` too.
    let checked: Vec<FileOwner> = OWNERS.iter().map(|owner| owner.file).collect();
    assert_eq!(checked, FILE_OWNERS);
}

#[tokio::test]
async fn every_entity_image_is_named_stored_and_addressed_alike_and_optimised() {
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let user = admin(&ctx).await;
        assert!(has_gps(&camera()), "the fixture has a position");
        for owner in OWNERS {
            let volume = use_owned_volume(&ctx);
            let folder = owner.file.folder;
            let id = create(app, &user, owner).await;
            let address = upload(app, &user, owner, id).await;
            let column = owner.file.column;

            // ADR 0015 §6: 32 hex digits and the lower-cased extension, so
            // the upload's `.JPG` is compared case by case.
            let name = name_in(&address);
            assert!(is_entity_image_name(name), "{column}: {name}");
            let extension = name.rsplit_once('.').map(|(_, extension)| extension);
            assert_eq!(extension, Some("jpg"), "{column}: {name}");
            // The legacy stored value, and the legacy URL rule's address.
            let value = stored_value(folder, name);
            let values = stored(&ctx, owner, id).await;
            assert_eq!(values.last(), Some(&value), "{column}");
            let expected = entity_image_url(folder, &value).expect("an address");
            assert_eq!(address, expected, "{column}");
            let path = stored_image_path(folder, name);
            assert_eq!(address, format!("/storage/{path}"), "{column}");
            // The record route answers the same address.
            let record = format!("{}/{id}", owner.list);
            let read = call(&server, &ctx, Method::GET, &record, Some(&user)).await;
            assert_eq!(read.status_code(), StatusCode::OK, "{record}");
            assert_eq!(address_in(&read.json::<Value>()[column], owner), address);

            // ADR 0015 §7: the optimiser's file, without the position.
            let on_disk = fs::read(volume.settings().root.join(&path)).expect("stored");
            assert!(!has_gps(&on_disk), "{column}: the stored file has none");
            assert_ne!(on_disk, camera(), "{column}: re-encoded");
        }
    })
    .await;
}

#[tokio::test]
async fn files_stay_through_replace_clear_delete_and_restore_and_the_purge_removes_the_unnamed() {
    // SHR-15, ADR 0011 §6: a replaced or cleared image stays while a revision
    // shows it, and the purge removes every file of the record that nothing
    // else names; another record's row keeps its file.
    with_server(|server, ctx| async move {
        let app = (&server, &ctx);
        let user = admin(&ctx).await;
        for owner in OWNERS {
            let volume = use_owned_volume(&ctx);
            let folder = owner.file.folder;
            let column = owner.file.column;
            let other = create(app, &user, owner).await;
            let before = on_volume(&volume);
            let id = create(app, &user, owner).await;

            let first = upload(app, &user, owner, id).await;
            let second = upload(app, &user, owner, id).await;
            assert_ne!(first, second, "{column}: a new name");
            let (first, second) = (name_in(&first).to_owned(), name_in(&second).to_owned());
            let file_of = |name: &str| PathBuf::from(stored_image_path(folder, name));
            let last = stored(&ctx, owner, id).await;
            let replaced_by = stored_value(folder, &second);
            assert_eq!(last.last(), Some(&replaced_by), "{column}: replaced");
            clear(app, &user, owner, id).await;
            let all = on_volume(&volume);
            for name in [&first, &second] {
                assert!(all.contains(&file_of(name)), "{column}: {name} {all:?}");
            }

            // Another record names the first file.
            let first_value = stored_value(folder, &first);
            name_file(&ctx, owner, other, &first_value).await;
            for name in ["delete", "restore", "delete"] {
                step(app, &user, owner, name, id).await;
                assert_eq!(
                    on_volume(&volume),
                    all,
                    "{column}: a {name} removes no file"
                );
            }
            step(app, &user, owner, "purge", id).await;
            let mut left = before;
            left.insert(file_of(&first));
            assert_eq!(on_volume(&volume), left, "{column}");
            assert_eq!(stored(&ctx, owner, other).await, [first_value], "{column}");
        }
    })
    .await;
}
