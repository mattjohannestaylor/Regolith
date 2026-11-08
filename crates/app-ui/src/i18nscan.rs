//! The scan for hard-coded interface strings (REQ-SET-3, REQ-SET-4): window code takes its text from
//! the message catalog, so a string literal handed straight to a widget is a finding.

use std::fs;
use std::path::Path;

use crate::contract::Violation;

/// Calls that put a literal on screen. A line may opt out with `// i18n-ok` and a reason.
const PATTERNS: [&str; 4] = [
    ".child(\"",
    "SharedString::from(\"",
    "SharedString::new_static(\"",
    ".child(String::from(\"",
];

fn walk(dir: &Path, root: &Path, out: &mut Vec<Violation>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk(&path, root, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            for line in text.lines() {
                let code = line.trim_start();
                if code.starts_with("//") || line.contains("i18n-ok") {
                    continue;
                }
                if let Some(p) = PATTERNS.iter().find(|p| line.contains(**p)) {
                    out.push(Violation {
                        rule: "REQ-SET-4".to_string(),
                        path: rel.clone(),
                        detail: format!(
                            "a literal string is shown without the message catalog (`{p}`)"
                        ),
                    });
                }
            }
        }
    }
}

/// Scan the window code of the application crates for strings that bypass the catalog. Looks in
/// `crates/app-ui/src`, `crates/editor-ui/src` and `crates/app/src`. Sorted; writes nothing.
pub fn audit_hardcoded_ui_strings(root: &Path) -> Vec<Violation> {
    let mut out = Vec::new();
    for dir in [
        "crates/app-ui/src",
        "crates/editor-ui/src",
        "crates/app/src",
    ] {
        walk(&root.join(dir), root, &mut out);
    }
    out.sort();
    out
}
