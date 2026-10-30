//! Word lists and snippets shared by the generators. ASCII only: F1 to F3 are ASCII by design, and
//! the multi-script text of F4 lives in `scripts.rs`.

/// Plain lowercase words, two to nine letters, no characters that mean anything in markdown.
pub const WORDS: &[&str] = &[
    "river", "stone", "light", "garden", "window", "paper", "winter", "summer", "bridge", "castle",
    "forest", "island", "market", "morning", "evening", "silver", "golden", "copper", "marble",
    "velvet", "anchor", "harbor", "lantern", "meadow", "mirror", "orchard", "pillar", "quiet",
    "ribbon", "shadow", "thunder", "valley", "wander", "yellow", "zephyr", "amber", "breeze",
    "candle", "dawn", "ember", "falcon", "glacier", "horizon", "ivory", "jungle", "kettle",
    "linen", "mosaic", "nectar", "oasis", "pebble", "quartz", "raven", "saddle", "timber", "umbra",
    "violet", "willow", "yonder", "zenith", "note", "vault", "link", "index", "search", "folder",
    "draft", "memo", "task", "plan", "idea", "topic", "survey", "result", "method", "figure",
    "table", "chapter", "section", "review", "alpha", "beta", "gamma", "delta", "omega", "sigma",
    "theta", "kappa", "lambda", "epsilon", "build", "carry", "deliver", "explore", "gather",
    "handle", "inspect", "journey", "keep", "listen", "measure", "notice", "observe", "prepare",
    "question", "remember", "settle", "travel", "update", "verify", "of", "to", "in", "on", "by",
    "at", "or", "an", "as", "is",
];

/// Callout types from Appendix A.2, including aliases.
pub const CALLOUT_TYPES: &[&str] = &[
    "note", "tip", "warning", "info", "question", "bug", "example", "danger", "quote", "success",
];

/// Info strings for generated fenced code.
pub const CODE_LANGS: &[&str] = &["rust", "python", "bash", "text"];

/// Block math bodies (LaTeX, one line each).
pub const FORMULAS: &[&str] = &[
    r"E = mc^2",
    r"\int_0^1 x^2 \, dx = \frac{1}{3}",
    r"\sum_{n=1}^{N} n = \frac{N(N+1)}{2}",
    r"a^2 + b^2 = c^2",
    r"\nabla \cdot \vec{E} = \frac{\rho}{\varepsilon_0}",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_plain_ascii_letters() {
        for w in WORDS {
            assert!(w.len() >= 2 && w.len() <= 9, "word length: {w}");
            assert!(w.chars().all(|c| c.is_ascii_lowercase()), "not plain: {w}");
        }
    }

    #[test]
    fn words_are_unique() {
        let mut v: Vec<&str> = WORDS.to_vec();
        v.sort_unstable();
        let before = v.len();
        v.dedup();
        assert_eq!(before, v.len(), "duplicate word in WORDS");
    }
}
