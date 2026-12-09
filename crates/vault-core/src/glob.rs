//! Ignore rules (REQ-VLT-9): built-in defaults and user globs.

/// The built-in ignore rules, for a `/`-separated relative path.
///
/// A component that starts with a dot is ignored at any depth (TREE-1): `.regolith/` is the app's
/// own folder, `.git/` and `.obsidian/` belong to other tools, and the rest are the machine's or
/// another tool's business. Hiding it here and not only in the walks matters because a live file
/// event reaches the index through [`path_is_ignored`](crate::path_is_ignored) with no walker to
/// skip it: the app writing `.regolith/state.toml` while it runs used to put that folder in the
/// tree. The atomic-save leftovers (`.<name>.regolith-tmp-<id>`) start with a dot too, so they
/// need no separate rule.
pub fn default_ignored(path: &str) -> bool {
    let comps: Vec<&str> = path.split('/').collect();
    for comp in comps {
        if comp.starts_with('.') {
            return true;
        }
        if matches!(comp, "node_modules" | "Thumbs.db" | "desktop.ini") {
            return true;
        }
    }
    false
}

/// Match `text` against a glob: `*` matches within a component, `**` across components, `?` one
/// character other than `/`.
pub(crate) fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    match_here(&p, 0, &t, 0)
}

fn match_here(p: &[char], pi: usize, t: &[char], ti: usize) -> bool {
    if pi == p.len() {
        return ti == t.len();
    }
    match p[pi] {
        '*' => {
            let double = p.get(pi + 1) == Some(&'*');
            let next = if double { pi + 2 } else { pi + 1 };
            // `**/` also matches nothing at all, so `**/x` matches `x`.
            if double && p.get(next) == Some(&'/') && match_here(p, next + 1, t, ti) {
                return true;
            }
            let mut k = ti;
            loop {
                if match_here(p, next, t, k) {
                    return true;
                }
                if k == t.len() || (!double && t[k] == '/') {
                    return false;
                }
                k += 1;
            }
        }
        '?' => ti < t.len() && t[ti] != '/' && match_here(p, pi + 1, t, ti + 1),
        c => ti < t.len() && t[ti] == c && match_here(p, pi + 1, t, ti + 1),
    }
}

/// Whether `path` is ignored by a user glob. A glob without `/` matches a name at any depth; a
/// glob matches when it matches the path or any folder above it; `dir/**` also matches `dir`.
pub fn user_ignored(globs: &[String], path: &str) -> bool {
    for glob in globs {
        let glob = glob.trim();
        if glob.is_empty() {
            continue;
        }
        let glob = glob.trim_start_matches('/');
        let mut prefixes: Vec<&str> = Vec::new();
        for (i, c) in path.char_indices() {
            if c == '/' {
                prefixes.push(&path[..i]);
            }
        }
        prefixes.push(path);
        for prefix in prefixes {
            let hit = if glob.contains('/') {
                glob_match(glob, prefix)
                    || glob
                        .strip_suffix("/**")
                        .is_some_and(|dir| glob_match(dir, prefix))
            } else {
                let name = prefix.rsplit('/').next().unwrap_or(prefix);
                glob_match(glob, name)
            };
            if hit {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_like_gitignore_patterns() {
        assert!(glob_match("drafts/**", "drafts/c.md"));
        assert!(glob_match("drafts/**", "drafts/a/b.md"));
        assert!(!glob_match("drafts/**", "other/c.md"));
        assert!(glob_match("*.tmp", "x.tmp"));
        assert!(!glob_match("*.tmp", "a/x.tmp"));
        assert!(glob_match("**/x.md", "x.md"));
        assert!(glob_match("**/x.md", "a/b/x.md"));
        assert!(glob_match("a?c", "abc"));
    }

    #[test]
    fn user_globs_cover_folders_and_names() {
        let globs = vec!["drafts/**".to_string(), "*.tmp".to_string()];
        assert!(user_ignored(&globs, "drafts/c.md"));
        assert!(user_ignored(&globs, "drafts"));
        assert!(user_ignored(&globs, "sub/x.tmp"));
        assert!(!user_ignored(&globs, "sub/b.md"));
    }

    #[test]
    fn defaults_ignore_tools_and_leftovers() {
        assert!(default_ignored(".git/config"));
        assert!(default_ignored(".regolith/cache/index.db"));
        assert!(default_ignored("sub/.b.md.regolith-tmp-123-4"));
        // TREE-1: every dot component, not only the three names the walks used to single out.
        assert!(default_ignored(".regolith/config.toml"));
        assert!(default_ignored("notes/.regolith/state.toml"));
        assert!(default_ignored(".github/workflows/x.yml"));
        assert!(default_ignored(".draft.md"));
        assert!(!default_ignored("a.md"));
        assert!(!default_ignored("notes/b.md"));
    }
}
