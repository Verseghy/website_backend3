//! The `Banners` fixture of public-api.md §17.1, which `GET /api/v1/banners`
//! (§6.12, §7.15) reads:
//!
//! | Row | Position | Answer |
//! |---|---|---|
//! | [`FOUNDATION`] | 0 | listed |
//! | [`HIDDEN`] | 1 | hidden by an editor |
//! | [`LIBRARY`] | 2 | listed |
//! | [`TRASHED`] | 3 | in the trash |
//! | [`SPORTS`] | 4 | listed |
//!
//! **Each hidden row differs in what hides it alone**: [`HIDDEN`] has every
//! value that a listed one may have but the flag, and [`TRASHED`] has the
//! flag. Both are at a place between the listed ones, so an answer that let
//! one in would show it there.
//!
//! **The ids** are in an order of their own, and so are the alternative
//! texts, so that a list by either, in either direction, differs from the one
//! of §7.15, which is [`LISTED`]. The gap that [`TRASHED`] leaves in the live
//! positions is one that no write of the admin makes (ADR 0082): the answer
//! must not depend on dense positions.
//!
//! **The images** show the URL of §2.3: the path of [`LIBRARY`]'s has spaces,
//! accents, parentheses and an extension in upper case, and each fixture
//! states the encoded path beside the stored one, written by hand, so that a
//! test does not compare the encoder with itself. No such file is on a volume:
//! the answer does not ask for one.
//!
//! The rules of `super` hold: the rows are written through the model on the
//! fixtures' transaction, with explicit ids, and every live row has its
//! soft-deleted twin with the same values, the hidden one too. [`TRASHED`] is
//! in the trash itself and has none. Every partner is invented (public-api.md
//! §16.2).

use backend3::models::banners;
use sea_orm::{ActiveModelTrait, ActiveValue::Set};

use super::{FixtureWriter, LoadFuture, twin_deleted_at};

/// A banner that the fixture writes, with what the answer must send of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixtureBanner {
    /// The banner's id.
    pub id: i64,
    /// The stored path of its image, and the same path as the URL holds it,
    /// each segment percent-encoded.
    pub image: (&'static str, &'static str),
    /// Its alternative text.
    pub alt: &'static str,
    /// Its link.
    pub link: &'static str,
    /// Its height; `None` is stored as NULL.
    pub height: Option<i32>,
    /// Its position, which no answer holds.
    pub position: i32,
    /// Whether the editors show it, which no answer holds.
    pub visible: bool,
}

/// Listed first although its id is the highest of the listed ones.
pub const FOUNDATION: FixtureBanner = FixtureBanner {
    id: 33,
    image: (
        "uploads/partnerek/alapitvany.png",
        "uploads/partnerek/alapitvany.png",
    ),
    alt: "Minta Alapítvány",
    link: "/pages/minta-alapitvany",
    height: Some(80),
    position: 0,
    visible: true,
};

/// Hidden by an editor.
pub const HIDDEN: FixtureBanner = FixtureBanner {
    id: 34,
    image: (
        "uploads/partnerek/regi-tamogato.png",
        "uploads/partnerek/regi-tamogato.png",
    ),
    alt: "Egykori Támogató Kft.",
    link: "https://tamogato.example.org/",
    height: Some(60),
    position: 1,
    visible: false,
};

/// Links another site and has the image's natural height; its image needs
/// the encoding of §2.3.
pub const LIBRARY: FixtureBanner = FixtureBanner {
    id: 31,
    image: (
        "uploads/partnerek/Próba Könyvtár (új).PNG",
        "uploads/partnerek/Pr%C3%B3ba%20K%C3%B6nyvt%C3%A1r%20%28%C3%BAj%29.PNG",
    ),
    alt: "Próba Könyvtár & Olvasóterem",
    link: "https://konyvtar.example.org/nyitvatartas?nyelv=hu&oldal=1#ma",
    height: None,
    position: 2,
    visible: true,
};

/// In the trash; without that it would be listed.
pub const TRASHED: FixtureBanner = FixtureBanner {
    id: 35,
    image: ("uploads/partnerek/teves.jpg", "uploads/partnerek/teves.jpg"),
    alt: "Tévesen felvett partner",
    link: "/pages/teves",
    height: None,
    position: 3,
    visible: true,
};

/// Listed last.
pub const SPORTS: FixtureBanner = FixtureBanner {
    id: 32,
    image: ("uploads/sport.webp", "uploads/sport.webp"),
    alt: "Kitalált Sportegyesület",
    link: "/pages/kitalalt-sportegyesulet",
    height: Some(120),
    position: 4,
    visible: true,
};

/// The banners that the fixture shows, in the order of §7.15.
pub const LISTED: [FixtureBanner; 3] = [FOUNDATION, LIBRARY, SPORTS];

/// The row of `banner`, live.
fn row(banner: &FixtureBanner) -> banners::ActiveModel {
    banners::ActiveModel {
        id: Set(banner.id),
        image: Set(banner.image.0.to_owned()),
        alt: Set(banner.alt.to_owned()),
        link: Set(banner.link.to_owned()),
        height: Set(banner.height),
        position: Set(banner.position),
        visible: Set(banner.visible),
        ..Default::default()
    }
}

/// Loads `Banners`: the four live rows with their twins, and [`TRASHED`].
///
/// - `writer`: the fixtures' writer.
pub fn load<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        // Not in the order of the answer, so that the order of the rows in
        // the table does not give it.
        for banner in [SPORTS, HIDDEN, LIBRARY, FOUNDATION] {
            row(&banner).insert(writer.db()).await?;
            writer.twin("banners", banner.id).await?;
        }
        let trashed = banners::ActiveModel {
            deleted_at: Set(Some(twin_deleted_at().fixed_offset())),
            ..row(&TRASHED)
        };
        trashed.insert(writer.db()).await?;
        Ok(())
    })
}
