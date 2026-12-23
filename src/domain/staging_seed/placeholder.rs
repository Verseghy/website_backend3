//! The generated picture of an invented post (ADR 0113 §5).
//!
//! Every post needs an index image (parity POS-H13), and the repository
//! must not hold somebody's photograph for it, so the `staging_seed` task draws
//! one: diagonal stripes in the post's own colour, which nobody takes for a
//! photograph. The task then sends it through the same upload path as an
//! editor's file (`models::media`), whose optimiser compresses it, so what is
//! written here only has to be a correct PNG and quick to make.
//!
//! It is an indexed PNG of two colours (PNG specification, third edition,
//! colour type 3): `IHDR`, `PLTE`, one `IDAT` and `IEND`, each row with
//! filter 0. The crates that compute its CRC-32 and its zlib stream are
//! already part of the image optimiser.

/// The picture's width in pixels.
pub const WIDTH: u32 = 640;

/// The picture's height in pixels: 16:9, a shape that the post cards crop
/// little of.
pub const HEIGHT: u32 = 360;

/// The width of a stripe in pixels, measured along a row.
const STRIPE: u32 = 80;

/// The compression level of the image data (0 to 10): a fast one, because
/// the upload's optimiser compresses the picture again.
const ZLIB_LEVEL: u8 = 3;

/// The PNG signature.
const SIGNATURE: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

/// The three channels of `#RRGGBB`, or `None` for any other text.
///
/// - `color`: the colour, as `posts.color` stores it.
fn channels(color: &str) -> Option<[u8; 3]> {
    let digits = color
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let channel = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// `channel` moved halfway to white, for the lighter stripes.
fn lighter(channel: u8) -> u8 {
    channel + (u8::MAX - channel) / 2
}

/// Appends a chunk to `png`: the length of its data, its type, the data and
/// the CRC-32 over type and data.
///
/// - `png`: the file so far.
/// - `kind`: the chunk's type.
/// - `data`: its data. It is always far below the format's limit of 2^31 - 1
///   bytes here: [`WIDTH`] times [`HEIGHT`] bounds it.
fn push_chunk(png: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).unwrap_or(u32::MAX);
    png.extend(length.to_be_bytes());
    let start = png.len();
    png.extend(kind);
    png.extend(data);
    let crc = crc32fast::hash(&png[start..]);
    png.extend(crc.to_be_bytes());
}

/// The picture of a post: a [`WIDTH`] by [`HEIGHT`] PNG with diagonal stripes
/// in `color` and in a lighter shade of it. The same colour always gives the
/// same bytes.
///
/// - `color`: the post's colour, `#RRGGBB` in either case.
///
/// `None` when `color` is not such a colour. Every colour of
/// `super::content::POSTS` is one.
#[must_use]
pub fn picture(color: &str) -> Option<Vec<u8>> {
    let base = channels(color)?;
    let mut rows = Vec::new();
    for y in 0..HEIGHT {
        // Filter type 0, "None".
        rows.push(0);
        rows.extend((0..WIDTH).map(|x| u8::from((x + y) / STRIPE % 2 == 1)));
    }
    let mut header = Vec::with_capacity(13);
    header.extend(WIDTH.to_be_bytes());
    header.extend(HEIGHT.to_be_bytes());
    // 8 bits a pixel, indexed colour, and the format's one compression, one
    // filter method and no interlacing.
    header.extend([8, 3, 0, 0, 0]);

    let mut png = SIGNATURE.to_vec();
    push_chunk(&mut png, *b"IHDR", &header);
    push_chunk(&mut png, *b"PLTE", &[base, base.map(lighter)].concat());
    push_chunk(
        &mut png,
        *b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&rows, ZLIB_LEVEL),
    );
    push_chunk(&mut png, *b"IEND", &[]);
    Some(png)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        image_optimise::{ImageFormat, sniff},
        staging_seed::content::POSTS,
    };

    /// The picture's pixels, decoded to RGB by the `png` crate, which checks
    /// every CRC and the zlib stream.
    fn decoded(file: &[u8]) -> (u32, u32, Vec<[u8; 3]>) {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info().expect("a PNG header");
        let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
        let frame = reader.next_frame(&mut pixels).expect("the pixels");
        assert_eq!(frame.color_type, png::ColorType::Rgb);
        reader.finish().expect("nothing after the image");
        let (pixels, rest) = pixels[..frame.buffer_size()].as_chunks::<3>();
        assert_eq!(rest, [] as [u8; 0]);
        (frame.width, frame.height, pixels.to_vec())
    }

    #[test]
    fn every_posts_picture_is_a_striped_png_in_its_colour() {
        for post in POSTS {
            let file = picture(post.color).expect(post.title);
            assert_eq!(sniff(&file), Some(ImageFormat::Png), "{}", post.title);
            let (width, height, pixels) = decoded(&file);
            assert_eq!((width, height), (WIDTH, HEIGHT));
            let base = channels(post.color).expect(post.color);
            assert_eq!(pixels[0], base, "{}", post.title);
            let next = usize::try_from(STRIPE).expect("small");
            assert_eq!(pixels[next], base.map(lighter), "{}", post.title);
            // The colours differ, so the stripes can be seen.
            assert_ne!(base, base.map(lighter));
        }
    }

    #[test]
    fn a_text_that_is_no_colour_has_no_picture() {
        for color in [
            "", "#", "1E88E5", "#1E88E", "#1E88E55", "#1E88EG", "#+1+2+3", "#é1é1",
        ] {
            assert_eq!(picture(color), None, "{color:?}");
        }
        assert_eq!(picture("#1e88e5"), picture("#1E88E5"));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]

        #[test]
        fn any_colour_gives_a_picture_of_that_colour(rgb in any::<[u8; 3]>()) {
            let [r, g, b] = rgb;
            let file = picture(&format!("#{r:02X}{g:02X}{b:02X}")).expect("a colour");
            let (_, _, pixels) = decoded(&file);
            prop_assert_eq!(pixels[0], rgb);
            prop_assert!(pixels.iter().all(|pixel| *pixel == rgb || *pixel == rgb.map(lighter)));
        }

        #[test]
        fn no_text_panics(color in "\\PC{0,10}") {
            let _ = picture(&color);
        }
    }
}
