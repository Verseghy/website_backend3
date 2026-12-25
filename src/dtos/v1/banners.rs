//! The home page's partner banners in the public read API (public-api.md
//! §6.12, §7.15; ADR 0019 §5; parity NEW-02).
//!
//! [`Banner`] is one banner, the item of the array that `GET /api/v1/banners`
//! answers. The members are the allow-list of ADR 0005: the five fields of
//! §6.12, and nothing else of the stored row. The position and the visible
//! flag are not among them, because they decide the order and which banners
//! are listed (`crate::domain::public_banners`), and neither is an audit
//! column.
//!
//! The image goes out as an absolute URL (§2.3), while the admin API sends
//! the stored path and a root-relative address (`crate::dtos::admin::banners`).
//!
//! The doc comments of the type and its fields are published as the schema's
//! descriptions, for API users (docs/design/openapi-spike.md §3, rule 5);
//! notes for the Rust reader are `//` comments.

use serde::Serialize;
use utoipa::ToSchema;

use crate::domain::public_banners::PublicBanner;

/// One partner banner of the home page: an image that links to the partner.
// Fields in the order of public-api.md §6.12, which serde writes them in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Banner {
    /// The banner's id.
    // The range of every id (public-api.md §2.5, openapi-spike.md §3 rule 4).
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub id: i64,
    /// The absolute URL of the image, percent-encoded.
    pub image: String,
    /// The alternative text of the image, plain text, never empty.
    pub alt: String,
    /// Where the banner leads: a path of the site that starts with one `/`,
    /// or an absolute `http://` or `https://` address.
    pub link: String,
    /// The height to show the image at, in CSS pixels, or `null` for the
    /// image's natural height.
    // The bounds of the `banners_height_in_range` CHECK, which the tests hold
    // to `domain::banners`.
    #[schema(required = true, minimum = 1, maximum = 1000)]
    pub height: Option<i32>,
}

impl From<PublicBanner> for Banner {
    /// The wire form of a listed banner.
    ///
    /// - `banner`: the banner.
    fn from(banner: PublicBanner) -> Self {
        Self {
            id: banner.id,
            image: banner.image,
            alt: banner.alt,
            link: banner.link,
            height: banner.height,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;
    use utoipa::PartialSchema;

    use super::*;
    use crate::domain::banners::{HEIGHT_MAX, HEIGHT_MIN};

    #[test]
    fn a_banner_serializes_with_the_five_fields_of_section_6_12_in_their_order() {
        let banner = Banner::from(PublicBanner {
            id: 2,
            image: "https://media.example.org/storage/uploads/partnerek/log%C3%B3.png".to_owned(),
            alt: "Próba Alapítvány".to_owned(),
            link: "/pages/proba-alapitvany".to_owned(),
            height: Some(80),
        });
        // The exact bytes: UTF-8 as it is (public-api.md §2.1).
        assert_eq!(
            serde_json::to_string(&banner).expect("serializes"),
            concat!(
                r#"{"id":2,"#,
                r#""image":"https://media.example.org/storage/uploads/partnerek/log%C3%B3.png","#,
                r#""alt":"Próba Alapítvány","link":"/pages/proba-alapitvany","height":80}"#
            )
        );
        // §2.1: a field without a value is `null`, never left out.
        let natural = Banner {
            height: None,
            ..banner
        };
        let natural = serde_json::to_value(natural).expect("serializes");
        assert_eq!(natural.get("height"), Some(&json!(null)));
    }

    #[test]
    fn the_schema_requires_every_field_and_only_the_height_is_nullable() {
        let schema = serde_json::to_value(Banner::schema()).expect("serializes");
        assert_eq!(
            schema["required"],
            json!(["id", "image", "alt", "link", "height"])
        );
        let properties = &schema["properties"];
        for field in ["image", "alt", "link"] {
            assert_eq!(properties[field]["type"], "string", "{field}");
        }
        let height = &properties["height"];
        assert_eq!(height["type"], json!(["integer", "null"]), "{height}");
        // The bounds that a save and the table's CHECK keep.
        assert_eq!(height["minimum"], HEIGHT_MIN, "{height}");
        assert_eq!(height["maximum"], HEIGHT_MAX, "{height}");
    }

    proptest! {
        #[test]
        fn every_value_goes_out_as_it_is_given(
            id in 1_i64..=9_007_199_254_740_991,
            image in any::<String>(),
            alt in any::<String>(),
            link in any::<String>(),
            height in proptest::option::of(1_i32..=1000),
        ) {
            let banner = Banner::from(PublicBanner {
                id,
                image: image.clone(),
                alt: alt.clone(),
                link: link.clone(),
                height,
            });
            prop_assert_eq!(
                serde_json::to_value(&banner).expect("serializes"),
                json!({ "id": id, "image": image, "alt": alt, "link": link, "height": height })
            );
        }
    }
}
