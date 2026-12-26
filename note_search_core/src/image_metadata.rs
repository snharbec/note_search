//! Descriptive metadata of image files: IPTC, XMP and EXIF.
//!
//! Tools store the same caption or keywords in any of the three, so all are
//! read; a field found in several is taken from IPTC, then XMP, then EXIF.

use crate::document_parser::Metadata;
use std::path::Path;

/// IPTC application record datasets.
const IPTC_FIELDS: [(u8, &str); 13] = [
    (5, "title"),
    (25, "keywords"),
    (40, "instructions"),
    (55, "date_created"),
    (80, "creator"),
    (90, "city"),
    (92, "location"),
    (95, "state"),
    (101, "country"),
    (105, "headline"),
    (110, "credit"),
    (116, "copyright"),
    (120, "caption"),
];

const XMP_FIELDS: [(&str, &str); 13] = [
    ("dc:title", "title"),
    ("dc:subject", "keywords"),
    ("photoshop:Instructions", "instructions"),
    ("photoshop:DateCreated", "date_created"),
    ("dc:creator", "creator"),
    ("photoshop:City", "city"),
    ("Iptc4xmpCore:Location", "location"),
    ("photoshop:State", "state"),
    ("photoshop:Country", "country"),
    ("photoshop:Headline", "headline"),
    ("photoshop:Credit", "credit"),
    ("dc:rights", "copyright"),
    ("dc:description", "caption"),
];

/// All metadata found in the image at `path`; empty if there is none.
pub(crate) fn read(path: &Path) -> Metadata {
    let Ok(bytes) = std::fs::read(path) else {
        return Metadata::new();
    };
    let mut metadata = Metadata::new();
    // Also returns what it could read of a partly damaged block.
    let exif = exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut std::io::Cursor::new(&bytes))
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok();

    let iptc = jpeg_iptc(&bytes).or_else(|| exif.as_ref().and_then(tiff_iptc));
    if let Some(iptc) = iptc {
        parse_iptc(&iptc, &mut metadata);
    }
    if let Some(xmp) = xmp_packet(&bytes) {
        for (element, attribute) in XMP_FIELDS {
            add(&mut metadata, attribute, xml_values(&xmp, element));
        }
    }
    if let Some(exif) = &exif {
        parse_exif(exif, &mut metadata);
    }
    // The day the picture was taken is what it is searched by.
    if let Some(date) = metadata.get("date_created").cloned() {
        metadata.insert("created".to_string(), date);
    }
    metadata
}

/// Set `attribute` unless an earlier (preferred) block did.
fn add(metadata: &mut Metadata, attribute: &str, values: Vec<String>) {
    let values: Vec<String> = values
        .into_iter()
        .map(|v| v.trim_matches(['\0', ' ', '\n', '\r', '\t']).to_string())
        .filter(|v| !v.is_empty())
        .collect();
    if !values.is_empty() {
        metadata.entry(attribute.to_string()).or_insert(values);
    }
}

/// UTF-8, or Latin-1 if it isn't valid UTF-8.
pub(crate) fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    }
}

fn be16(bytes: &[u8], at: usize) -> Option<usize> {
    let b = bytes.get(at..at + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]) as usize)
}

/// The IPTC block of a JPEG: a Photoshop resource in its APP13 segments.
fn jpeg_iptc(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    // A large resource block is spread over several segments.
    let mut resources = Vec::new();
    let mut at = 2;
    while bytes.get(at) == Some(&0xFF) {
        let marker = *bytes.get(at + 1)?;
        if marker == 0xFF {
            at += 1; // fill byte
            continue;
        }
        if marker == 0xDA {
            break; // image data
        }
        let Some(data) = be16(bytes, at + 2).and_then(|len| bytes.get(at + 4..at + 2 + len)) else {
            break;
        };
        if marker == 0xED {
            if let Some(block) = data.strip_prefix(b"Photoshop 3.0\0") {
                resources.extend_from_slice(block);
            }
        }
        at += 4 + data.len();
    }
    photoshop_iptc(&resources)
}

/// Resource 0x0404 of a list of Photoshop image resources.
fn photoshop_iptc(resources: &[u8]) -> Option<Vec<u8>> {
    let mut rest = resources;
    while rest.starts_with(b"8BIM") {
        let id = be16(rest, 4)?;
        // Name with a length byte, padded to an even size.
        let name = (*rest.get(6)? as usize + 2) & !1;
        let at = 6 + name;
        let size = (be16(rest, at)? << 16) | be16(rest, at + 2)?;
        let data = rest.get(at + 4..(at + 4).checked_add(size)?)?;
        if id == 0x0404 {
            return Some(data.to_vec());
        }
        rest = rest.get(at + 4 + size + size % 2..)?;
    }
    None
}

/// The IPTC block of a TIFF: tag 33723, by some writers declared as numbers.
fn tiff_iptc(exif: &exif::Exif) -> Option<Vec<u8>> {
    let tag = exif::Tag(exif::Context::Tiff, 33723);
    match &exif.get_field(tag, exif::In::PRIMARY)?.value {
        exif::Value::Byte(bytes) | exif::Value::Undefined(bytes, _) => Some(bytes.clone()),
        exif::Value::Long(numbers) => Some(
            numbers
                .iter()
                .flat_map(|n| if exif.little_endian() { n.to_le_bytes() } else { n.to_be_bytes() })
                .collect(),
        ),
        _ => None,
    }
}

fn parse_iptc(block: &[u8], metadata: &mut Metadata) {
    let mut found = Metadata::new();
    let mut rest = block;
    while let [0x1C, record, dataset, tail @ ..] = rest {
        let Some(len) = be16(tail, 0) else { break };
        let Some(value) = tail.get(2..2 + len) else { break };
        if *record == 2 {
            if let Some((_, attribute)) = IPTC_FIELDS.iter().find(|(id, _)| id == dataset) {
                found
                    .entry(attribute.to_string())
                    .or_default()
                    .push(decode(value));
            }
        }
        rest = &tail[2 + len..];
    }
    for (attribute, values) in found {
        add(metadata, &attribute, values);
    }
}

/// The XMP packet is stored as plain text in all of the formats.
fn xmp_packet(bytes: &[u8]) -> Option<String> {
    let find = |needle: &[u8], from: usize| {
        bytes[from..]
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|at| from + at)
    };
    let start = find(b"<rdf:RDF", 0)?;
    let end = find(b"</rdf:RDF>", start)?;
    Some(String::from_utf8_lossy(&bytes[start..end]).to_string())
}

/// Values of `name` in `xml`: an attribute, an element's text, or the items
/// of the list in it. Of a list of translations only the first counts.
pub(crate) fn xml_values(xml: &str, name: &str) -> Vec<String> {
    let captures = |pattern: String| -> Vec<String> {
        regex::Regex::new(&pattern)
            .expect("valid pattern")
            .captures_iter(xml)
            .map(|c| c[1].to_string())
            .collect()
    };
    let element = captures(format!(r"(?s)<{name}(?:\s[^>]*[^/>])?>(.*?)</{name}>"));
    let Some(content) = element.into_iter().next() else {
        return captures(format!(r#"\s{name}="([^"]*)""#))
            .into_iter()
            .take(1)
            .map(|v| unescape(&v))
            .collect();
    };
    if !content.contains("<rdf:") {
        return vec![unescape(&content)];
    }
    let items = regex::Regex::new(r"(?s)<rdf:li(?:\s[^>]*[^/>])?>(.*?)</rdf:li>").expect("valid pattern");
    let limit = if content.contains("<rdf:Alt") { 1 } else { usize::MAX };
    items
        .captures_iter(&content)
        .take(limit)
        .map(|c| unescape(&c[1]))
        .collect()
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#xA;", "\n")
        .replace("&amp;", "&")
}

fn parse_exif(exif: &exif::Exif, metadata: &mut Metadata) {
    let text = |tag: exif::Tag| -> Vec<String> {
        match exif.get_field(tag, exif::In::PRIMARY).map(|f| &f.value) {
            Some(exif::Value::Ascii(parts)) => parts.iter().map(|p| decode(p)).collect(),
            _ => Vec::new(),
        }
    };
    add(metadata, "caption", text(exif::Tag::ImageDescription));
    add(metadata, "creator", text(exif::Tag::Artist));
    add(metadata, "copyright", text(exif::Tag::Copyright));
    add(metadata, "date_created", text(exif::Tag::DateTimeOriginal));
    let camera = [text(exif::Tag::Make), text(exif::Tag::Model)].concat();
    add(metadata, "camera", vec![camera.join(" ")]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dataset(id: u8, value: &[u8]) -> Vec<u8> {
        let mut block = vec![0x1C, 2, id];
        block.extend((value.len() as u16).to_be_bytes());
        block.extend(value);
        block
    }

    /// A JPEG without picture that has the given metadata segments.
    fn jpeg(segments: &[(u8, Vec<u8>)]) -> tempfile::NamedTempFile {
        let mut bytes = vec![0xFF, 0xD8];
        for (marker, data) in segments {
            bytes.extend([0xFF, *marker]);
            bytes.extend((data.len() as u16 + 2).to_be_bytes());
            bytes.extend(data);
        }
        bytes.extend([0xFF, 0xDA, 0, 2, 0xFF, 0xD9]);
        let file = tempfile::Builder::new().suffix(".jpg").tempfile().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        file
    }

    fn iptc_segment(iptc: &[u8]) -> (u8, Vec<u8>) {
        let mut data = b"Photoshop 3.0\0".to_vec();
        // Another resource first, with a name and odd size.
        data.extend(b"8BIM\x03\xED\x03abc\0\0\0\x01x\0");
        data.extend(b"8BIM\x04\x04\0\0");
        data.extend((iptc.len() as u32).to_be_bytes());
        data.extend(iptc);
        (0xED, data)
    }

    fn xmp_segment(rdf: &str) -> (u8, Vec<u8>) {
        let xmp = format!("http://ns.adobe.com/xap/1.0/\0<x:xmpmeta><rdf:RDF>{rdf}</rdf:RDF></x:xmpmeta>");
        (0xE1, xmp.into_bytes())
    }

    fn exif_segment() -> (u8, Vec<u8>) {
        let entries = [
            (0x010E_u16, "From EXIF\0"),
            (0x0110, "Pixel 9\0"),
            (0x013B, "Exif Artist\0"),
        ];
        let mut ifd = (entries.len() as u16).to_be_bytes().to_vec();
        let mut values: Vec<u8> = Vec::new();
        let values_at = 8 + 2 + entries.len() * 12 + 4;
        for (tag, value) in entries {
            ifd.extend(tag.to_be_bytes());
            ifd.extend(2_u16.to_be_bytes());
            ifd.extend((value.len() as u32).to_be_bytes());
            ifd.extend(((values_at + values.len()) as u32).to_be_bytes());
            values.extend(value.as_bytes());
        }
        ifd.extend([0; 4]);
        let mut data = b"Exif\0\0MM\0\x2A\0\0\0\x08".to_vec();
        data.extend(ifd);
        data.extend(values);
        (0xE1, data)
    }

    #[test]
    fn test_iptc() {
        let iptc = [
            dataset(120, "Hafen bei Nacht, schön".as_bytes()),
            dataset(25, b"harbour"),
            dataset(25, b"night"),
            dataset(90, b"D\xFCsseldorf"), // Latin-1
            dataset(55, b"20240131"),
        ]
        .concat();
        let metadata = read(jpeg(&[iptc_segment(&iptc)]).path());
        assert_eq!(metadata["caption"], ["Hafen bei Nacht, schön"]);
        assert_eq!(metadata["keywords"], ["harbour", "night"]);
        assert_eq!(metadata["city"], ["Düsseldorf"]);
        assert_eq!(metadata["created"], ["20240131"]);
    }

    #[test]
    fn test_xmp() {
        let rdf = r#"<rdf:Description photoshop:City="Bergen &amp; Os">
            <dc:subject><rdf:Bag><rdf:li>boat</rdf:li><rdf:li>sea</rdf:li></rdf:Bag></dc:subject>
            <dc:title><rdf:Alt><rdf:li xml:lang="x-default">Boats</rdf:li><rdf:li xml:lang="de">Boote</rdf:li></rdf:Alt></dc:title>
            <photoshop:Country>Norway</photoshop:Country></rdf:Description>"#;
        let metadata = read(jpeg(&[xmp_segment(rdf)]).path());
        assert_eq!(metadata["city"], ["Bergen & Os"]);
        assert_eq!(metadata["keywords"], ["boat", "sea"]);
        assert_eq!(metadata["title"], ["Boats"]);
        assert_eq!(metadata["country"], ["Norway"]);
    }

    #[test]
    fn test_iptc_wins_over_xmp_over_exif() {
        let xmp = "<dc:description>From XMP</dc:description><dc:creator><rdf:Seq><rdf:li>Xmp Creator</rdf:li></rdf:Seq></dc:creator>";
        let file = jpeg(&[
            exif_segment(),
            xmp_segment(xmp),
            iptc_segment(&dataset(120, b"From IPTC")),
        ]);
        let metadata = read(file.path());
        assert_eq!(metadata["caption"], ["From IPTC"]);
        assert_eq!(metadata["creator"], ["Xmp Creator"]);
        assert_eq!(metadata["camera"], ["Pixel 9"]);

        let metadata = read(jpeg(&[exif_segment()]).path());
        assert_eq!(metadata["caption"], ["From EXIF"]);
        assert_eq!(metadata["creator"], ["Exif Artist"]);
    }

    #[test]
    fn test_truncated_blocks_do_not_panic() {
        let (marker, data) = iptc_segment(&dataset(120, b"caption"));
        for len in 0..data.len() {
            read(jpeg(&[(marker, data[..len].to_vec())]).path());
        }
    }
}
