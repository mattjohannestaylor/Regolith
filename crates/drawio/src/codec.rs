//! The draw.io page codec: JavaScript `encodeURIComponent`, raw DEFLATE, Base64, and the
//! embedded-SVG `content` encodings draw.io accepts on read.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use std::io::{Read as _, Write as _};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::error::{DrawioError, Result};
use crate::limits::{MAX_COMPRESSED_BYTES, MAX_PAGE_BYTES};

/// Percent-encode with JavaScript `encodeURIComponent` semantics: `A-Z a-z 0-9 - _ . ! ~ * ' ( )`
/// are kept, every other UTF-8 byte becomes uppercase `%XX`.
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(hex_upper(byte >> 4));
            out.push(hex_upper(byte & 0x0f));
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        _ => (b'A' + (nibble - 10)) as char,
    }
}

/// Strict percent-decoding of UTF-8 text. Invalid escapes and invalid UTF-8 are refused.
pub fn percent_decode(text: &str) -> Result<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(DrawioError::Codec(format!(
                    "truncated percent escape at byte {i}"
                )));
            }
            let high = hex_value(bytes[i + 1])
                .ok_or_else(|| DrawioError::Codec(format!("bad percent escape at byte {i}")))?;
            let low = hex_value(bytes[i + 2])
                .ok_or_else(|| DrawioError::Codec(format!("bad percent escape at byte {i}")))?;
            out.push((high << 4) | low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out)
        .map_err(|_| DrawioError::Codec("percent-decoded text is not UTF-8".to_string()))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Compress and encode a page's `mxGraphModel` XML as draw.io writes it.
pub fn encode_page(xml: &str) -> Result<String> {
    let encoded = encode_uri_component(xml);
    if encoded.len() > MAX_PAGE_BYTES * 4 {
        return Err(DrawioError::Limit(
            "the page is too large to pack".to_string(),
        ));
    }
    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder
        .write_all(encoded.as_bytes())
        .map_err(|e| DrawioError::Codec(e.to_string()))?;
    let compressed = encoder
        .finish()
        .map_err(|e| DrawioError::Codec(e.to_string()))?;
    Ok(STANDARD.encode(compressed))
}

/// Decode a compressed `<diagram>` body: Base64, raw inflate, strict percent-decode, UTF-8.
pub fn decode_page(text: &str) -> Result<String> {
    if text.len() > MAX_COMPRESSED_BYTES {
        return Err(DrawioError::Limit(format!(
            "compressed page is larger than {MAX_COMPRESSED_BYTES} bytes"
        )));
    }
    let stripped: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let bytes = STANDARD
        .decode(stripped.as_bytes())
        .map_err(|e| DrawioError::Codec(format!("bad Base64 ({e})")))?;
    let mut inflater = flate2::read::DeflateDecoder::new(bytes.as_slice());
    let mut out = Vec::new();
    inflater
        .by_ref()
        .take(MAX_PAGE_BYTES as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| DrawioError::Codec(format!("bad DEFLATE stream ({e})")))?;
    if out.len() > MAX_PAGE_BYTES {
        return Err(DrawioError::Limit(format!(
            "a packed page unpacks to more than {MAX_PAGE_BYTES} bytes"
        )));
    }
    let text = std::str::from_utf8(&out)
        .map_err(|_| DrawioError::Codec("packed page is not UTF-8".to_string()))?;
    percent_decode(text)
}

/// Decode the XML held in an SVG root `content` attribute. The XML parser has already decoded
/// XML entities once, so this accepts the plain XML, percent-encoded (up to two rounds),
/// `data:` and Base64 forms draw.io accepts on read.
pub fn decode_embedded_content(content: &str) -> Result<String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(DrawioError::Codec("embedded content is empty".to_string()));
    }
    if trimmed.starts_with('<') {
        return Ok(content.to_string());
    }
    if trimmed.starts_with('%') {
        let mut current = content.to_string();
        for _ in 0..2 {
            let decoded = percent_decode(&current)?;
            if decoded.trim_start().starts_with('<') {
                return Ok(decoded);
            }
            if !decoded.trim_start().starts_with('%') {
                return Err(DrawioError::Codec(
                    "percent-encoded content is not XML".to_string(),
                ));
            }
            current = decoded;
        }
        return Err(DrawioError::Codec(
            "percent-encoded content did not decode to XML".to_string(),
        ));
    }
    let b64 = if let Some(rest) = trimmed.strip_prefix("data:") {
        match rest.split_once("base64,") {
            Some((_, payload)) => payload,
            None => {
                let decoded = percent_decode(rest.split_once(',').map_or(rest, |(_, p)| p))?;
                if decoded.trim_start().starts_with('<') {
                    return Ok(decoded);
                }
                return Err(DrawioError::Codec(
                    "data URI content is not XML".to_string(),
                ));
            }
        }
    } else {
        trimmed
    };
    let compact: String = b64.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if compact.len() > MAX_COMPRESSED_BYTES {
        return Err(DrawioError::Limit(
            "embedded content is too large".to_string(),
        ));
    }
    let bytes = STANDARD
        .decode(compact.as_bytes())
        .map_err(|e| DrawioError::Codec(format!("embedded content is not XML or Base64 ({e})")))?;
    if bytes.len() > MAX_PAGE_BYTES {
        return Err(DrawioError::Limit(
            "embedded content is larger than the page limit".to_string(),
        ));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| DrawioError::Codec("Base64 content is not UTF-8".to_string()))?;
    if text.trim_start().starts_with('<') {
        Ok(text)
    } else {
        Err(DrawioError::Codec(
            "Base64 content is not draw.io XML".to_string(),
        ))
    }
}

/// Escape a string for an XML attribute value (used when writing the SVG `content` attribute).
pub fn encode_embedded_content(xml: &str) -> String {
    crate::xml::escape_attr(xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_uri_component_matches_javascript_rules() {
        assert_eq!(
            encode_uri_component("a b!/'()*~-_.%é"),
            "a%20b!%2F'()*~-_.%25%C3%A9"
        );
        assert_eq!(percent_decode("a%20b%25%C3%A9").unwrap(), "a b%é");
        assert!(percent_decode("%ZZ").is_err());
        assert!(percent_decode("100%").is_err());
        assert!(percent_decode("%FF").is_err());
    }

    #[test]
    fn round_trips_a_page_with_unicode_and_specials() {
        let xml = "<?xml version=\"1.0\"?><mxGraphModel><root><mxCell id=\"1\" value=\"Packed 100% ✓ &amp; ok\"/></root></mxGraphModel>";
        let packed = encode_page(xml).expect("packs");
        assert_eq!(decode_page(&format!("\n {packed}\n")).unwrap(), xml);
    }

    #[test]
    fn refuses_a_decompression_bomb_and_bad_input() {
        let huge = "A".repeat(MAX_PAGE_BYTES + 1024);
        let packed = encode_page(&huge).expect("packs");
        assert!(matches!(decode_page(&packed), Err(DrawioError::Limit(_))));
        assert!(decode_page("%%% not base64 %%%").is_err());
        assert!(decode_page(&STANDARD.encode(b"not deflate")).is_err());
    }

    #[test]
    fn accepts_all_embedded_content_encodings() {
        let xml =
            "<mxfile><diagram id=\"a\"><mxGraphModel><root/></mxGraphModel></diagram></mxfile>";
        assert_eq!(decode_embedded_content(xml).unwrap(), xml);
        let once = encode_uri_component(xml);
        assert_eq!(decode_embedded_content(&once).unwrap(), xml);
        assert_eq!(
            decode_embedded_content(&encode_uri_component(&once)).unwrap(),
            xml
        );
        assert_eq!(
            decode_embedded_content(&STANDARD.encode(xml.as_bytes())).unwrap(),
            xml
        );
        assert_eq!(
            decode_embedded_content(&format!(
                "data:text/xml;base64,{}",
                STANDARD.encode(xml.as_bytes())
            ))
            .unwrap(),
            xml
        );
        assert!(decode_embedded_content("not xml or base64").is_err());
    }
}
