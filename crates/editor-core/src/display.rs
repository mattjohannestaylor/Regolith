//! The display map: source lines turned into display lines of segments that tile the source
//! without gaps (INV-ED-4), and the mapping between source offsets and display positions (INV-ED-1).
//!
//! A display position is a line and a number of *units* before the caret: every displayed grapheme
//! is one unit, and so is each concealed range, inline box and block slot. A concealed range is a
//! unit with no width so that the two edges of a concealed marker stay different positions and both
//! can be caret-valid. The line break is not a unit.

use std::ops::Range;

use regolith_markdown_text_buffer::TextSnapshot;

use crate::contract::{
    Affinity, Decoration, DecorationKind, DisplayLine, DisplayMap, DisplayPosition, MarkStyle,
    Segment, WidgetId, WidgetKind,
};

pub(crate) struct DisplayMapImpl {
    snapshot: Box<dyn TextSnapshot>,
    lines: Vec<DisplayLine>,
    /// Where each line's content ends (before its line break).
    content_end: Vec<usize>,
}

fn range_of(segment: &Segment) -> &Range<usize> {
    match segment {
        Segment::Text { src_range, .. }
        | Segment::Substitution { src_range, .. }
        | Segment::InlineBox { src_range, .. }
        | Segment::Concealed { src_range }
        | Segment::BlockSlot { src_range, .. } => src_range,
    }
}

fn widget_id(range: &Range<usize>) -> WidgetId {
    WidgetId(((range.start as u64) << 24) ^ range.end as u64)
}

fn merge(style: &mut MarkStyle, other: &MarkStyle) {
    style.bold |= other.bold;
    style.italic |= other.italic;
    style.strikethrough |= other.strikethrough;
    style.underline |= other.underline;
    style.highlight |= other.highlight;
    style.code |= other.code;
}

/// A decoration that replaces or hides source.
// The widget kind rides along with each range so the display map can name what replaced the source
// when a consumer asks; nothing reads it yet.
#[allow(dead_code)]
#[derive(Clone, Debug)]
enum Special {
    Conceal(Range<usize>),
    Substitute(Range<usize>, String),
    Inline(Range<usize>, WidgetKind),
    Block(Range<usize>, WidgetKind),
}

impl Special {
    fn range(&self) -> &Range<usize> {
        match self {
            Special::Conceal(r)
            | Special::Substitute(r, _)
            | Special::Inline(r, _)
            | Special::Block(r, _) => r,
        }
    }
}

impl DisplayMapImpl {
    pub(crate) fn build(
        snapshot: Box<dyn TextSnapshot>,
        decorations: &[Decoration],
    ) -> DisplayMapImpl {
        let mut specials: Vec<Special> = Vec::new();
        let mut marks: Vec<(Range<usize>, MarkStyle)> = Vec::new();
        for d in decorations {
            match &d.kind {
                DecorationKind::Conceal { substitution: None } => {
                    specials.push(Special::Conceal(d.range.clone()))
                }
                DecorationKind::Conceal {
                    substitution: Some(t),
                } => specials.push(Special::Substitute(d.range.clone(), t.clone())),
                DecorationKind::InlineWidget(k) => {
                    specials.push(Special::Inline(d.range.clone(), k.clone()))
                }
                DecorationKind::BlockWidget(k) => {
                    specials.push(Special::Block(d.range.clone(), k.clone()))
                }
                DecorationKind::Fold => specials.push(Special::Conceal(d.range.clone())),
                DecorationKind::Mark(style) => marks.push((d.range.clone(), *style)),
                DecorationKind::LineStyle(_) | DecorationKind::Gutter => {}
            }
        }
        // Keep non-overlapping specials: earliest first, the larger one winning a tie.
        specials.sort_by(|a, b| {
            a.range()
                .start
                .cmp(&b.range().start)
                .then(b.range().end.cmp(&a.range().end))
        });
        let mut kept: Vec<Special> = Vec::new();
        for s in specials {
            if s.range().start >= s.range().end {
                continue;
            }
            if kept.last().is_none_or(|k| k.range().end <= s.range().start) {
                kept.push(s);
            }
        }

        let mut lines = Vec::new();
        let mut content_end = Vec::new();
        let n = snapshot.len_lines();
        for i in 0..n {
            let full = snapshot.line_range_with_break(i);
            let content = snapshot.line_range(i);
            let mut segments: Vec<Segment> = Vec::new();
            let mut at = full.start;
            for s in &kept {
                let r = s.range();
                if r.end <= full.start || r.start >= full.end {
                    continue;
                }
                let start = r.start.max(at).max(full.start);
                let end = r.end.min(full.end);
                if start >= end {
                    continue;
                }
                push_text(&*snapshot, &marks, at, start, &mut segments);
                let piece = start..end;
                let whole = piece == *r;
                match s {
                    Special::Conceal(_) => segments.push(Segment::Concealed { src_range: piece }),
                    Special::Substitute(_, text) if whole => segments.push(Segment::Substitution {
                        src_range: piece,
                        text: text.clone(),
                        style: MarkStyle::default(),
                    }),
                    Special::Inline(range, _) if whole => segments.push(Segment::InlineBox {
                        src_range: piece,
                        size: (16, 16),
                        widget: widget_id(range),
                    }),
                    Special::Block(range, _) if range.start >= full.start => {
                        let last = snapshot.line_of_offset(range.end.min(snapshot.len_bytes()));
                        segments.push(Segment::BlockSlot {
                            src_range: piece,
                            widget: widget_id(range),
                            height_hint: 24 * (last.saturating_sub(i) as u32 + 1),
                        });
                    }
                    _ => segments.push(Segment::Concealed { src_range: piece }),
                }
                at = end;
            }
            push_text(&*snapshot, &marks, at, full.end, &mut segments);
            // The line break is its own concealed piece.
            let mut tiled: Vec<Segment> = Vec::with_capacity(segments.len() + 1);
            for seg in segments {
                let r = range_of(&seg).clone();
                if r.start < content.end && r.end > content.end {
                    // A text piece that runs over the break is split at the break.
                    match seg {
                        Segment::Text { style, .. } => {
                            tiled.push(Segment::Text {
                                src_range: r.start..content.end,
                                style,
                            });
                            tiled.push(Segment::Concealed {
                                src_range: content.end..r.end,
                            });
                        }
                        other => tiled.push(other),
                    }
                } else if r.start >= content.end && r.start < r.end {
                    // Only the line break: it is never shown.
                    tiled.push(Segment::Concealed { src_range: r });
                } else {
                    tiled.push(seg);
                }
            }
            lines.push(DisplayLine {
                src_range: full.clone(),
                segments: tiled,
            });
            content_end.push(content.end);
        }
        DisplayMapImpl {
            snapshot,
            lines,
            content_end,
        }
    }

    fn graphemes(&self, range: &Range<usize>) -> usize {
        let mut count = 0;
        let mut at = range.start;
        while at < range.end {
            let next = self.snapshot.next_grapheme_boundary(at);
            if next <= at {
                break;
            }
            at = next;
            count += 1;
        }
        count
    }

    /// Units of a segment; the line break counts none.
    fn units(&self, line: usize, seg: &Segment) -> usize {
        let r = range_of(seg);
        if r.start >= self.content_end[line] && !matches!(seg, Segment::BlockSlot { .. }) {
            return 0;
        }
        match seg {
            Segment::Text { src_range, .. } => self.graphemes(src_range),
            Segment::Substitution { text, .. } => text_graphemes(text),
            Segment::InlineBox { .. } | Segment::Concealed { .. } | Segment::BlockSlot { .. } => 1,
        }
    }

    fn line_for(&self, offset: usize) -> usize {
        match self
            .lines
            .iter()
            .position(|l| l.src_range.start <= offset && offset < l.src_range.end)
        {
            Some(i) => i,
            None => self.lines.len().saturating_sub(1),
        }
    }
}

fn text_graphemes(text: &str) -> usize {
    // Substitution glyphs are single characters or short clusters; count chars that start a cluster.
    text.chars()
        .filter(|c| !is_extender(*c))
        .count()
        .max(usize::from(!text.is_empty()))
}

fn is_extender(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x200D | 0xFE00..=0xFE0F)
}

fn push_text(
    snapshot: &dyn TextSnapshot,
    marks: &[(Range<usize>, MarkStyle)],
    from: usize,
    to: usize,
    out: &mut Vec<Segment>,
) {
    if from >= to {
        return;
    }
    let _ = snapshot;
    // Split at mark boundaries so each piece has one style.
    let mut cuts: Vec<usize> = vec![from, to];
    for (r, _) in marks {
        for p in [r.start, r.end] {
            if p > from && p < to && snapshot.is_char_boundary(p) {
                cuts.push(p);
            }
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut style = MarkStyle::default();
        for (r, s) in marks {
            if r.start <= a && b <= r.end {
                merge(&mut style, s);
            }
        }
        out.push(Segment::Text {
            src_range: a..b,
            style,
        });
    }
}

impl DisplayMap for DisplayMapImpl {
    fn line_count(&self) -> usize {
        self.lines.len()
    }

    fn line(&self, index: usize) -> &DisplayLine {
        &self.lines[index.min(self.lines.len() - 1)]
    }

    fn src_to_display(&self, offset: usize, affinity: Affinity) -> DisplayPosition {
        let offset = offset.min(self.snapshot.len_bytes());
        let li = self.line_for(offset);
        let line = &self.lines[li];
        let mut cum = 0usize;
        for seg in &line.segments {
            let r = range_of(seg);
            let units = self.units(li, seg);
            if offset <= r.start {
                return DisplayPosition {
                    line: li,
                    column: cum,
                };
            }
            if offset >= r.end {
                cum += units;
                continue;
            }
            // Strictly inside the segment.
            let column = match seg {
                Segment::Text { .. } => {
                    let mut at = offset;
                    if !self.snapshot.is_grapheme_boundary(at) {
                        at = self.snapshot.prev_grapheme_boundary(at).max(r.start);
                    }
                    cum + self.graphemes(&(r.start..at.min(r.end)))
                }
                _ => match affinity {
                    Affinity::Upstream => cum,
                    Affinity::Downstream => cum + units,
                },
            };
            return DisplayPosition { line: li, column };
        }
        DisplayPosition {
            line: li,
            column: cum,
        }
    }

    fn display_to_src(&self, position: DisplayPosition) -> usize {
        let li = position.line.min(self.lines.len() - 1);
        let line = &self.lines[li];
        let mut cum = 0usize;
        for seg in &line.segments {
            let r = range_of(seg);
            let units = self.units(li, seg);
            if position.column <= cum {
                return r.start.min(self.content_end[li]);
            }
            if position.column >= cum + units {
                cum += units;
                continue;
            }
            // Inside a text segment: walk grapheme by grapheme.
            return match seg {
                Segment::Text { .. } => {
                    let mut at = r.start;
                    for _ in 0..position.column - cum {
                        let next = self.snapshot.next_grapheme_boundary(at);
                        if next <= at {
                            break;
                        }
                        at = next;
                    }
                    at.min(r.end)
                }
                _ => r.start,
            };
        }
        self.content_end[li]
    }

    fn is_caret_valid(&self, offset: usize) -> bool {
        if offset > self.snapshot.len_bytes() || !self.snapshot.is_char_boundary(offset) {
            return false;
        }
        let li = self.line_for(offset);
        let line = &self.lines[li];
        for seg in &line.segments {
            let r = range_of(seg);
            if r.start < offset && offset < r.end {
                return match seg {
                    Segment::Text { .. } => {
                        offset <= self.content_end[li] && self.snapshot.is_grapheme_boundary(offset)
                    }
                    _ => false,
                };
            }
        }
        self.snapshot.is_grapheme_boundary(offset)
    }

    fn snap_to_caret_valid(&self, offset: usize, affinity: Affinity) -> usize {
        let len = self.snapshot.len_bytes();
        let offset = offset.min(len);
        if self.is_caret_valid(offset) {
            return offset;
        }
        let li = self.line_for(offset);
        for seg in &self.lines[li].segments {
            let r = range_of(seg);
            if r.start < offset && offset < r.end && !matches!(seg, Segment::Text { .. }) {
                let candidate = match affinity {
                    Affinity::Upstream => r.start,
                    Affinity::Downstream => r.end,
                };
                if self.is_caret_valid(candidate) {
                    return candidate;
                }
            }
        }
        // A position inside a character or a cluster: the nearest boundary on the asked side.
        let mut at = offset;
        match affinity {
            Affinity::Upstream => {
                while at > 0 && !self.is_caret_valid(at) {
                    at -= 1;
                }
            }
            Affinity::Downstream => {
                while at < len && !self.is_caret_valid(at) {
                    at += 1;
                }
                while at > 0 && !self.is_caret_valid(at) {
                    at -= 1;
                }
            }
        }
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{DecorationSource, concealed_ranges};
    use regolith_markdown_text_buffer::open;

    fn map(text: &str, concealed: &[Range<usize>]) -> DisplayMapImpl {
        let buffer = open(text.as_bytes()).expect("utf-8");
        let decorations: Vec<Decoration> = concealed
            .iter()
            .map(|r| Decoration {
                range: r.clone(),
                kind: DecorationKind::Conceal { substitution: None },
                priority: 0,
                source: DecorationSource::Syntax,
            })
            .collect();
        assert_eq!(concealed_ranges(&decorations).len(), concealed.len());
        DisplayMapImpl::build(buffer.snapshot(), &decorations)
    }

    #[test]
    fn both_edges_of_a_concealed_marker_are_distinct_valid_positions() {
        let m = map("a **bold** b", &[2..4, 8..10]);
        assert!(m.is_caret_valid(2) && m.is_caret_valid(4) && !m.is_caret_valid(3));
        let p2 = m.src_to_display(2, Affinity::Upstream);
        let p4 = m.src_to_display(4, Affinity::Upstream);
        assert_ne!(p2, p4);
        assert_eq!(m.display_to_src(p2), 2);
        assert_eq!(m.display_to_src(p4), 4);
        assert_eq!(m.snap_to_caret_valid(3, Affinity::Upstream), 2);
        assert_eq!(m.snap_to_caret_valid(3, Affinity::Downstream), 4);
    }

    #[test]
    fn lines_tile_the_source() {
        let text = "one\r\ntwo\nthree";
        let m = map(text, &[]);
        let mut at = 0;
        for i in 0..m.line_count() {
            let line = m.line(i);
            assert_eq!(line.src_range.start, at);
            let mut s = line.src_range.start;
            for seg in &line.segments {
                assert_eq!(range_of(seg).start, s);
                s = range_of(seg).end;
            }
            assert_eq!(s, line.src_range.end);
            at = line.src_range.end;
        }
        assert_eq!(at, text.len());
    }
}
