//! URL rules of the safe subsets (6.18.4, 6.18.5, REQ-BLK-7): what an `a[href]`, an `img[src]`
//! and an SVG `href` may hold. Anything else is removed by the caller, never repaired.

/// Longest URL or path accepted.
const MAX_URL: usize = 2000;
/// One `data:` image: 512 KB decoded (6.18.4).
pub(crate) const MAX_DATA_IMAGE: usize = 512 * 1024;
/// All `data:` images of one block: 4 MB decoded (6.18.4).
pub(crate) const MAX_DATA_TOTAL: usize = 4 * 1024 * 1024;

const RASTER_EXT: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "svg"];

/// A string with white space and control characters removed: how a browser reads a scheme.
fn compact(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect()
}

/// The scheme of `s` if it has one: the text before a `:` that comes before any `/`, `?`, `#`.
/// `Err(())` for a colon after characters that cannot form a scheme.
fn scheme_of(compact: &str) -> Result<Option<String>, ()> {
    match compact.find([':', '/', '?', '#']) {
        Some(i) if compact.as_bytes()[i] == b':' => {
            let name = &compact[..i];
            let ok = !name.is_empty()
                && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.');
            if ok {
                Ok(Some(name.to_ascii_lowercase()))
            } else {
                Err(())
            }
        }
        _ => Ok(None),
    }
}

fn plain_path_ok(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= MAX_URL
        && !p.contains('\\')
        && !p.chars().any(|c| c.is_control())
        && !p.starts_with("//")
}

/// `a[href]`: `#anchor`, a vault-relative path, or `http`, `https`, `mailto`. Returns the value
/// to keep (trimmed), or `None` to remove the attribute.
pub(crate) fn clean_href(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > MAX_URL {
        return None;
    }
    let c = compact(s);
    if c.starts_with("//") {
        return None;
    }
    if let Some(frag) = c.strip_prefix('#') {
        return if s == c && frag.len() <= 200 && !frag.contains(['<', '>', '"', '\'']) {
            Some(c)
        } else {
            None
        };
    }
    match scheme_of(&c) {
        Err(()) => None,
        Ok(Some(scheme)) => {
            if s != c {
                return None; // white space or control characters inside an absolute URL
            }
            match scheme.as_str() {
                "mailto" => (c.len() > 7).then_some(c),
                "http" | "https" => {
                    let after = c[scheme.len() + 1..].strip_prefix("//")?;
                    let host = after.split(['/', '?', '#']).next().unwrap_or("");
                    (!host.is_empty() && !host.contains('@')).then_some(c)
                }
                _ => None,
            }
        }
        Ok(None) => plain_path_ok(s).then(|| s.to_string()),
    }
}

/// `href` of an SVG `use`, gradient, clip or mask: `#id` only.
pub(crate) fn clean_fragment_ref(raw: &str) -> Option<String> {
    let s = raw.trim();
    let id = s.strip_prefix('#')?;
    if id.is_empty() || id.len() > 64 {
        return None;
    }
    id.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' || c == ':')
        .then(|| s.to_string())
}

/// What an accepted image source is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ImageSrc {
    /// A vault-relative path to an image file.
    Path(String),
    /// A `data:` image, re-encoded canonically (`data:<mime>;base64,<payload>`). `bytes` is the
    /// decoded size, for the per-block budget.
    Data {
        uri: String,
        bytes: usize,
        removed: usize,
    },
}

/// `img[src]` and SVG `image[href]`. `None` removes the attribute.
pub(crate) fn clean_image_src(raw: &str) -> Option<ImageSrc> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let c = compact(s);
    if c.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) {
        return clean_data_image(s);
    }
    match scheme_of(&c) {
        Ok(None) => {}
        _ => return None, // http, file, anything with a scheme: no network, no other file
    }
    if !plain_path_ok(s) || s.contains(['?', '#']) {
        return None;
    }
    let ext = s.rsplit('.').next()?.to_ascii_lowercase();
    if s.rsplit('/').next()?.contains('.') && RASTER_EXT.contains(&ext.as_str()) {
        Some(ImageSrc::Path(s.to_string()))
    } else {
        None
    }
}

fn clean_data_image(s: &str) -> Option<ImageSrc> {
    if !s.get(..5)?.eq_ignore_ascii_case("data:") {
        return None;
    }
    let body = s.get(5..)?;
    let (head, payload) = body.split_once(',')?;
    let head = head.trim().to_ascii_lowercase();
    let (mime, base64) = match head.strip_suffix(";base64") {
        Some(m) => (m.to_string(), true),
        None => (head.clone(), false),
    };
    let mime = mime.trim().to_string();
    if !matches!(
        mime.as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/svg+xml"
    ) {
        return None;
    }
    let bytes = if base64 {
        let cleaned: String = payload
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if cleaned.len() / 4 * 3 > MAX_DATA_IMAGE + 3 {
            return None;
        }
        decode_base64(&cleaned)?
    } else if mime == "image/svg+xml" {
        percent_decode(payload)?
    } else {
        return None; // raster images must be base64
    };
    if bytes.len() > MAX_DATA_IMAGE {
        return None;
    }
    let mut removed = 0usize;
    let bytes = if mime == "image/svg+xml" {
        let text = String::from_utf8(bytes).ok()?;
        let (svg, n) = crate::sanitize::sanitize_svg_image_counted(&text)?;
        removed = n;
        svg.into_bytes()
    } else {
        if !magic_ok(&mime, &bytes) {
            return None;
        }
        bytes
    };
    let uri = format!("data:{mime};base64,{}", encode_base64(&bytes));
    Some(ImageSrc::Data {
        uri,
        bytes: bytes.len(),
        removed,
    })
}

fn magic_ok(mime: &str, b: &[u8]) -> bool {
    match mime {
        "image/png" => b.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "image/jpeg" => b.starts_with(&[0xff, 0xd8, 0xff]),
        "image/gif" => b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a"),
        "image/webp" => b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP",
        _ => false,
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub(crate) fn encode_base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Strict standard base64 (padding required, no stray characters). `None` on any error.
pub(crate) fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let chunks = bytes.len() / 4;
    for (ci, chunk) in bytes.chunks(4).enumerate() {
        let mut n: u32 = 0;
        let mut pad = 0;
        for (i, &c) in chunk.iter().enumerate() {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' if ci + 1 == chunks && i >= 2 => {
                    pad += 1;
                    0
                }
                _ => return None,
            };
            if pad > 0 && c != b'=' {
                return None;
            }
            n = (n << 6) | u32::from(v);
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

fn percent_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
        if out.len() > MAX_DATA_IMAGE + 1 {
            return None;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hrefs_allow_anchors_vault_paths_and_three_schemes_only() {
        for ok in [
            "#intro",
            "Notes/Plan.md",
            "../a b.md",
            "https://example.com/x?y=1#z",
            "http://example.com",
            "mailto:me@example.com",
            "a/b:c.md",
        ] {
            assert_eq!(clean_href(ok).as_deref(), Some(ok), "{ok}");
        }
        for bad in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            " javascript:alert(1)",
            "java\tscript:alert(1)",
            "java\nscript:x",
            "\u{a0}javascript:x",
            "data:text/html;base64,AAAA",
            "file:///etc/passwd",
            "ftp://x",
            "vbscript:x",
            "//evil.example/x",
            "https://",
            "http:///x",
            "https://user@",
            "mailto:",
            "",
            "   ",
            "a\\b",
            "x:y",
            "1http://x",
        ] {
            assert_eq!(clean_href(bad), None, "{bad:?}");
        }
        assert_eq!(
            clean_href("https://a b.example/"),
            None,
            "no spaces in an absolute URL"
        );
        assert_eq!(clean_href(&format!("https://x/{}", "a".repeat(3000))), None);
    }

    #[test]
    fn fragment_references_are_a_hash_and_a_safe_id() {
        assert_eq!(clean_fragment_ref("#g1").as_deref(), Some("#g1"));
        let long = format!("#{}", "a".repeat(80));
        for bad in [
            "g1",
            "#",
            "#a b",
            "#a\"b",
            "javascript:x",
            "#<x>",
            long.as_str(),
        ] {
            assert_eq!(clean_fragment_ref(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn image_paths_need_an_image_extension_and_no_scheme() {
        assert_eq!(
            clean_image_src("img/a.PNG"),
            Some(ImageSrc::Path("img/a.PNG".into()))
        );
        assert_eq!(
            clean_image_src("a.svg"),
            Some(ImageSrc::Path("a.svg".into()))
        );
        for bad in [
            "http://x/a.png",
            "https://x/a.png",
            "file:///a.png",
            "a.txt",
            "a",
            "img/",
            "a.png?x=1",
            "a.png#x",
            "//x/a.png",
            "javascript:x.png",
            "",
        ] {
            assert_eq!(clean_image_src(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn base64_round_trips_and_rejects_bad_input() {
        for data in [
            &b""[..],
            b"a",
            b"ab",
            b"abc",
            b"abcd",
            &[0u8, 255, 128, 7, 9],
        ] {
            assert_eq!(decode_base64(&encode_base64(data)).as_deref(), Some(data));
        }
        assert_eq!(encode_base64(b"Man"), "TWFu");
        assert_eq!(encode_base64(b"Ma"), "TWE=");
        for bad in [
            "A",
            "AB=",
            "A===",
            "AB=C",
            "AA A",
            "AA\u{e9}A",
            "=AAA",
            "AA=A",
        ] {
            assert_eq!(decode_base64(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn data_images_need_a_known_type_valid_bytes_and_the_size_limit() {
        let png = encode_base64(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]);
        let got = clean_image_src(&format!("data:image/png;base64,{png}")).expect("a png");
        assert_eq!(
            got,
            ImageSrc::Data {
                uri: format!("data:image/png;base64,{png}"),
                bytes: 11,
                removed: 0
            }
        );
        let not_png = encode_base64(b"<script>alert(1)</script>");
        assert_eq!(
            clean_image_src(&format!("data:image/png;base64,{not_png}")),
            None,
            "the bytes must match the type"
        );
        assert_eq!(
            clean_image_src(&format!("data:text/html;base64,{png}")),
            None
        );
        assert_eq!(
            clean_image_src("data:image/png,rawbytes"),
            None,
            "raster data must be base64"
        );
        let big = encode_base64(&vec![0xffu8; MAX_DATA_IMAGE + 10]);
        assert_eq!(
            clean_image_src(&format!("data:image/jpeg;base64,{big}")),
            None
        );
        assert_eq!(clean_image_src("DATA:image/png;base64,!!!!"), None);
    }
}
