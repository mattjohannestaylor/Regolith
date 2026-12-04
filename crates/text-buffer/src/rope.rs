//! Chunked text storage with a line index, grapheme and word queries.
//!
//! The text is held as a list of chunks of at most about 4 KiB each, so a large note is never one
//! contiguous string and an edit only rebuilds the chunks it touches (REQ-BUF-1). The line index is
//! spliced in place for the lines an edit changes; the whole index is scanned only when the text is
//! built, so a keystroke does not walk a 5 MB note (REQ-ED-14, D228).

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

use crate::contract::{TextChunk, TextSource};

/// Largest chunk the splitter aims for, in bytes.
const MAX_CHUNK: usize = 4096;
/// Below this size an edited chunk is merged with a neighbour.
const MIN_CHUNK: usize = 1024;

/// The text of one version. Cloning copies the chunk list (cheap `Arc` clones) and shares the
/// line index.
#[derive(Clone, Debug)]
pub(crate) struct Text {
    chunks: Vec<Arc<str>>,
    /// Byte offset of the first byte of each chunk.
    starts: Vec<usize>,
    len: usize,
    /// Byte offset where each line starts. Always has at least one entry (0).
    line_starts: Arc<Vec<usize>>,
}

fn split_pieces(s: &str) -> Vec<Arc<str>> {
    let mut out = Vec::new();
    if s.is_empty() {
        return out;
    }
    let n = s.len().div_ceil(MAX_CHUNK);
    let target = s.len().div_ceil(n);
    let mut pos = 0;
    while pos < s.len() {
        let mut end = (pos + target).min(s.len());
        while !s.is_char_boundary(end) {
            end += 1;
        }
        out.push(Arc::from(&s[pos..end]));
        pos = end;
    }
    out
}

impl Text {
    /// Build from a string.
    pub(crate) fn new(s: &str) -> Text {
        let mut t = Text {
            chunks: split_pieces(s),
            starts: Vec::new(),
            len: 0,
            line_starts: Arc::new(vec![0]),
        };
        t.refresh();
        t
    }

    /// Recompute chunk starts, the length and the line index.
    fn refresh(&mut self) {
        self.starts.clear();
        let mut pos = 0;
        let mut lines = vec![0usize];
        for chunk in &self.chunks {
            self.starts.push(pos);
            for (i, b) in chunk.bytes().enumerate() {
                if b == b'\n' {
                    lines.push(pos + i + 1);
                }
            }
            pos += chunk.len();
        }
        self.len = pos;
        self.line_starts = Arc::new(lines);
    }

    /// The chunk index and the offset inside it for `offset <= len`.
    fn locate(&self, offset: usize) -> (usize, usize) {
        if self.chunks.is_empty() {
            return (0, 0);
        }
        if offset >= self.len {
            let last = self.chunks.len() - 1;
            return (last, self.chunks[last].len());
        }
        let idx = self.starts.partition_point(|&s| s <= offset) - 1;
        (idx, offset - self.starts[idx])
    }

    /// Replace `range` by `insert` without refreshing the indexes. The range must be valid.
    fn replace_raw(&mut self, range: Range<usize>, insert: &str) {
        if self.chunks.is_empty() {
            self.chunks = split_pieces(insert);
            self.refresh_offsets_only();
            return;
        }
        let (i, rs) = self.locate(range.start);
        let (j, re) = self.locate(range.end);
        let mut s = String::with_capacity(rs + insert.len() + 16);
        s.push_str(&self.chunks[i][..rs]);
        s.push_str(insert);
        s.push_str(&self.chunks[j][re..]);
        let mut lo = i;
        let mut hi = j + 1;
        if s.len() < MIN_CHUNK {
            if lo > 0 {
                let mut merged = String::from(&*self.chunks[lo - 1]);
                merged.push_str(&s);
                s = merged;
                lo -= 1;
            } else if hi < self.chunks.len() {
                s.push_str(&self.chunks[hi]);
                hi += 1;
            }
        }
        self.chunks.splice(lo..hi, split_pieces(&s));
        // Offsets must be current before the next (earlier) change is located.
        self.refresh_offsets_only();
    }

    /// Recompute `starts` and `len` (not the line index).
    fn refresh_offsets_only(&mut self) {
        self.starts.clear();
        let mut pos = 0;
        for chunk in &self.chunks {
            self.starts.push(pos);
            pos += chunk.len();
        }
        self.len = pos;
    }

    /// Update the line index for one replacement without rescanning the text (REQ-ED-14). `before`
    /// is the byte preceding `range.start` in the old text, or `None` at the start.
    fn splice_line_starts(
        lines: &mut Vec<usize>,
        range: Range<usize>,
        insert: &str,
        before: Option<u8>,
    ) {
        let lo = lines.partition_point(|&s| s < range.start);
        // A line start at `range.end` maps onto the junction: when the inserted text ends in a break
        // the new start is added below, and when it does not the old start is no longer a line start.
        let mut hi = lines.partition_point(|&s| s < range.end);
        if lines.get(hi) == Some(&range.end) {
            hi += 1;
        }
        let mut fresh: Vec<usize> = Vec::with_capacity(2);
        if range.start == 0 || before == Some(b'\n') {
            fresh.push(range.start);
        }
        for (i, b) in insert.bytes().enumerate() {
            if b == b'\n' {
                fresh.push(range.start + i + 1);
            }
        }
        let delta = insert.len() as isize - (range.end - range.start) as isize;
        let added = fresh.len();
        lines.splice(lo..hi, fresh);
        for s in &mut lines[lo + added..] {
            *s = (*s as isize + delta).max(0) as usize;
        }
    }

    /// Apply changes given in coordinates of the current text, sorted and not overlapping. The
    /// caller has validated them.
    pub(crate) fn apply_changes(&mut self, changes: &[(Range<usize>, &str)]) {
        for (range, insert) in changes.iter().rev() {
            // The byte before the edit decides whether its start begins a line; read it before the
            // bytes change. `starts` is current because the previous change refreshed it.
            let before = if range.start == 0 {
                None
            } else {
                Some(self.byte_at(range.start - 1))
            };
            let lines = Arc::make_mut(&mut self.line_starts);
            Self::splice_line_starts(lines, range.clone(), insert, before);
            self.replace_raw(range.clone(), insert);
        }
        self.refresh_offsets_only();
    }

    /// The whole text as one string.
    pub(crate) fn to_string_all(&self) -> String {
        let mut s = String::with_capacity(self.len);
        for chunk in &self.chunks {
            s.push_str(chunk);
        }
        s
    }

    fn byte_at(&self, offset: usize) -> u8 {
        let chunk = self.chunk_at(offset);
        chunk.text.as_bytes()[offset - chunk.start]
    }

    fn floor_boundary(&self, offset: usize) -> usize {
        let mut o = offset.min(self.len);
        while o > 0 && !self.is_char_boundary(o) {
            o -= 1;
        }
        o
    }

    fn provide_pre_context(&self, cursor: &mut GraphemeCursor, n: usize) {
        let ctx = self.chunk_at(n - 1);
        cursor.provide_context(&ctx.text[..n - ctx.start], ctx.start);
    }

    /// Segments of line `line` (without its break) as `(range, is_word)`, in buffer offsets.
    fn word_segments(&self, line: usize) -> Vec<(Range<usize>, bool)> {
        let lr = self.line_range(line);
        let text = self.slice(lr.clone());
        text.split_word_bound_indices()
            .map(|(i, seg)| {
                let start = lr.start + i;
                (
                    start..start + seg.len(),
                    seg.chars().any(char::is_alphanumeric),
                )
            })
            .collect()
    }
}

impl TextSource for Text {
    fn len_bytes(&self) -> usize {
        self.len
    }

    fn chunk_at(&self, offset: usize) -> TextChunk<'_> {
        if offset >= self.len {
            return TextChunk {
                text: "",
                start: self.len,
            };
        }
        let idx = self.starts.partition_point(|&s| s <= offset) - 1;
        TextChunk {
            text: &self.chunks[idx],
            start: self.starts[idx],
        }
    }

    fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        let end = range.end.min(self.len);
        let start = range.start.min(end);
        if start == end {
            return Cow::Borrowed("");
        }
        let first = self.chunk_at(start);
        if end <= first.start + first.text.len() {
            return Cow::Borrowed(&first.text[start - first.start..end - first.start]);
        }
        let mut out = String::with_capacity(end - start);
        let mut at = start;
        while at < end {
            let chunk = self.chunk_at(at);
            let stop = (chunk.start + chunk.text.len()).min(end);
            out.push_str(&chunk.text[at - chunk.start..stop - chunk.start]);
            at = stop;
        }
        Cow::Owned(out)
    }

    fn len_lines(&self) -> usize {
        self.line_starts.len()
    }

    fn line_range(&self, line: usize) -> Range<usize> {
        let with_break = self.line_range_with_break(line);
        let start = with_break.start;
        let mut end = with_break.end;
        if line + 1 < self.line_starts.len() {
            // The line ends in "\n" or "\r\n".
            end -= 1;
            if end > start && self.byte_at(end - 1) == b'\r' {
                end -= 1;
            }
        }
        start..end
    }

    fn line_range_with_break(&self, line: usize) -> Range<usize> {
        let last = self.line_starts.len() - 1;
        let line = line.min(last);
        let start = self.line_starts[line];
        let end = if line < last {
            self.line_starts[line + 1]
        } else {
            self.len
        };
        start..end
    }

    fn line_of_offset(&self, offset: usize) -> usize {
        let offset = offset.min(self.len);
        self.line_starts.partition_point(|&s| s <= offset) - 1
    }

    fn is_char_boundary(&self, offset: usize) -> bool {
        if offset == self.len {
            return true;
        }
        if offset > self.len {
            return false;
        }
        (self.byte_at(offset) & 0xC0) != 0x80
    }

    fn is_grapheme_boundary(&self, offset: usize) -> bool {
        if offset == 0 || offset == self.len {
            return true;
        }
        if offset > self.len || !self.is_char_boundary(offset) {
            return false;
        }
        let mut cursor = GraphemeCursor::new(offset, self.len, true);
        let chunk = self.chunk_at(offset);
        loop {
            match cursor.is_boundary(chunk.text, chunk.start) {
                Ok(b) => return b,
                Err(GraphemeIncomplete::PreContext(n)) => {
                    self.provide_pre_context(&mut cursor, n);
                }
                Err(_) => return false,
            }
        }
    }

    fn prev_grapheme_boundary(&self, offset: usize) -> usize {
        let offset = self.floor_boundary(offset);
        if offset == 0 {
            return 0;
        }
        let mut cursor = GraphemeCursor::new(offset, self.len, true);
        let mut chunk = self.chunk_at(offset - 1);
        loop {
            match cursor.prev_boundary(chunk.text, chunk.start) {
                Ok(Some(n)) => return n,
                Ok(None) => return 0,
                Err(GraphemeIncomplete::PrevChunk) => {
                    if chunk.start == 0 {
                        return 0;
                    }
                    chunk = self.chunk_at(chunk.start - 1);
                }
                Err(GraphemeIncomplete::PreContext(n)) => {
                    self.provide_pre_context(&mut cursor, n);
                }
                Err(_) => return 0,
            }
        }
    }

    fn next_grapheme_boundary(&self, offset: usize) -> usize {
        if offset >= self.len {
            return self.len;
        }
        let offset = self.floor_boundary(offset);
        let mut cursor = GraphemeCursor::new(offset, self.len, true);
        let mut chunk = self.chunk_at(offset);
        loop {
            match cursor.next_boundary(chunk.text, chunk.start) {
                Ok(Some(n)) => return n,
                Ok(None) => return self.len,
                Err(GraphemeIncomplete::NextChunk) => {
                    chunk = self.chunk_at(chunk.start + chunk.text.len());
                }
                Err(GraphemeIncomplete::PreContext(n)) => {
                    self.provide_pre_context(&mut cursor, n);
                }
                Err(_) => return self.len,
            }
        }
    }

    fn prev_word_boundary(&self, offset: usize) -> usize {
        let offset = offset.min(self.len);
        let line = self.line_of_offset(offset);
        let lr = self.line_range(line);
        if offset <= lr.start {
            // At the start of a line: go to the end of the previous line.
            return if line == 0 {
                0
            } else {
                self.line_range(line - 1).end
            };
        }
        let found = self
            .word_segments(line)
            .into_iter()
            .rev()
            .find(|(r, is_word)| *is_word && r.start < offset);
        match found {
            Some((r, _)) => r.start,
            None => lr.start,
        }
    }

    fn next_word_boundary(&self, offset: usize) -> usize {
        let offset = offset.min(self.len);
        let line = self.line_of_offset(offset);
        let lr = self.line_range(line);
        if offset >= lr.end {
            // At the end of a line: step over its break (or stay at the end of the text).
            return self.line_range_with_break(line).end.max(offset);
        }
        let found = self
            .word_segments(line)
            .into_iter()
            .find(|(r, is_word)| *is_word && r.end > offset);
        match found {
            Some((r, _)) => r.end,
            None => lr.end,
        }
    }

    fn word_range_at(&self, offset: usize) -> Range<usize> {
        let offset = offset.min(self.len);
        let line = self.line_of_offset(offset);
        let segments = self.word_segments(line);
        // A word that contains the offset, or that ends exactly at it.
        let containing = segments
            .iter()
            .find(|(r, is_word)| *is_word && r.start <= offset && offset < r.end);
        if let Some((r, _)) = containing {
            return r.clone();
        }
        let ending = segments
            .iter()
            .find(|(r, is_word)| *is_word && r.end == offset);
        match ending {
            Some((r, _)) => r.clone(),
            None => offset..offset,
        }
    }
}
