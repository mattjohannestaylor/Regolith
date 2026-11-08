//! Where raster files may exist (REQ-VIS-1, REQ-VIS-4, REQ-VIS-7, D32). The repository check in
//! `scripts/check_raster.py` applies the same rule.

/// File extensions that are raster images.
pub const RASTER_EXTENSIONS: [&str; 9] = [
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "ico", "icns", "tiff",
];

/// Whether `path` names a raster file, by extension and ignoring case.
pub fn is_raster_path(path: &str) -> bool {
    path.rsplit('.').next().is_some_and(|ext| {
        RASTER_EXTENSIONS
            .iter()
            .any(|r| ext.eq_ignore_ascii_case(r))
    }) && path.contains('.')
}

/// Whether a raster file at `rel_path` (relative to the repository or a vault, `/` separators) is
/// allowed: caches derived from vault content under `.regolith/cache/` (REQ-VIS-7 b), or a path on
/// the allowlist, which holds the application icons the operating system requires (REQ-VIS-7 c). Vault
/// content itself (REQ-VIS-7 a) is the user's and is never audited.
pub fn raster_allowed(rel_path: &str, allowlist: &[String]) -> bool {
    if !is_raster_path(rel_path) {
        return true;
    }
    if rel_path.starts_with(".regolith/cache/") || rel_path.contains("/.regolith/cache/") {
        return true;
    }
    allowlist.iter().any(|entry| {
        rel_path == entry || (entry.ends_with('/') && rel_path.starts_with(entry.as_str()))
    })
}

/// Parse the allowlist file: one path per line, `#` starts a comment, blank lines are ignored.
pub fn parse_allowlist(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}
