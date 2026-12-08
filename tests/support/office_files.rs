//! Invented Office documents for the media library's upload tests: just
//! enough of a container for the type check of `domain::library_types`.

/// A ZIP file of empty entries with these names. `[Content_Types].xml` and
/// `word/document.xml` make a `.docx`.
///
/// - `names`: the entries' names.
pub fn zip_file(names: &[&str]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut directory = Vec::new();
    for name in names {
        let length = u16::try_from(name.len())
            .expect("a short name")
            .to_le_bytes();
        for (record, signature, before_length, after_length) in [
            (&mut file, b"PK\x03\x04", 22, 2),
            (&mut directory, b"PK\x01\x02", 24, 16),
        ] {
            record.extend(signature);
            record.extend(vec![0; before_length]);
            record.extend(length);
            record.extend(vec![0; after_length]);
            record.extend(name.bytes());
        }
    }
    let start = u32::try_from(file.len()).expect("a small file");
    let size = u32::try_from(directory.len()).expect("a small file");
    file.extend(directory);
    file.extend(b"PK\x05\x06\0\0\0\0\0\0\0\0");
    file.extend(size.to_le_bytes());
    file.extend(start.to_le_bytes());
    file.extend([0, 0]);
    file
}

/// An OLE2 file whose directory has one stream, after `padding` empty
/// sectors. `WordDocument` makes a `.doc`.
///
/// - `stream`: the stream's name.
/// - `padding`: how many sectors of 512 bytes come before the directory.
pub fn ole_file(stream: &str, padding: usize) -> Vec<u8> {
    let mut file = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1".to_vec();
    file.resize(512 * (padding + 1), 0);
    let mut entry = [0; 128];
    for (index, unit) in stream.encode_utf16().enumerate() {
        entry[2 * index..2 * index + 2].copy_from_slice(&unit.to_le_bytes());
    }
    entry[64] = u8::try_from(2 * stream.len() + 2).expect("a short name");
    entry[66] = 2;
    file.extend(entry);
    file.resize(512 * (padding + 2), 0);
    file
}
