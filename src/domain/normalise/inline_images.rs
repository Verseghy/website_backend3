//! N4: the pictures that legacy bodies hold as text, in the `data:` address
//! of an `img`, become files (data-migration.md §7.1 and §7.4, ADR 0017 §2,
//! decision 19, parity POS-C05).
//!
//! `CKEditor` 4 pasted a picture as `<img src="data:image/png;base64,…">`,
//! so a few bodies carry whole photographs. content-v1 keeps no such
//! address (editor.md §3.6): the media server serves pictures, and a body
//! only names them. This step reads each picture out of its address, gives
//! it a path below the storage root and points the `img` there. N5b, which
//! runs later in the same pass, then places the image like any other.
//!
//! **Only a plan.** `src/domain/` touches no file (ADR 0008), so the step
//! returns the files beside the body ([`InlineImage`], in
//! `Normalised::inline_images`): the path, the bytes exactly as the address
//! held them (the upload optimiser never runs on them, ADR 0015 §7), their
//! SHA-256 and the size of the picture. The import writes them
//! (`tasks::import_mysql::inline_images`).
//!
//! **Only for the import.** Whoever calls the normaliser says what to do with
//! such an image ([`InlineImages`]). The import and the history's display
//! copy of a legacy body name the record's folder. `content_normalize` runs
//! over bodies that backend3 stored, which hold no `data:` image, because
//! every write goes through the sanitiser. If it meets one all the same, in a
//! row that something else wrote, the body is refused with
//! [`InlineImageProblem::NotImported`]: its bytes stay as they are, and the
//! picture is neither lost nor written by a task that has no business with
//! the media volume.
//!
//! **Which images.** Every HTML `img` whose `src` a browser reads as a
//! `data:` address of an `image/…` type and that stands in markup that N7
//! keeps. One inside an element that the sanitiser removes with its content
//! (a `template`, an `object`, an `svg`) shows a reader nothing or goes
//! whole, so N7 lists it for review, and no file is written for it. An
//! address without a type or of another one, such as
//! `application/octet-stream`, gets no file either, and N7 lists the removal
//! of the image for review too. A browser shows a raster picture in such an
//! address all the same, because it goes by the content, so whoever accepts
//! that removal looks at the post first (data-migration.md §7.4, N4).
//!
//! **How the address is read** (`Address`): as a browser reads it, by the
//! URL standard and the `data:` URL processor of the Fetch standard. White
//! space and control characters around the address go, and so do the tabs and
//! line breaks inside it; the scheme, the type and `base64` match in any
//! case; a `#` ends the address; the type's parameters mean nothing; the data
//! is percent-decoded first; and base64 is the "forgiving" kind, which
//! ignores ASCII white space and does without its padding. An address without
//! `;base64` holds its bytes percent-encoded.
//!
//! **What is refused** ([`InlineImageProblem`]): a type other than JPEG,
//! PNG, GIF and WebP (an SVG above all, which can carry a script and which
//! the media server would serve from the site's own origin), data that cannot
//! be decoded, a picture over the bounds below, and one that is not of the
//! type its address names, cut short or malformed. A browser would show some
//! of these, a PNG under `image/jpg` for one; the import leaves the choice to
//! a person. The whole body is refused then, so the import stops
//! on its row (data-migration.md §4.2, §7.1: "any other type stops the
//! run"). The message names the image by its place in the body and by its
//! type, and never shows the data.
//!
//! **The 1×1 rule.** An image of at most 1×1 px is an artefact of a copied
//! page (a tracking pixel) and shows nothing, so it goes
//! ([`Rule::InlinePixelRemoved`]), and with it what it leaves empty, by the
//! same clean-up that follows a moved image in N5b
//! (`image_layout::remove_emptied`): the paragraph, the inline elements
//! around it, and a heading, `div` or caption that held nothing else. The
//! size comes from the header that the upload code reads too
//! ([`inspect`]); no picture is decoded. A browser gives such an image a box
//! in the line all the same, one pixel wide or as wide as its attributes say, so
//! two words on either side of it are two, and a space takes its place
//! (research: DECISIONS R96 (D455)). This step writes none: N5b may still split
//! the line there. It returns the texts that stood behind the images, and
//! `kinds::part_words` looks at them later in the pass (`kinds.rs`, "What goes
//! from between two words").
//!
//! **Bounds.** A crafted body must not use up the memory of the import's
//! pod. The decoded pictures of a body are never larger than its text, which
//! is in memory already; on top of that a picture may hold at most
//! [`MAX_IMAGE_BYTES`], those of one body together [`MAX_BODY_BYTES`], and
//! its header may declare at most the 50 megapixels of an upload
//! ([`PixelBudget::DEFAULT`]). The decoder stops at the bound, so an
//! oversized picture is never held whole.
//!
//! **The numbers.** `inline-<n>` counts the pictures that are written, from
//! 1, in document order over the whole run, so a 1×1 image takes no number
//! and the same body always gives the same paths and bytes. The step rewrites
//! every address in the first pass, so a later pass finds none.
//!
//! **Cost.** One walk finds the images, each walks its ancestors once, each
//! address is read once, and for 1×1 images one more walk finds the texts behind
//! them and one removes what they leave empty.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;

use base64::{
    Engine as _, alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use ego_tree::NodeId;
use percent_encoding::percent_decode;
use scraper::Html;
use sha2::{Digest as _, Sha256};

use super::dom;
use super::image_layout::{remove_emptied, stands_in_kept_markup};
use super::kinds::{self, Seen};
use super::report::{NormaliseReport, Rule};
use crate::domain::image_optimise::{Dimensions, ImageError, ImageFormat, PixelBudget, inspect};
use crate::domain::media_paths::UPLOADS;
use crate::domain::rich_text::integrity::ContentEntity;
use crate::domain::storage_rules::STORAGE_PREFIX;

/// The most bytes that one inline picture may hold: 16 MiB, several times
/// what a phone's photograph takes. The pictures of the harvested bodies
/// hold some hundreds of kilobytes (data-migration.md §7.1, N4), so only a
/// crafted or damaged body reaches it.
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// The most bytes that the inline pictures of one body may hold together:
/// 32 MiB, for the same reason.
pub const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

/// How many characters of a refused type a message shows at most: more than
/// `image/svg+xml` or `image/vnd.microsoft.icon` need, and too few to hold a
/// picture's data.
const MAX_SHOWN_TYPE: usize = 40;

/// The base64 decoder of the WHATWG "forgiving-base64 decode", once the
/// white space and the padding are gone ([`forgiving_base64`]): the standard
/// alphabet, and the bits left over after the last whole byte are ignored.
const FORGIVING: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone),
);

/// What N4 does with the inline `data:` images of a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InlineImages {
    /// A body that holds one is refused
    /// ([`InlineImageProblem::NotImported`]): the choice for a body that
    /// backend3 stored, which can hold none.
    Refused,
    /// Each one becomes a file planned in this folder: the choice for a
    /// legacy body.
    PlannedIn(InlineImageFolder),
}

/// The folder of one record's inline pictures below the storage root:
/// `uploads/posts/<id>` or `uploads/pages/<id>` (data-migration.md §7.1, N4).
///
/// The maintainer confirmed the folder for pages (research: DECISIONS R9
/// (D53); data-migration.md §13 item 3). The import writes no page yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InlineImageFolder {
    /// The record's table, which names the folder's parent.
    entity: ContentEntity,
    /// The record's id.
    id: i64,
}

impl InlineImageFolder {
    /// The folder of the record `id` of `entity`.
    ///
    /// - `entity`: the table of the body.
    /// - `id`: the record's id, which the import keeps (data-migration.md
    ///   §5.1), so a legacy post and its imported row have one folder.
    #[must_use]
    pub const fn new(entity: ContentEntity, id: i64) -> Self {
        Self { entity, id }
    }

    /// The address that the body names the file `path` by, root-relative:
    /// `/storage/` and the path.
    ///
    /// - `path`: a file's path below the storage root.
    fn address(path: &str) -> String {
        format!("{STORAGE_PREFIX}/{path}")
    }

    /// The path of the `number`th picture of the body.
    ///
    /// - `number`: its place among the written pictures, from 1.
    /// - `format`: its format, which gives the extension.
    fn file(self, number: usize, format: ImageFormat) -> String {
        format!("{self}/inline-{number}.{}", extension(format))
    }
}

impl fmt::Display for InlineImageFolder {
    /// The folder's path below the storage root, such as
    /// `uploads/posts/91`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{UPLOADS}/{}/{}", self.entity.as_str(), self.id)
    }
}

/// A picture that N4 took out of a body: the file to write for it.
#[derive(Clone, PartialEq, Eq)]
pub struct InlineImage {
    /// The file's path below the storage root, such as
    /// `uploads/posts/91/inline-1.jpg`; the body names it as
    /// `/storage/<path>`.
    pub path: String,
    /// The file's content: the bytes that the address held, unchanged.
    pub bytes: Vec<u8>,
    /// The SHA-256 of `bytes`, which V7 compares the written file with
    /// (data-migration.md §10).
    pub sha256: [u8; 32],
    /// The picture's size, from its header.
    pub dimensions: Dimensions,
}

impl fmt::Debug for InlineImage {
    /// Everything but the bytes, of which only the number is shown: a failed
    /// assertion or a log line must not print a picture.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InlineImage")
            .field("path", &self.path)
            .field("bytes", &self.bytes.len())
            .field("sha256", &format_args!("{:02x?}", self.sha256))
            .field("dimensions", &self.dimensions)
            .finish()
    }
}

/// An inline `data:` image that the normaliser cannot turn into a file, so
/// that the whole body is refused. The text names the image and what is wrong
/// with it, never its data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("image {position} of the body holds its picture in a `data:` address, {problem}")]
pub struct InlineImageError {
    /// The image's place among all `img` elements of the body, from 1, in
    /// document order.
    pub position: usize,
    /// What is wrong with it.
    pub problem: InlineImageProblem,
}

/// Why an inline `data:` image is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InlineImageProblem {
    /// The caller plans no files ([`InlineImages::Refused`]).
    #[error(
        "which only the import of the legacy bodies turns into a file (data-migration.md §7.1, \
         N4); upload the picture and put the stored one in its place"
    )]
    NotImported,
    /// The address has no comma, so it holds no data.
    #[error("which has no data: a comma ends the type, and there is none")]
    NoData,
    /// The type is none of the four that the import writes.
    #[error(
        "of the type {}, and only image/jpeg, image/png, image/gif and image/webp are imported",
        .media_type.as_deref().unwrap_or("(unreadable)")
    )]
    Type {
        /// The type in lower case, or `None` when it is longer than a type
        /// or holds a character that no type has, so that nothing of the
        /// data is shown by mistake.
        media_type: Option<String>,
    },
    /// The base64 text holds a character that base64 has not, or its length
    /// fits no number of bytes.
    #[error("whose base64 text cannot be decoded")]
    Base64,
    /// The picture is over [`MAX_IMAGE_BYTES`].
    #[error("which is larger than {limit} bytes, the most that one picture may hold")]
    TooLarge {
        /// The limit.
        limit: usize,
    },
    /// The pictures of the body are together over [`MAX_BODY_BYTES`].
    #[error(
        "which takes the pictures of the body over {limit} bytes, the most that they may hold \
         together"
    )]
    BodyTooLarge {
        /// The limit.
        limit: usize,
    },
    /// The data is not of the type that the address names.
    #[error("which names the type {declared} and holds {}", held(*.found))]
    Mismatch {
        /// The format that the type names.
        declared: ImageFormat,
        /// The format of the data, `None` when it is none of the four.
        found: Option<ImageFormat>,
    },
    /// The header of the picture is cut short or malformed, or declares more
    /// pixels than an upload may have.
    #[error("whose picture is refused: {0}")]
    Picture(ImageError),
}

/// What an address holds that names another format, for the message of
/// [`InlineImageProblem::Mismatch`].
///
/// - `found`: the format of the data.
fn held(found: Option<ImageFormat>) -> String {
    found.map_or_else(
        || "no JPEG, PNG, GIF or WebP image".to_owned(),
        |format| format!("a {format} image"),
    )
}

/// The file extension of a format, as data-migration.md §7.1 names it.
///
/// - `format`: the format that the address names and the data has.
const fn extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Png => "png",
        ImageFormat::Gif => "gif",
        ImageFormat::WebP => "webp",
    }
}

/// The format that a media type names, `None` for a type that is not
/// imported. `image/jpg`, which is no registered type, is none either.
///
/// - `media_type`: a type in lower case, without parameters.
fn format_of(media_type: &str) -> Option<ImageFormat> {
    match media_type {
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/png" => Some(ImageFormat::Png),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::WebP),
        _ => None,
    }
}

/// N4 over one run of the normaliser: what to do with the images and, over
/// all of its passes, what was planned for them.
#[derive(Debug)]
pub(super) struct Extraction {
    /// What the caller asked for.
    images: InlineImages,
    /// The files planned so far, in document order.
    planned: Vec<InlineImage>,
    /// How many bytes they hold together.
    bytes: usize,
}

impl Extraction {
    /// The start of a run.
    ///
    /// - `images`: what to do with the images.
    pub(super) const fn new(images: InlineImages) -> Self {
        Self {
            images,
            planned: Vec::new(),
            bytes: 0,
        }
    }

    /// The files that the run planned, in the order of their numbers.
    pub(super) fn into_planned(self) -> Vec<InlineImage> {
        self.planned
    }

    /// Applies N4 to every inline image of `html` (see the module
    /// documentation).
    ///
    /// Returns the texts that stood right behind a 1×1 image on their line, with
    /// what a reader saw there, for [`kinds::part_words`].
    ///
    /// - `html`: a parsed body, after N3.
    /// - `report`: the report of the current run.
    ///
    /// # Errors
    ///
    /// The first image, in document order, that cannot become a file. The
    /// body is refused then, so what the step had changed is dropped with it.
    pub(super) fn extract(
        &mut self,
        html: &mut Html,
        report: &mut NormaliseReport,
    ) -> Result<HashMap<NodeId, Seen>, InlineImageError> {
        // The 1×1 images and the elements around them, for one removal and one
        // clean-up at the end.
        let (mut pixels, mut left) = (HashSet::new(), HashSet::new());
        for (index, id) in dom::elements_named(html, "img").into_iter().enumerate() {
            let picture = {
                let node = dom::node(html, id);
                let src = node
                    .value()
                    .as_element()
                    .and_then(|image| image.attr("src"));
                let Some(address) = src.and_then(Address::read) else {
                    continue;
                };
                if !stands_in_kept_markup(node) {
                    continue;
                }
                self.picture(&address).map_err(|problem| InlineImageError {
                    position: index + 1,
                    problem,
                })?
            };
            match picture {
                Picture::Pixel => {
                    left.extend(ancestors_below_root(html, id));
                    pixels.insert(id);
                    report.record(Rule::InlinePixelRemoved);
                }
                Picture::File(image) => {
                    let address = InlineImageFolder::address(&image.path);
                    dom::edit_element(html, id, |element| {
                        dom::set_attribute(element, "src", &address);
                    });
                    self.bytes += image.bytes.len();
                    self.planned.push(image);
                    report.record(Rule::InlineImageExtracted);
                }
            }
        }
        let texts = kinds::texts_behind(html, &pixels);
        for id in pixels {
            dom::detach(html, id);
        }
        remove_emptied(html, &left);
        Ok(texts)
    }

    /// The picture that `address` holds.
    ///
    /// - `address`: the address of an inline image.
    ///
    /// # Errors
    ///
    /// Why it cannot become a file.
    fn picture(&self, address: &Address<'_>) -> Result<Picture, InlineImageProblem> {
        let InlineImages::PlannedIn(folder) = self.images else {
            return Err(InlineImageProblem::NotImported);
        };
        let declared = format_of(&address.media_type).ok_or_else(|| InlineImageProblem::Type {
            media_type: shown_type(&address.media_type),
        })?;
        let bytes = address.decode(MAX_IMAGE_BYTES)?;
        let header = match inspect(&bytes, PixelBudget::DEFAULT) {
            Ok(header) if header.format == declared => header,
            Ok(header) => {
                return Err(InlineImageProblem::Mismatch {
                    declared,
                    found: Some(header.format),
                });
            }
            Err(ImageError::UnrecognisedFormat) => {
                return Err(InlineImageProblem::Mismatch {
                    declared,
                    found: None,
                });
            }
            Err(error) => return Err(InlineImageProblem::Picture(error)),
        };
        let dimensions = header.dimensions;
        if dimensions.width() <= 1 && dimensions.height() <= 1 {
            return Ok(Picture::Pixel);
        }
        if self.bytes + bytes.len() > MAX_BODY_BYTES {
            return Err(InlineImageProblem::BodyTooLarge {
                limit: MAX_BODY_BYTES,
            });
        }
        Ok(Picture::File(InlineImage {
            path: folder.file(self.planned.len() + 1, declared),
            sha256: Sha256::digest(&bytes).into(),
            bytes,
            dimensions,
        }))
    }
}

/// What an inline image turned out to be.
enum Picture {
    /// At most 1×1 px: the `img` goes.
    Pixel,
    /// A picture to write.
    File(InlineImage),
}

/// The elements around the node `id`, without the body's root.
///
/// - `html`: a parsed body.
/// - `id`: a node of it.
fn ancestors_below_root(html: &Html, id: NodeId) -> Vec<NodeId> {
    let root = dom::content(html);
    dom::ancestors(dom::node(html, id))
        .map(|ancestor| ancestor.id())
        .take_while(|ancestor| *ancestor != root)
        .collect()
}

/// A media type as a message may show it: `None` when it is longer than
/// [`MAX_SHOWN_TYPE`] or holds anything but ASCII letters, digits and the
/// signs that registered types have (`+`, `-`, `.`, `_` and the `/`).
///
/// - `media_type`: the type in lower case.
fn shown_type(media_type: &str) -> Option<String> {
    let plain = media_type
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"+-._/".contains(&byte));
    (plain && media_type.len() <= MAX_SHOWN_TYPE).then(|| media_type.to_owned())
}

/// The `data:` address of an image, read as a browser reads it (see "How the
/// address is read" in the module documentation).
#[derive(Debug, PartialEq, Eq)]
struct Address<'a> {
    /// The type without its parameters, in lower case; it starts with
    /// `image/`.
    media_type: String,
    /// Whether the data is base64.
    base64: bool,
    /// What follows the first comma, still percent-encoded, or `None` for an
    /// address without a comma.
    data: Option<Cow<'a, [u8]>>,
}

impl<'a> Address<'a> {
    /// Reads `src`, or returns `None` when it is no `data:` address or one of
    /// a type that does not start with `image/`.
    ///
    /// - `src`: an `src` attribute's value, with character references decoded.
    fn read(src: &'a str) -> Option<Self> {
        // The URL parser strips C0 control characters and spaces around the
        // address, and drops every tab and line break inside it.
        let src = src.trim_matches(|c: char| c <= ' ');
        let after_scheme = after_data_scheme(src)?;
        // A fragment is no part of the resource that the address names.
        let resource = after_scheme
            .split_once('#')
            .map_or(after_scheme, |(resource, _)| resource);
        let (header, data) = match resource.split_once(',') {
            Some((header, data)) => (header, Some(without_line_breaks(data))),
            None => (resource, None),
        };
        let header: String = header.chars().filter(|c| !is_dropped(*c)).collect();
        let (media_type, base64) = without_base64_marker(header.trim_ascii());
        let media_type = media_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim_ascii()
            .to_ascii_lowercase();
        media_type.starts_with("image/").then_some(Self {
            media_type,
            base64,
            data,
        })
    }

    /// The bytes that the address holds.
    ///
    /// - `limit`: the most bytes to decode.
    ///
    /// # Errors
    ///
    /// [`InlineImageProblem::NoData`] for an address without a comma,
    /// [`InlineImageProblem::Base64`] for text that is no base64, and
    /// [`InlineImageProblem::TooLarge`] for more than `limit` bytes; the
    /// decoding stops there, whatever the length of the address.
    fn decode(&self, limit: usize) -> Result<Vec<u8>, InlineImageProblem> {
        let data = self.data.as_deref().ok_or(InlineImageProblem::NoData)?;
        let too_large = InlineImageProblem::TooLarge { limit };
        let decoded = percent_decode(data);
        if !self.base64 {
            return at_most(decoded, limit).ok_or(too_large);
        }
        // Four characters of base64 for every three bytes, and the padding.
        let text_limit = limit.div_ceil(3) * 4;
        let text = at_most(
            decoded.filter(|byte| !byte.is_ascii_whitespace()),
            text_limit,
        )
        .ok_or_else(|| too_large.clone())?;
        let bytes = forgiving_base64(text).ok_or(InlineImageProblem::Base64)?;
        if bytes.len() > limit {
            return Err(too_large);
        }
        Ok(bytes)
    }
}

/// Whether the URL parser drops `c` wherever it stands in an address: an
/// ASCII tab or line break.
///
/// - `c`: a character of the address.
const fn is_dropped(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r')
}

/// What follows the scheme `data:` in `src`, in any case and with the tabs
/// and line breaks that a browser drops, or `None` for another address.
///
/// - `src`: an address without white space around it.
fn after_data_scheme(src: &str) -> Option<&str> {
    let mut rest = src.chars();
    for expected in "data:".chars() {
        let found = rest.by_ref().find(|c| !is_dropped(*c))?;
        if !found.eq_ignore_ascii_case(&expected) {
            return None;
        }
    }
    Some(rest.as_str())
}

/// `data` without the tabs and line breaks that a browser drops, before the
/// percent-decoding, so that `%4` and `1` on two lines are one `A`.
///
/// - `data`: the part of an address after its first comma.
fn without_line_breaks(data: &str) -> Cow<'_, [u8]> {
    if data.contains(is_dropped) {
        Cow::Owned(
            data.bytes()
                .filter(|byte| !is_dropped(char::from(*byte)))
                .collect(),
        )
    } else {
        Cow::Borrowed(data.as_bytes())
    }
}

/// The header of a `data:` address without the marker of base64 at its end,
/// a `;`, any spaces and `base64` in any case, and whether it had one.
///
/// - `header`: what stands between the scheme and the first comma, without
///   white space around it.
fn without_base64_marker(header: &str) -> (&str, bool) {
    const MARKER: &str = "base64";
    header
        .len()
        .checked_sub(MARKER.len())
        .and_then(|at| header.split_at_checked(at))
        .filter(|(_, marker)| marker.eq_ignore_ascii_case(MARKER))
        .and_then(|(before, _)| before.trim_end_matches(' ').strip_suffix(';'))
        .map_or((header, false), |before| (before, true))
}

/// The first `limit` bytes of `bytes`, or `None` when there are more.
///
/// - `bytes`: a decoder's output.
/// - `limit`: the most bytes to hold.
fn at_most(bytes: impl Iterator<Item = u8>, limit: usize) -> Option<Vec<u8>> {
    let mut held = Vec::new();
    for byte in bytes {
        if held.len() == limit {
            return None;
        }
        held.push(byte);
    }
    Some(held)
}

/// The WHATWG "forgiving-base64 decode" of `text`, or `None` when it is no
/// base64: up to two `=` that fill up the last group of four go, and a rest
/// of one character stands for no byte.
///
/// - `text`: the text without ASCII white space.
fn forgiving_base64(mut text: Vec<u8>) -> Option<Vec<u8>> {
    if text.len().is_multiple_of(4) {
        for _ in 0..2 {
            if text.last() == Some(&b'=') {
                text.pop();
            }
        }
    }
    if text.len() % 4 == 1 {
        return None;
    }
    FORGIVING.decode(&text).ok()
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
    use proptest::prelude::*;

    use super::*;
    use crate::domain::normalise::tests::SANITIZER;
    use crate::domain::normalise::{NormaliseError, Normalised, normalise_with_images};
    use crate::domain::rich_text::search_text::html_to_search_text;
    use crate::domain::rich_text::walks::visits;

    /// Post 91's folder.
    const POST: InlineImageFolder = InlineImageFolder::new(ContentEntity::Posts, 91);

    /// The header of a GIF of `width` × `height` px, which is all that N4
    /// reads of a picture.
    fn gif(width: u16, height: u16) -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend(width.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        bytes.extend([0, 0, 0]);
        bytes
    }

    /// The start of a PNG of `width` × `height` px, up to the end of its
    /// header chunk.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 2, 0, 0, 0]);
        // The checksum covers the chunk's type and data.
        let checksum = crc32fast::hash(&bytes[12..]);
        bytes.extend(checksum.to_be_bytes());
        bytes
    }

    /// The image corpus' JPEG and WebP, whose headers are longer.
    const JPEG: &[u8] = include_bytes!("../../../tests/fixtures/images/jpeg/grayscale.jpg");
    const WEBP: &[u8] = include_bytes!("../../../tests/fixtures/images/webp/lossy.webp");

    /// The `data:` address of `bytes` as `CKEditor` wrote it.
    fn address(media_type: &str, bytes: &[u8]) -> String {
        format!("data:{media_type};base64,{}", STANDARD.encode(bytes))
    }

    /// `bytes` with every one of them percent-encoded.
    fn percent(bytes: &[u8]) -> String {
        bytes.iter().fold(String::new(), |mut text, byte| {
            // Writing into a `String` cannot fail.
            let _ = write!(text, "%{byte:02X}");
            text
        })
    }

    /// An `img` with the address of `bytes`.
    fn image(media_type: &str, bytes: &[u8]) -> String {
        format!(r#"<img src="{}" alt="k">"#, address(media_type, bytes))
    }

    /// N4 alone over `body`: the body, the planned files and the report.
    fn n4(body: &str) -> Result<(String, Vec<InlineImage>, NormaliseReport), InlineImageError> {
        let mut html = dom::parse(body);
        let mut report = NormaliseReport::default();
        let mut extraction = Extraction::new(InlineImages::PlannedIn(POST));
        extraction.extract(&mut html, &mut report)?;
        Ok((dom::serialise(&html), extraction.into_planned(), report))
    }

    /// The whole normaliser over the body of post 91.
    fn whole(body: &str) -> Result<Normalised, NormaliseError> {
        normalise_with_images(body, &SANITIZER, InlineImages::PlannedIn(POST))
    }

    /// The bytes of the one picture that `src` holds.
    fn decoded(src: &str) -> Result<Vec<u8>, InlineImageProblem> {
        Address::read(src)
            .expect("the address of an inline image")
            .decode(MAX_IMAGE_BYTES)
    }

    /// Why the body `<p><img src="{src}"></p>` is refused.
    fn refused(src: &str) -> InlineImageProblem {
        let error = n4(&format!(r#"<p><img src="{src}"></p>"#)).expect_err(src);
        assert_eq!(error.position, 1);
        error.problem
    }

    #[test]
    fn each_picture_becomes_a_file_in_document_order() {
        let pictures = [
            ("image/png", png(3, 2), "png", (3, 2)),
            ("image/jpeg", JPEG.to_vec(), "jpg", (67, 41)),
            ("image/gif", gif(2, 1), "gif", (2, 1)),
            ("image/webp", WEBP.to_vec(), "webp", (67, 41)),
        ];
        // `alt`, `style` and the rest stay for N5b.
        let paragraph = |src: &str| {
            format!(r#"<p>a <img src="{src}" alt="k" style="width: 3px" class="left"></p>"#)
        };
        let body: Vec<_> = pictures
            .iter()
            .map(|(media_type, bytes, ..)| paragraph(&address(media_type, bytes)))
            .collect();
        let (out, planned, report) = n4(&body.concat()).expect("four pictures");
        let mut expected = Vec::new();
        assert_eq!(planned.len(), 4);
        for (index, (_, bytes, extension, (width, height))) in pictures.iter().enumerate() {
            let path = format!("uploads/posts/91/inline-{}.{extension}", index + 1);
            assert_eq!(planned[index].path, path);
            assert_eq!(planned[index].bytes, *bytes, "{path}: byte for byte");
            assert_eq!(
                planned[index].sha256,
                <[u8; 32]>::from(Sha256::digest(bytes))
            );
            assert_eq!(
                Some(planned[index].dimensions),
                Dimensions::new(*width, *height),
                "{path}"
            );
            expected.push(paragraph(&format!("/storage/{path}")));
        }
        assert_eq!(out, dom::serialise(&dom::parse(&expected.concat())));
        assert_eq!(
            report.hits().collect::<Vec<_>>(),
            [(Rule::InlineImageExtracted, 4)]
        );
    }

    #[test]
    fn the_folder_names_the_record() {
        assert_eq!(POST.to_string(), "uploads/posts/91");
        let page = InlineImageFolder::new(ContentEntity::Pages, 50);
        assert_eq!(page.to_string(), "uploads/pages/50");
        let out = normalise_with_images(
            &image("image/png", &png(2, 2)),
            &SANITIZER,
            InlineImages::PlannedIn(page),
        )
        .expect("a small picture");
        assert_eq!(out.inline_images[0].path, "uploads/pages/50/inline-1.png");
        assert!(
            out.html
                .contains(r#"src="/storage/uploads/pages/50/inline-1.png""#),
            "{}",
            out.html
        );
    }

    #[test]
    fn n5b_places_an_extracted_image_like_any_other() {
        // `<n>` counts the written pictures only, and an image that was a
        // file already takes no number.
        let body = format!(
            r#"<h2>{}</h2><p><img src="/storage/uploads/a.jpg" alt="a"></p><p>x {}{} y</p>"#,
            image("image/png", &png(4, 2)),
            image("image/gif", &gif(1, 1)),
            image("image/gif", &gif(2, 1)),
        );
        let out = whole(&body).expect("small pictures");
        let paragraph = |src: &str, alt: &str| {
            format!(
                r#"<p><img src="{src}" alt="{alt}" style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>"#
            )
        };
        assert_eq!(
            out.html,
            [
                paragraph("/storage/uploads/posts/91/inline-1.png", "k"),
                paragraph("/storage/uploads/a.jpg", "a"),
                "<p>x</p>".to_owned(),
                paragraph("/storage/uploads/posts/91/inline-2.gif", "k"),
                "<p>y</p>".to_owned(),
            ]
            .concat()
        );
        assert_eq!(out.report.count(Rule::InlineImageExtracted), 2);
        assert_eq!(out.report.count(Rule::InlinePixelRemoved), 1);
        assert!(!out.report.has_unplanned_removals(), "{:?}", out.report);
        // The same body gives the same files, and the output none.
        assert_eq!(whole(&body), Ok(out.clone()));
        let again = whole(&out.html).expect("a settled body");
        assert_eq!(again.html, out.html);
        assert!(!again.report.has_hits());
        assert_eq!(again.inline_images, []);
    }

    #[test]
    fn a_pixel_goes_with_what_it_leaves_empty() {
        let pixel = image("image/gif", &gif(1, 1));
        for (body, expected) in [
            (format!("<p>a</p><p>{pixel}</p>"), "<p>a</p>"),
            (
                format!("<p> <strong>{pixel}</strong>\n</p><p>b</p>"),
                "<p>b</p>",
            ),
            (format!("<p>{pixel}{pixel}</p>"), ""),
            (format!("<h2>{pixel}</h2><p>b</p>"), "<p>b</p>"),
            // What still shows something stays. The space between the two words
            // comes later in the pass (the next test).
            (format!("<p>a{pixel}b</p>"), "<p>ab</p>"),
            (format!("<p>{pixel}<br></p>"), "<p><br></p>"),
            (format!("<p>{pixel}&nbsp;</p>"), "<p>&nbsp;</p>"),
            (format!("<p></p><p>{pixel}</p>"), "<p></p>"),
            (pixel.clone(), ""),
            // A cell and a list item keep their place (N5b's clean-up).
            (
                format!("<ul><li><p>{pixel}</p><ul><li>b</li></ul></li></ul>"),
                "<ul><li><p></p><ul><li>b</li></ul></li></ul>",
            ),
            (
                format!("<table><tbody><tr><td><p>{pixel}</p></td></tr></tbody></table>"),
                "<table><tbody><tr><td></td></tr></tbody></table>",
            ),
        ] {
            let (out, planned, report) = n4(&body).expect(&body);
            assert_eq!(out, expected, "{body}");
            assert!(planned.is_empty(), "{body}");
            assert_eq!(
                report.hits().collect::<Vec<_>>(),
                [(Rule::InlinePixelRemoved, body.matches("data:").count())],
                "{body}"
            );
        }
        // One side of more than 1 px makes it a picture.
        for picture in [gif(1, 2), gif(2, 1)] {
            let (_, planned, _) = n4(&image("image/gif", &picture)).expect("a picture");
            assert_eq!(planned.len(), 1);
        }
    }

    #[test]
    fn a_space_takes_the_place_of_a_pixel_between_two_words() {
        let pixel = image("image/gif", &gif(1, 1));
        let kept = r#"<img src="/storage/uploads/a.jpg" alt="a">"#;
        let paragraph = r#"<p><img src="/storage/uploads/a.jpg" alt="a" style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>"#;
        for (body, expected) in [
            (format!("<p>a{pixel}b</p>"), "<p>a b</p>".to_owned()),
            (format!("<h2>a{pixel}{pixel}b</h2>"), "<h2>a b</h2>".into()),
            // With the link or the mark that it leaves empty, and with a second
            // thing that goes later.
            (
                format!(r#"<p>a<a href="/x">{pixel}</a>b</p>"#),
                "<p>a b</p>".into(),
            ),
            (
                format!("<ul><li>a{pixel}<button></button>b</li></ul>"),
                "<ul><li>a b</li></ul>".into(),
            ),
            // Inside an element that N7 removes, but that N4 looks into.
            (
                format!("<p>a<list>{pixel}</list>b<mi><i>{pixel}</i></mi>c</p>"),
                "<p>a b c</p>".into(),
            ),
            // The paragraph in that element, which goes with the image, parts the
            // words also at a mark: the search text has a gap there.
            (
                format!("<h2>a<list><p>{pixel}</p></list>, b<list>{pixel}</list>.</h2>"),
                "<h2>a , b.</h2>".into(),
            ),
            // Not at a mark, at the start or the end, or beside a gap.
            (
                format!("<p>a{pixel}, ({pixel}b)</p>"),
                "<p>a, (b)</p>".into(),
            ),
            (format!("<p>{pixel}a{pixel}</p>"), "<p>a</p>".into()),
            (format!("<p>a{pixel}<br>b</p>"), "<p>a<br>b</p>".into()),
            (
                format!("<p>a</p>{pixel}<p>b</p>"),
                "<p>a</p><p>b</p>".into(),
            ),
            // N5b splits the line there, so nothing else is needed; where it
            // moves the picture out of the line, the pixel still parts the words.
            (
                format!("<p>a{pixel}{kept}b</p>"),
                format!("<p>a</p>{paragraph}<p>b</p>"),
            ),
            (
                format!("<ul><li>a{pixel}{kept}b</li></ul>"),
                format!("{paragraph}<ul><li>a b</li></ul>"),
            ),
        ] {
            let out = whole(&body).expect("a pixel");
            assert_eq!(out.html, expected, "{body}");
            assert_eq!(out.report.count(Rule::WhiteSpaceCollapsed), 0, "{body}");
            assert_eq!(
                out.report.count(Rule::InlinePixelRemoved),
                body.matches("data:").count(),
                "{body}"
            );
        }
    }

    #[test]
    fn the_address_is_read_as_a_browser_reads_it() {
        let bytes = png(300, 200);
        let base64 = STANDARD.encode(&bytes);
        let (start, end) = base64.split_at(9);
        let escaped = percent(&bytes).to_lowercase();
        for src in [
            format!("data:image/png;base64,{base64}"),
            // Any case, in the scheme, the type and the marker.
            format!("DATA:Image/PNG;BASE64,{base64}"),
            // White space around the address and around the type.
            format!(" \n\u{1}data:image/png;base64,{base64}\r\n "),
            format!("data: image/png ;base64,{base64}"),
            format!("data:image/png;  base64,{base64}"),
            // Tabs and line breaks anywhere.
            format!("da\tta:\nimage/p\r\nng;base\n64,{start}\r\n\t{end}"),
            // Parameters.
            format!("data:image/png;name=k.png;charset=utf-8;base64,{base64}"),
            // Spaces in the data, as they are and percent-encoded.
            format!("data:image/png;base64,{start} {end}"),
            format!("data:image/png;base64,{start}%0A%20{end}"),
            // No padding, and percent-encoded padding and signs.
            format!("data:image/png;base64,{}", STANDARD_NO_PAD.encode(&bytes)),
            format!(
                "data:image/png;base64,{}",
                base64
                    .replace('=', "%3D")
                    .replace('/', "%2f")
                    .replace('+', "%2B")
            ),
            // A percent-encoded `i`, the first character, over three lines.
            format!("data:image/png;base64,%\n6\r\n9{}", &base64[1..]),
            // A fragment.
            format!("data:image/png;base64,{base64}#a,b"),
            // Without base64.
            format!("data:image/png,{escaped}"),
            format!("data:image/png;base64=1,{escaped}"),
        ] {
            assert_eq!(decoded(&src).as_ref(), Ok(&bytes), "{src}");
        }
    }

    #[test]
    fn other_addresses_are_no_inline_images() {
        for src in [
            "",
            "data",
            "data:",
            "data:,x",
            "data:;base64,AAAA",
            "data:text/html,<script>x</script>",
            "data:application/octet-stream;base64,AAAA",
            // The fragment comes first, so the type is empty here.
            "data:#image/png;base64,AAAA",
            "/storage/uploads/data:image/png;base64,AAAA",
            "https://example.org/data:image/png,x",
        ] {
            assert_eq!(Address::read(src), None, "{src}");
            let body = format!(r#"<p><img src="{src}" alt="k"></p>"#);
            let (out, planned, report) = n4(&body).expect(src);
            assert_eq!(out, dom::serialise(&dom::parse(&body)), "{src}");
            assert!(planned.is_empty() && !report.has_hits(), "{src}");
        }
        assert!(n4("<p><img alt=\"k\"></p>").is_ok(), "no address at all");
    }

    #[test]
    fn a_picture_under_a_type_that_is_no_image_is_left_for_n7_s_review() {
        // A browser shows it, so the import may not drop it unseen.
        for media_type in ["application/octet-stream", "text/plain", ""] {
            let picture = image(media_type, &gif(2, 2));
            let out = whole(&format!("<p>a</p><p>{picture}</p>")).expect("a small body");
            assert!(!out.html.contains("<img"), "{media_type}: {}", out.html);
            assert_eq!(out.inline_images, [], "{media_type}");
            let removals: Vec<_> = out
                .report
                .unplanned_removals()
                .map(|(removal, count)| (removal.to_string(), count))
                .collect();
            assert_eq!(
                removals,
                [
                    ("image_src_rejected img[src]".to_owned(), 1),
                    ("image_without_src_removed img".to_owned(), 1),
                ],
                "{media_type}"
            );
        }
    }

    #[test]
    fn an_image_in_markup_that_n7_drops_is_left_for_its_review() {
        let picture = image("image/png", &png(2, 2));
        for body in [
            format!("<template>{picture}</template>"),
            format!("<object>{picture}</object>"),
            format!("<svg><foreignObject>{picture}</foreignObject></svg>"),
            // Not even its type is looked at.
            r#"<object><img src="data:image/svg+xml,x"></object>"#.to_owned(),
        ] {
            let (_, planned, report) = n4(&body).expect(&body);
            assert!(planned.is_empty() && !report.has_hits(), "{body}");
        }
        let out = whole(&format!("<p>a</p><object>{picture}</object>")).expect("a small body");
        assert_eq!(out.html, "<p>a</p>");
        assert!(out.report.has_unplanned_removals());
        assert_eq!(out.inline_images, []);
    }

    #[test]
    fn another_type_refuses_the_body() {
        for (media_type, shown) in [
            ("image/svg+xml", Some("image/svg+xml")),
            ("Image/SVG+XML;charset=utf-8", Some("image/svg+xml")),
            ("image/bmp", Some("image/bmp")),
            ("image/jpg", Some("image/jpg")),
            ("image/", Some("image/")),
            // A type that is no type is not repeated: it may be the data.
            ("image/é", None),
            (
                "image/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                None,
            ),
        ] {
            assert_eq!(
                refused(&address(media_type, b"<svg/>")),
                InlineImageProblem::Type {
                    media_type: shown.map(str::to_owned)
                },
                "{media_type}"
            );
        }
    }

    #[test]
    fn data_that_is_no_picture_of_its_type_refuses_the_body() {
        for (src, problem) in [
            ("data:image/png;base64", InlineImageProblem::NoData),
            // The comma is in the fragment.
            ("data:image/png#,AAAA", InlineImageProblem::NoData),
            ("data:image/png;base64,AAAAA", InlineImageProblem::Base64),
            ("data:image/png;base64,AA*A", InlineImageProblem::Base64),
            ("data:image/png;base64,A===", InlineImageProblem::Base64),
            ("data:image/png;base64,AA=A", InlineImageProblem::Base64),
            // The URL alphabet is another one.
            ("data:image/png;base64,__--", InlineImageProblem::Base64),
            (
                "data:image/png;base64,",
                InlineImageProblem::Mismatch {
                    declared: ImageFormat::Png,
                    found: None,
                },
            ),
            (
                "data:image/gif,<svg xmlns='x'/>",
                InlineImageProblem::Mismatch {
                    declared: ImageFormat::Gif,
                    found: None,
                },
            ),
            (
                &address("image/png", &gif(2, 2)),
                InlineImageProblem::Mismatch {
                    declared: ImageFormat::Png,
                    found: Some(ImageFormat::Gif),
                },
            ),
            // Judged before its size: a 1×1 picture of another type too.
            (
                &address("image/jpeg", &gif(1, 1)),
                InlineImageProblem::Mismatch {
                    declared: ImageFormat::Jpeg,
                    found: Some(ImageFormat::Gif),
                },
            ),
            (
                &address("image/png", &png(2, 2)[..20]),
                InlineImageProblem::Picture(ImageError::Truncated {
                    format: ImageFormat::Png,
                }),
            ),
        ] {
            assert_eq!(refused(src), problem, "{src}");
        }
    }

    #[test]
    fn a_picture_over_a_bound_refuses_the_body() {
        // The pixels, from the header: nothing is decoded.
        let huge = refused(&address("image/png", &png(50_000, 1_001)));
        assert!(
            matches!(
                huge,
                InlineImageProblem::Picture(ImageError::OverPixelBudget { .. })
            ),
            "{huge:?}"
        );
        // The bytes of one picture, in both encodings.
        let bytes = gif(2, 2);
        let limit = bytes.len();
        let escaped = percent(&bytes);
        for src in [
            address("image/gif", &bytes),
            format!("data:image/gif;base64,{}", STANDARD_NO_PAD.encode(&bytes)),
            format!("data:image/gif,{escaped}"),
        ] {
            let read = Address::read(&src).expect("an inline image");
            assert_eq!(read.decode(limit).as_ref(), Ok(&bytes), "{src}");
            for smaller in [limit - 1, 1, 0] {
                assert_eq!(
                    read.decode(smaller),
                    Err(InlineImageProblem::TooLarge { limit: smaller }),
                    "{src}"
                );
            }
        }
        // An image is decoded with the bound of one picture. The bytes stand
        // in the address as they are, so that the test does not encode them.
        let over = format!(
            "data:image/gif,{escaped}{}",
            ";".repeat(MAX_IMAGE_BYTES + 1 - bytes.len())
        );
        let read = Address::read(&over).expect("an inline image");
        assert!(matches!(
            Extraction::new(InlineImages::PlannedIn(POST)).picture(&read),
            Err(InlineImageProblem::TooLarge {
                limit: MAX_IMAGE_BYTES
            })
        ));
        // White space costs nothing: it is not held.
        let spaced = format!(
            "data:image/gif;base64,{}{}",
            " ".repeat(500),
            STANDARD.encode(&bytes)
        );
        assert_eq!(
            Address::read(&spaced)
                .expect("an inline image")
                .decode(limit),
            Ok(bytes)
        );
    }

    #[test]
    fn the_pictures_of_a_body_are_bounded_together() {
        let picture = gif(2, 2);
        let planned = image("image/gif", &picture);
        let pixel = image("image/gif", &gif(1, 1));
        // Three images, of which the pixel is no file, so its bytes do not
        // count.
        let body = format!("<p>{planned}{pixel}{planned}</p>");
        let room_for_two = MAX_BODY_BYTES - 2 * picture.len();
        for (held, result) in [
            (room_for_two, Ok(MAX_BODY_BYTES)),
            (
                room_for_two + 1,
                Err(InlineImageError {
                    position: 3,
                    problem: InlineImageProblem::BodyTooLarge {
                        limit: MAX_BODY_BYTES,
                    },
                }),
            ),
        ] {
            let mut extraction = Extraction::new(InlineImages::PlannedIn(POST));
            extraction.bytes = held;
            let extracted = extraction
                .extract(&mut dom::parse(&body), &mut NormaliseReport::default())
                .map(|_| extraction.bytes);
            assert_eq!(extracted, result, "{held} bytes before the body");
        }
    }

    #[test]
    fn a_refusal_names_the_image_and_never_its_data() {
        let good = image("image/png", &png(2, 2));
        let data = "PHN2ZyBvbmxvYWQ9";
        let body = format!(
            r#"<p>{good}<img src="/storage/uploads/a.jpg"></p><p><img src="data:image/svg+xml;base64,{data}"></p>"#
        );
        let error = whole(&body).expect_err("an SVG");
        assert_eq!(
            error.to_string(),
            "image 3 of the body holds its picture in a `data:` address, of the type \
             image/svg+xml, and only image/jpeg, image/png, image/gif and image/webp are imported"
        );
        for problem in [
            InlineImageProblem::NotImported,
            InlineImageProblem::NoData,
            InlineImageProblem::Type { media_type: None },
            InlineImageProblem::Base64,
            InlineImageProblem::TooLarge { limit: 5 },
            InlineImageProblem::BodyTooLarge { limit: 5 },
            InlineImageProblem::Mismatch {
                declared: ImageFormat::Png,
                found: Some(ImageFormat::Gif),
            },
            InlineImageProblem::Mismatch {
                declared: ImageFormat::Png,
                found: None,
            },
            InlineImageProblem::Picture(ImageError::Truncated {
                format: ImageFormat::Png,
            }),
        ] {
            let text = InlineImageError {
                position: 2,
                problem,
            }
            .to_string();
            assert!(text.starts_with("image 2 of the body holds"), "{text}");
            assert!(!text.contains(data), "{text}");
        }
        // The bytes stay out of a debug print too.
        let planned = whole(&good).expect("a picture").inline_images;
        let shown = format!("{:?}", planned[0]);
        assert!(shown.contains("bytes: 33"), "{shown}");
        assert!(shown.len() < 400, "{shown}");
    }

    #[test]
    fn a_body_over_the_sanitiser_s_limit_only_because_of_its_picture_is_imported() {
        // N4 runs before N7, whose limit is 2 MiB of HTML.
        let mut bytes = gif(20, 10);
        // The trailer of a GIF, over and over: what follows the first one is
        // no part of the picture, and is kept as the address held it.
        bytes.resize(2 * 1024 * 1024, b';');
        let body = format!("<p>a</p><p>{}</p>", image("image/gif", &bytes));
        assert!(body.len() > SANITIZER.policy().max_input_bytes);
        let out = whole(&body).expect("the picture leaves the body");
        assert_eq!(out.inline_images[0].bytes, bytes);
    }

    #[test]
    fn many_inline_images_are_read_in_one_walk_and_one_clean_up() {
        // The visits of the tree that a third hundred of pieces adds are
        // those that the second adds (`cost.rs` says why this is counted and
        // not timed). An element that N7 removes later is looked into for the
        // image that it holds.
        let pixel = image("image/gif", &gif(1, 1));
        let piece = format!(
            "<strong>{pixel}</strong><list>{pixel}</list>{}",
            image("image/gif", &gif(2, 1))
        );
        let [one, two, three] = [100, 200, 300].map(|pieces| {
            let body = format!("<p>{}</p>", piece.repeat(pieces));
            let before = visits();
            let (_, planned, report) = n4(&body).expect("small pictures");
            assert_eq!(planned.len(), pieces);
            assert_eq!(report.count(Rule::InlinePixelRemoved), 2 * pieces);
            visits() - before
        });
        assert!(two - one >= 100, "the walks are counted");
        assert_eq!(three - two, two - one);
    }

    proptest! {
        // Whatever the bytes and wherever a browser ignores white space, the
        // address gives back what was encoded.
        #[test]
        fn every_encoding_of_the_bytes_reads_back(
            bytes in proptest::collection::vec(any::<u8>(), 0..80),
            breaks in proptest::collection::vec((0_usize..200, "[ \t\r\n]{1,3}"), 0..5),
            padded in any::<bool>(),
        ) {
            let mut text = if padded { STANDARD.encode(&bytes) } else { STANDARD_NO_PAD.encode(&bytes) };
            for (at, space) in breaks {
                text.insert_str(at % (text.len() + 1), &space);
            }
            prop_assert_eq!(decoded(&format!("data:image/png;base64,{text}")), Ok(bytes.clone()));
            let escaped = percent(&bytes);
            prop_assert_eq!(decoded(&format!("data:image/png,{escaped}")), Ok(bytes));
        }

        // No address makes the reader panic, and a refusal shows none of it.
        #[test]
        fn any_address_is_read_or_refused(rest in any::<String>(), base64 in any::<bool>()) {
            let marker = if base64 { ";base64" } else { "" };
            for src in [
                rest.clone(),
                format!("data:{rest}"),
                format!("data:image/{rest}"),
                format!("data:image/gif{marker},{rest}"),
            ] {
                if let Some(address) = Address::read(&src) {
                    prop_assert!(address.media_type.starts_with("image/"));
                    let extraction = Extraction::new(InlineImages::PlannedIn(POST));
                    if let Err(problem) = extraction.picture(&address) {
                        let text = problem.to_string();
                        prop_assert!(text.len() < 300, "{}", text);
                        prop_assert!(!text.chars().any(char::is_control), "{:?}", text);
                    }
                }
            }
        }

        // A written picture has the size its header gives, and only one of at
        // most 1×1 px is removed.
        #[test]
        fn only_a_pixel_is_removed(width in 1_u16..4, height in 1_u16..4) {
            let bytes = gif(width, height);
            let (_, planned, report) = n4(&image("image/gif", &bytes)).expect("a small picture");
            let pixel = width == 1 && height == 1;
            prop_assert_eq!(report.count(Rule::InlinePixelRemoved), usize::from(pixel));
            prop_assert_eq!(planned.len(), usize::from(!pixel));
            if let Some(picture) = planned.first() {
                prop_assert_eq!(&picture.bytes, &bytes);
                prop_assert_eq!(picture.dimensions.width(), u32::from(width));
                prop_assert_eq!(picture.dimensions.height(), u32::from(height));
            }
        }

        /// A pixel leaves the words that an image leaves which N7 removes: that
        /// one still stands in the line when the words are parted, and of the
        /// pixel only the text behind it is known.
        #[test]
        fn a_pixel_parts_the_words_that_a_refused_image_parts(
            pieces in prop::collection::vec(
                prop::sample::select(vec![
                    "IMAGE", "IMAGE", "IMAGE", "<list>IMAGE</list>", "<mi><b>IMAGE</b></mi>",
                    "<list><p>IMAGE</p></list>", "a", "bc", "é", "a.", ", b", "(", " ",
                    "<br>", "<b>", "</b>", "<b>", "</b>", "<a href=\"/x\">", "</a>", "<i></i>",
                    "<!-- c -->", "<script>s</script>", "<button></button>", "<button> </button>",
                    "<p>", "</p>", "<h2>", "</h2>", "<ul><li>", "</li></ul>", "<div>", "</div>",
                    "<center>", "</center>",
                    "<img src=\"/storage/uploads/a.jpg\" alt=\"a\">",
                ]),
                0..14,
            ),
        ) {
            let raw = pieces.concat();
            let [pixel, refused] = [image("image/gif", &gif(1, 1)), "<img>".to_owned()]
                .map(|image| whole(&raw.replace("IMAGE", &image)).map(|out| out.html));
            if let (Ok(pixel), Ok(refused)) = (pixel, refused) {
                prop_assert_eq!(
                    html_to_search_text(&pixel),
                    html_to_search_text(&refused),
                    "{:?} -> {:?} and {:?}",
                    raw,
                    pixel,
                    refused
                );
            }
        }
    }
}
