//! What a one-line text box answers (D121). Headless, so it is tested without a window.

/// The text of a one-line box: any line break, from typing or from pasting several lines, is a space. Nothing else is
/// changed, so a query keeps the spaces the person typed; the caller trims it when it needs to.
pub fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if matches!(c, '\n' | '\r') { ' ' } else { c })
        .collect()
}
