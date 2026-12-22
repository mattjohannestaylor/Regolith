//! Links to notes in another vault (D151, D172).
//!
//! There is no vault registry and no `alias:Note` address any more. A note in another vault is reached by an
//! ordinary link to a Markdown file on disk, resolved relative to the note that holds the link:
//!
//! ```markdown
//! [Friend](../family/Friend.md)
//! ```
//!
//! An absolute path or an explicit `file:` URL works too. The target is read straight from disk and shown in a
//! read-only tab, so the current vault's session stays authoritative. Resolution never writes anything.

use std::path::{Path, PathBuf};

use regolith_markdown_vault_core::path_is_local;

/// An ordinary link to a Markdown file on disk (D151, item 12). Neither a registry nor a new link system:
/// `../other/Friend.md`, `../other/Friend`, and an explicit `file:` URL all name a note the person can read.
/// Paths are relative to the note that holds the link. Anchors and display aliases are ignored; a missing file,
/// a non-Markdown file or a web URL resolves to nothing. Nothing is written.
pub fn resolve_file_link(from_note: &Path, target: &str) -> Option<PathBuf> {
    let mut text = target.trim();
    if let Some((_, after)) = text.split_once('|') {
        text = after;
    }
    for separator in ['#', '?'] {
        if let Some((before, _)) = text.split_once(separator) {
            text = before;
        }
    }
    let mut text = text.trim().replace("%20", " ");
    if let Some(rest) = text.strip_prefix("file:") {
        text = file_url_path(rest)?;
    } else if text.contains("://") {
        return None;
    }
    if text.is_empty() || text.starts_with("http:") || text.starts_with("mailto:") {
        return None;
    }
    // D184 / D186 / REQ-OFF-1: reject UNC/device paths, mapped network drives and Windows reparse
    // points before `is_file` can contact SMB or another provider.
    if !path_is_local(Path::new(&text)) {
        return None;
    }
    let candidate = PathBuf::from(text);
    let mut path = if candidate.is_absolute() {
        candidate
    } else {
        from_note
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(candidate)
    };
    let is_md = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"));
    if !is_md {
        path.set_extension("md");
    }
    let path = normalize(&path);
    path_is_local(&path)
        .then_some(path)
        .filter(|path| path.is_file())
}

/// What a clicked link target does (D336, amending D184's URL-handler extension): the pure
/// policy every external-capable surface delegates to (note links, card faces, PDF `/URI`
/// links, canvas link cards), so the allowlist is decided in one headless place and the
/// window only performs the outcome. Regolith itself still makes no network connection:
/// [`LinkAction::External`] hands the address to the OS opener and whatever follows happens
/// in the user's browser or mail client, outside this app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAction {
    /// Allowlisted external scheme (`http`/`https`/`mailto`, case-insensitive) — hand to the
    /// OS opener through the window's single gated helper.
    External,
    /// A local file target (`file:` URL or a plain path) — resolve and open exactly as
    /// before; [`resolve_file_link`] keeps refusing web addresses and remote authorities.
    FileLink,
    /// Scheme-bearing but not allowlisted, scheme-relative, or control-smuggled — refuse;
    /// the address is never handed to an opener or to file resolution.
    Refused(LinkRefusal),
}

/// Why [`link_action`] refused an address. Carried for tests and status wording; never logged
/// with the address itself (link targets are attacker-authorable).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkRefusal {
    /// A scheme other than the allowlist or `file:` (`javascript:`, `data:`, `smb:`, …).
    UnsupportedScheme,
    /// A scheme-relative `//host` address, which inherits whatever scheme a loader defaults to.
    SchemeRelative,
    /// A control character anywhere in the address: openers strip them, so a smuggled scheme
    /// must never reach a prefix check or file resolution as a path.
    Malformed,
}

/// The allowlist itself: no whitespace or control anywhere, and an `http://`, `https://`, or
/// `mailto:` scheme (case-insensitive). This mirrors `is_safe_external_url` in the editor
/// engine's syntax module (the same tested predicate, including its smuggling defence); it
/// lives here because this module compiles without the window feature, where the engine is
/// absent, and link classification must be testable in the default build.
fn is_allowlisted_external_url(url: &str) -> bool {
    !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && ["http://", "https://", "mailto:"].iter().any(|scheme| {
            url.as_bytes()
                .get(..scheme.len())
                .is_some_and(|got| got.eq_ignore_ascii_case(scheme.as_bytes()))
        })
}

/// A `mailto:` address with only the parameters a link needs. Some mail programs attach a file named
/// by `attach`, so a note could make a mail carry one (C16). Any other address is returned as it is.
pub fn plain_mail_address(url: &str) -> String {
    let is_mail = url
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("mailto:"));
    let Some((address, query)) = url.split_once('?').filter(|_| is_mail) else {
        return url.to_string();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|parameter| {
            let name = parameter.split('=').next().unwrap_or_default();
            ["to", "cc", "bcc", "subject", "body"]
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
        })
        .collect();
    if kept.is_empty() {
        address.to_string()
    } else {
        format!("{address}?{}", kept.join("&"))
    }
}

/// Whether the system would run this file instead of showing it (C5). A vault can come from anyone,
/// so its programs are never started from here.
pub fn is_program(name: &str) -> bool {
    const PROGRAMS: [&str; 44] = [
        "exe",
        "com",
        "scr",
        "pif",
        "bat",
        "cmd",
        "ps1",
        "psm1",
        "vbs",
        "vbe",
        "js",
        "jse",
        "ws",
        "wsf",
        "wsh",
        "wsc",
        "sct",
        "hta",
        "msi",
        "msp",
        "mst",
        "msc",
        "cpl",
        "lnk",
        "url",
        "reg",
        "inf",
        "scf",
        "gadget",
        "application",
        "appref-ms",
        "chm",
        "jar",
        "jnlp",
        "desktop",
        "appimage",
        "run",
        "sh",
        "bash",
        "py",
        "pyw",
        "pl",
        "rb",
        "iso",
    ];
    // Windows ignores dots and spaces at the end of a name.
    let name = name.trim_end_matches(['.', ' ']);
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        PROGRAMS
            .iter()
            .any(|program| extension.eq_ignore_ascii_case(program))
    })
}

/// Whether `url` begins with a syntactically valid scheme (`alpha *( alnum / "+" / "-" / "." )`)
/// followed by `:`, looking only at the head before the first `/`, `?`, or `#`. A one-letter
/// head followed by a path separator is a Windows drive (`C:/…`), not a scheme.
fn has_scheme(url: &str) -> bool {
    let Some(colon) = url.find(':') else {
        return false;
    };
    // A `/`, `?`, or `#` before the colon means the colon sits inside a path, query, or
    // fragment — there is no scheme head to read.
    if url[..colon].contains(['/', '?', '#']) {
        return false;
    }
    let head = &url[..colon];
    let mut chars = head.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !(first_ok && rest_ok) {
        return false;
    }
    // `C:/…` and `C:\…` are drive paths a file link may carry, not the `c:` scheme.
    !(head.len() == 1 && matches!(url.as_bytes().get(colon + 1), Some(b'/') | Some(b'\\')))
}

/// Classify a clicked link target (D336). Order is the security property: the allowlist
/// first (so smuggled whitespace/controls can never pass it), then control-bearing text
/// (never a path), then scheme-relative addresses, then `file:` and plain paths as file
/// links, then every other scheme-bearing address as refused. Whitespace-smuggled text
/// (`" https://…"`) lands on FileLink, where [`resolve_file_link`] refuses it as a web
/// address — either way it can never reach the OS opener.
pub fn link_action(url: &str) -> LinkAction {
    if is_allowlisted_external_url(url) {
        return LinkAction::External;
    }
    if url.chars().any(|c| c.is_control()) {
        return LinkAction::Refused(LinkRefusal::Malformed);
    }
    if url.trim_start().starts_with("//") {
        return LinkAction::Refused(LinkRefusal::SchemeRelative);
    }
    let lower_head = url.trim_start().to_ascii_lowercase();
    if lower_head.starts_with("file:") {
        return LinkAction::FileLink;
    }
    if has_scheme(url.trim_start()) {
        return LinkAction::Refused(LinkRefusal::UnsupportedScheme);
    }
    LinkAction::FileLink
}

/// The host an external open may log (D336): scheme and authority minus userinfo, port,
/// query, and fragment — never credentials or query values (the D185 redaction rule for
/// remote URLs). A `mailto:` or host-less address logs as `(address)`.
pub fn url_host_for_log(url: &str) -> String {
    let Some((_, after)) = url.split_once("://") else {
        return "(address)".to_string();
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = if let Some(rest) = host.strip_prefix('[') {
        // IPv6 literal: keep the bracketed host, drop any `:port` after the bracket.
        match rest.find(']') {
            Some(end) => &host[..end + 2],
            None => host,
        }
    } else {
        host.split(':').next().unwrap_or_default()
    };
    if host.is_empty() {
        "(address)".to_string()
    } else {
        host.to_string()
    }
}

/// Convert the part after `file:` to a local path. A non-local authority is a remote host, not a
/// relative path. `localhost` and the standard empty authority are local; the old `file://C:\...`
/// spelling remains accepted on Windows for compatibility (D186).
fn file_url_path(rest: &str) -> Option<String> {
    let path = if let Some(after) = rest.strip_prefix("//") {
        if let Some(local) = after.strip_prefix("localhost/") {
            format!("/{local}")
        } else if after.starts_with('/') {
            after.to_string()
        } else {
            #[cfg(windows)]
            if windows_drive_path(after) {
                after.to_string()
            } else {
                return None;
            }
            #[cfg(not(windows))]
            return None;
        }
    } else {
        rest.to_string()
    };
    #[cfg(windows)]
    let path = if path.as_bytes().len() >= 3
        && path.starts_with('/')
        && path.as_bytes()[1].is_ascii_alphabetic()
        && path.as_bytes()[2] == b':'
    {
        path[1..].to_string()
    } else {
        path
    };
    Some(path)
}

#[cfg(windows)]
fn windows_drive_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || matches!(bytes[2], b'/' | b'\\'))
}

/// Remove `.` and `..` without touching the filesystem, so a resolved link is comparable to an absolute path.
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if out.file_name().is_some() => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    fn fixture(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let root =
            scratch_root().join(format!("regolith-file-links-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("current")).unwrap();
        std::fs::create_dir_all(root.join("other")).unwrap();
        let from = root.join("current/Note.md");
        std::fs::write(&from, "see [Friend](../other/Friend.md)\n").unwrap();
        std::fs::write(root.join("other/Friend.md"), "# Friend\n").unwrap();
        (from, root)
    }

    #[test]
    fn a_mail_link_cannot_attach_a_file() {
        assert_eq!(
            plain_mail_address("mailto:a@b.c?subject=Hi&attach=/etc/passwd&BODY=x"),
            "mailto:a@b.c?subject=Hi&BODY=x"
        );
        assert_eq!(
            plain_mail_address("MAILTO:a@b.c?attachment=x"),
            "MAILTO:a@b.c"
        );
        assert_eq!(
            plain_mail_address("https://a.b/?attach=1"),
            "https://a.b/?attach=1"
        );
    }

    #[test]
    fn programs_are_told_from_documents() {
        for name in ["setup.EXE", "a/run.bat. ", "x.pdf.lnk", "tool.desktop"] {
            assert!(is_program(name), "{name}");
        }
        for name in ["a.docx", "exe", "notes.exe/a.png", "song.mp3", "a.md"] {
            assert!(!is_program(name), "{name}");
        }
    }

    #[test]
    fn an_ordinary_relative_link_finds_a_note_in_another_vault() {
        let (from, root) = fixture("relative");
        assert_eq!(
            resolve_file_link(&from, "../other/Friend.md"),
            Some(root.join("other/Friend.md"))
        );
        assert_eq!(
            resolve_file_link(&from, "../other/Friend.md#Heading"),
            Some(root.join("other/Friend.md")),
            "a heading is part of the address, not the file"
        );
        assert_eq!(
            resolve_file_link(
                &from,
                &format!("file://{}", root.join("other/Friend.md").display()),
            ),
            Some(root.join("other/Friend.md"))
        );
        // Reading a link changes no file.
        assert_eq!(
            std::fs::read_to_string(&from).unwrap(),
            "see [Friend](../other/Friend.md)\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn req_off_1_file_urls_use_standard_local_paths_and_reject_remote_authorities() {
        let (from, root) = fixture("file-url");
        let target = root.join("other/Friend.md");
        let text = target.to_string_lossy().replace('\\', "/");
        let local = if cfg!(windows) {
            format!("file:///{text}")
        } else {
            format!("file://{text}")
        };
        assert_eq!(resolve_file_link(&from, &local), Some(target.clone()));

        let localhost = if cfg!(windows) {
            format!("file://localhost/{text}")
        } else {
            format!("file://localhost{text}")
        };
        assert_eq!(resolve_file_link(&from, &localhost), Some(target));

        std::fs::create_dir_all(root.join("current/server/other")).expect("nested fixture");
        std::fs::write(root.join("current/server/other/Friend.md"), "# Wrong\n")
            .expect("remote-looking fixture");
        assert_eq!(
            resolve_file_link(&from, "file://server/other/Friend.md"),
            None,
            "a file URL authority is a remote host unless it is localhost"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(windows))]
    #[test]
    fn req_off_1_a_windows_drive_authority_is_not_a_relative_unix_path() {
        let (from, root) = fixture("drive-authority");
        let misleading = root.join("current/C:/other/Friend.md");
        std::fs::create_dir_all(misleading.parent().expect("parent")).expect("fixture parent");
        std::fs::write(&misleading, "# Wrong platform\n").expect("fixture note");
        assert_eq!(
            resolve_file_link(&from, "file://C:/other/Friend.md"),
            None,
            "the Windows compatibility spelling must not turn a file-URL authority into a Unix path"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn aliases_and_web_addresses_are_not_file_links() {
        let (from, root) = fixture("bad");
        // D172: the old `alias:Note` address is no longer a cross-vault address.
        assert_eq!(resolve_file_link(&from, "other:Friend"), None);
        assert_eq!(
            resolve_file_link(&from, "https://example.com/Friend.md"),
            None
        );
        assert_eq!(resolve_file_link(&from, r"\\server\share\Friend.md"), None);
        assert_eq!(
            resolve_file_link(&from, r"\??\UNC\server\share\Friend.md"),
            None
        );
        assert_eq!(resolve_file_link(&from, "missing.md"), None);
        assert_eq!(resolve_file_link(&from, ""), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_allowlisted_schemes_open_externally() {
        for url in [
            "http://example.com/page",
            "https://example.com/page?x=1",
            "HTTPS://Example.COM/Page",
            "Http://example.com",
            "mailto:someone@example.com",
            "MAILTO:someone@example.com",
        ] {
            assert_eq!(link_action(url), LinkAction::External, "{url}");
        }
        for url in [
            "file:///tmp/Note.md",
            "FILE:///tmp/Note.md",
            "../other/Friend.md",
            "Friend.md",
            "My Note.md",
            "C:/notes/Friend.md",
        ] {
            assert_eq!(link_action(url), LinkAction::FileLink, "{url}");
        }
        for (url, refusal) in [
            ("javascript:alert(1)", LinkRefusal::UnsupportedScheme),
            ("data:text/html,hi", LinkRefusal::UnsupportedScheme),
            ("smb://server/share", LinkRefusal::UnsupportedScheme),
            ("ms-msdt:foo", LinkRefusal::UnsupportedScheme),
            ("//evil.example/path", LinkRefusal::SchemeRelative),
            ("java\tscript:alert(1)", LinkRefusal::Malformed),
            ("https://example.com/\u{0001}", LinkRefusal::Malformed),
        ] {
            assert_eq!(link_action(url), LinkAction::Refused(refusal), "{url:?}");
        }
        // Whitespace-smuggled schemes never open externally (they trim to a file
        // resolution that refuses web addresses, which is still never the opener).
        assert_ne!(link_action(" https://example.com"), LinkAction::External);
        assert_ne!(link_action("\thttps://example.com"), LinkAction::External);
    }

    #[test]
    fn the_log_host_never_carries_credentials_or_query() {
        assert_eq!(
            url_host_for_log("https://user:secret@example.com:8443/p?q=secret#frag"),
            "example.com"
        );
        assert_eq!(url_host_for_log("https://example.com"), "example.com");
        assert_eq!(
            url_host_for_log("https://[2001:db8::1]:8443/p"),
            "[2001:db8::1]"
        );
        assert_eq!(url_host_for_log("mailto:someone@example.com"), "(address)");
        assert_eq!(url_host_for_log("https://"), "(address)");
    }
}
