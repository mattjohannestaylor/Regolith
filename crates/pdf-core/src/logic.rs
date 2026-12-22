//! Viewer arithmetic, text-layer geometry, PDF links, quotes and the annotation sidecar.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::contract::{
    Annotation, AnnotationKind, FitMode, PageCache, PageImage, PageKey, PageLink, PdfError,
    PdfLink, RectF, TextRun,
};
use crate::json::{self, Json, quote};

pub(crate) fn visible(
    heights: &[f32],
    gap: f32,
    scroll_top: f32,
    viewport: f32,
    overscan: usize,
) -> Range<usize> {
    let n = heights.len();
    let mut top = 0.0f32;
    let (mut first, mut last): (Option<usize>, Option<usize>) = (None, None);
    for (i, h) in heights.iter().enumerate() {
        let bottom = top + h;
        if bottom > scroll_top && top < scroll_top + viewport {
            first.get_or_insert(i);
            last = Some(i);
        }
        if top >= scroll_top + viewport {
            break;
        }
        top = bottom + gap;
    }
    match (first, last) {
        (Some(f), Some(l)) => f.saturating_sub(overscan)..(l + 1 + overscan).min(n),
        _ => n.saturating_sub(overscan)..n,
    }
}

pub(crate) fn fit(pw: f32, ph: f32, vw: f32, vh: f32, mode: FitMode) -> f32 {
    match mode {
        FitMode::Width => vw / pw,
        FitMode::Page => (vw / pw).min(vh / ph),
    }
}

struct Lru {
    capacity: usize,
    /// Oldest first.
    entries: Vec<(PageKey, PageImage)>,
    bytes: usize,
}

pub(crate) fn new_cache(capacity: usize) -> Box<dyn PageCache> {
    Box::new(Lru {
        capacity,
        entries: Vec::new(),
        bytes: 0,
    })
}

impl PageCache for Lru {
    fn put(&mut self, key: PageKey, image: PageImage) {
        let size = image.rgba.len();
        if size > self.capacity {
            return;
        }
        if let Some(i) = self.entries.iter().position(|(k, _)| *k == key) {
            let (_, old) = self.entries.remove(i);
            self.bytes -= old.rgba.len();
        }
        while self.bytes + size > self.capacity && !self.entries.is_empty() {
            let (_, old) = self.entries.remove(0);
            self.bytes -= old.rgba.len();
        }
        self.bytes += size;
        self.entries.push((key, image));
    }

    fn get(&mut self, key: PageKey) -> Option<&PageImage> {
        let i = self.entries.iter().position(|(k, _)| *k == key)?;
        let entry = self.entries.remove(i);
        self.entries.push(entry);
        self.entries.last().map(|(_, img)| img)
    }

    fn contains(&self, key: PageKey) -> bool {
        self.entries.iter().any(|(k, _)| *k == key)
    }

    fn bytes(&self) -> usize {
        self.bytes
    }

    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Where the character at `index` of a run of `len` characters begins; the end of the run at `len`.
fn edge(run: &TextRun, len: usize, index: usize) -> f32 {
    let right = run.rect.x + run.rect.width;
    if index == 0 {
        run.rect.x
    } else if index >= len {
        right
    } else if run.ends.len() == len {
        run.ends[index - 1].clamp(run.rect.x, right.max(run.rect.x))
    } else {
        run.rect.x + run.rect.width / len as f32 * index as f32
    }
}

pub(crate) fn selection(runs: &[TextRun], range: Range<usize>) -> Vec<RectF> {
    if range.start >= range.end {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut offset = 0usize;
    for run in runs {
        let len = run.text.chars().count();
        let (s, e) = (offset, offset + len);
        offset = e;
        let (a, b) = (range.start.max(s), range.end.min(e));
        if a >= b || len == 0 {
            continue;
        }
        if a == s && b == e {
            out.push(run.rect);
        } else {
            let left = edge(run, len, a - s);
            out.push(RectF {
                x: left,
                y: run.rect.y,
                width: (edge(run, len, b - s) - left).max(0.0),
                height: run.rect.height,
            });
        }
    }
    out
}

/// The caret position nearest to a point of the page: a character offset into the concatenated texts of the runs,
/// for a point in points from the top left (REQ-PDF-2). The run the point is level with is used; when none is, the
/// nearest line, and on a line the nearest edge of a character. `None` when the page has no text.
pub(crate) fn caret_at(runs: &[TextRun], x: f32, y: f32) -> Option<usize> {
    // (vertical distance, horizontal distance, offset of the run's first character, the run, its length)
    let mut best: Option<(f32, f32, usize, &TextRun, usize)> = None;
    let mut offset = 0usize;
    for run in runs {
        let len = run.text.chars().count();
        if len > 0 {
            let top = run.rect.y;
            let bottom = run.rect.y + run.rect.height;
            let dy = if y < top {
                top - y
            } else if y > bottom {
                y - bottom
            } else {
                0.0
            };
            let left = run.rect.x;
            let right = run.rect.x + run.rect.width;
            let dx = if x < left {
                left - x
            } else if x > right {
                x - right
            } else {
                0.0
            };
            let better = match &best {
                None => true,
                Some((best_dy, best_dx, ..)) => dy < *best_dy || (dy == *best_dy && dx < *best_dx),
            };
            if better {
                best = Some((dy, dx, offset, run, len));
            }
        }
        offset += len;
    }
    let (_, _, start, run, len) = best?;
    // Past a character once the point is beyond its middle.
    let index = (0..len)
        .take_while(|&i| {
            run.rect.width > 0.0 && x >= (edge(run, len, i) + edge(run, len, i + 1)) / 2.0
        })
        .count();
    Some(start + index)
}

/// The text of a character range of the runs, as it is copied (REQ-PDF-2): a line break where the next run starts
/// below the middle of the one before it, a space where it is on the same line.
pub(crate) fn selected_text(runs: &[TextRun], range: Range<usize>) -> String {
    if range.start >= range.end {
        return String::new();
    }
    let mut out = String::new();
    let mut offset = 0usize;
    let mut previous: Option<&TextRun> = None;
    for run in runs {
        let len = run.text.chars().count();
        let (s, e) = (offset, offset + len);
        offset = e;
        let (a, b) = (range.start.max(s), range.end.min(e));
        if a >= b || len == 0 {
            continue;
        }
        if let Some(prev) = previous {
            if run.rect.y > prev.rect.y + prev.rect.height * 0.5 {
                out.push('\n');
            } else {
                out.push(' ');
            }
        }
        out.extend(run.text.chars().skip(a - s).take(b - a));
        previous = Some(run);
    }
    out
}

/// The link whose rectangle holds a point of the page, in points from the top left (REQ-PDF-2).
pub(crate) fn link_at(links: &[PageLink], x: f32, y: f32) -> Option<&PageLink> {
    links.iter().find(|link| {
        let rect = match link {
            PageLink::Internal { rect, .. } | PageLink::External { rect, .. } => rect,
        };
        x >= rect.x && x <= rect.x + rect.width && y >= rect.y && y <= rect.y + rect.height
    })
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

pub(crate) fn find(runs: &[TextRun], query: &str) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.chars().map(lower).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut offset = 0usize;
    for run in runs {
        let hay: Vec<char> = run.text.chars().map(lower).collect();
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            if hay[i..i + needle.len()] == needle[..] {
                out.push(offset + i..offset + i + needle.len());
                i += needle.len();
            } else {
                i += 1;
            }
        }
        offset += hay.len();
    }
    out
}

pub(crate) fn parse_link(text: &str) -> Option<PdfLink> {
    let (embed, rest) = match text.strip_prefix('!') {
        Some(r) => (true, r),
        None => (false, text),
    };
    let inner = rest.strip_prefix("[[")?.strip_suffix("]]")?;
    let (target, label) = match inner.split_once('|') {
        Some((t, l)) => (t, Some(l)),
        None => (inner, None),
    };
    let (file, params) = match target.split_once('#') {
        Some((f, p)) => (f, p),
        None => (target, ""),
    };
    if !file.to_lowercase().ends_with(".pdf") {
        return None;
    }
    let mut page = None;
    let mut annot = None;
    for param in params.split('&') {
        match param.split_once('=') {
            Some(("page", v)) => page = v.parse::<u32>().ok().filter(|p| *p >= 1),
            Some(("annot", v)) if !v.is_empty() => annot = Some(v.to_string()),
            _ => {}
        }
    }
    Some(PdfLink {
        file: file.to_string(),
        page,
        annot,
        label: label.filter(|l| !l.is_empty()).map(str::to_string),
        embed,
    })
}

pub(crate) fn format_link(file: &str, page: u32, embed: bool) -> String {
    format!("{}[[{file}#page={page}]]", if embed { "!" } else { "" })
}

pub(crate) fn quote_text(text: &str, file: &str, page: u32, annotation_id: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if line.is_empty() {
            out.push_str(">\n");
        } else {
            out.push_str(&format!("> {line}\n"));
        }
    }
    let name = file.rsplit('/').next().unwrap_or(file);
    let stem = name
        .strip_suffix(".pdf")
        .or_else(|| name.strip_suffix(".PDF"))
        .unwrap_or(name);
    out.push_str(&format!(
        "\n[[{file}#annot={annotation_id}|{stem}, p. {page}]]\n"
    ));
    out
}

pub(crate) fn group(references: &[(String, PdfLink)]) -> Vec<(Option<u32>, Vec<String>)> {
    let mut map: BTreeMap<Option<u32>, BTreeSet<String>> = BTreeMap::new();
    for (note, link) in references {
        map.entry(link.page).or_default().insert(note.clone());
    }
    map.into_iter()
        .map(|(p, notes)| (p, notes.into_iter().collect()))
        .collect()
}

pub(crate) fn next_id(existing: &[Annotation]) -> String {
    // Parsed wide and added saturating: a hand-written sidecar carrying `a18446744073709551615`
    // must neither overflow-wrap to a colliding `a0` nor panic, in a debug build either.
    let max = existing
        .iter()
        .filter_map(|a| a.id.strip_prefix('a'))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|n| n.parse::<u128>().ok())
        .max()
        .unwrap_or(0);
    match max.checked_add(1) {
        Some(n) => format!("a{n}"),
        // u128::MAX itself is taken: the next decimal is 2^128, which no longer parses
        // as u128 on a later pass and is simply ignored there — still collision-free.
        None => "a340282366920938463463374607431768211456".to_string(),
    }
}

fn num(v: f32) -> String {
    format!("{v:?}")
}

fn rect_json(r: &RectF) -> String {
    format!(
        "{{\"x\": {}, \"y\": {}, \"width\": {}, \"height\": {}}}",
        num(r.x),
        num(r.y),
        num(r.width),
        num(r.height)
    )
}

pub(crate) fn to_json(annotations: &[Annotation]) -> String {
    let mut out = String::from("{\n  \"version\": 1,\n  \"annotations\": [");
    for (i, a) in annotations.iter().enumerate() {
        out.push_str(if i == 0 { "\n    {" } else { ",\n    {" });
        out.push_str(&format!("\"id\": {}, \"page\": {}, ", quote(&a.id), a.page));
        match &a.kind {
            AnnotationKind::TextHighlight { rects } => {
                let items: Vec<String> = rects.iter().map(rect_json).collect();
                out.push_str(&format!(
                    "\"kind\": \"text\", \"rects\": [{}], ",
                    items.join(", ")
                ));
            }
            AnnotationKind::AreaHighlight { rect } => {
                out.push_str(&format!(
                    "\"kind\": \"area\", \"rect\": {}, ",
                    rect_json(rect)
                ));
            }
        }
        out.push_str(&format!("\"color\": {}", quote(&a.color)));
        if let Some(n) = &a.note {
            out.push_str(&format!(", \"note\": {}", quote(n)));
        }
        if let Some(q) = &a.quote {
            out.push_str(&format!(", \"quote\": {}", quote(q)));
        }
        out.push('}');
    }
    out.push_str(if annotations.is_empty() {
        "]\n}\n"
    } else {
        "\n  ]\n}\n"
    });
    out
}

fn damaged(msg: &str) -> PdfError {
    PdfError::Damaged(format!("annotations: {msg}"))
}

fn rect_from(v: &Json) -> Result<RectF, PdfError> {
    let n = |k: &str| match v.get(k) {
        Some(Json::Num(x)) => Ok(*x as f32),
        _ => Err(damaged("a rectangle needs x, y, width and height")),
    };
    Ok(RectF {
        x: n("x")?,
        y: n("y")?,
        width: n("width")?,
        height: n("height")?,
    })
}

pub(crate) fn from_json(text: &str) -> Result<Vec<Annotation>, PdfError> {
    let root = json::parse(text).map_err(|e| damaged(&e))?;
    match root.get("version") {
        Some(Json::Num(v)) if *v == 1.0 => {}
        Some(Json::Num(v)) if *v > 1.0 => {
            return Err(PdfError::Unsupported(format!(
                "annotation file version {v}"
            )));
        }
        _ => return Err(damaged("no valid version")),
    }
    let Some(Json::Arr(items)) = root.get("annotations") else {
        return Err(damaged("no annotations list"));
    };
    let mut out = Vec::new();
    for item in items {
        let id = match item.get("id") {
            Some(Json::Str(s)) => s.clone(),
            _ => return Err(damaged("an annotation needs an id")),
        };
        let page = match item.get("page") {
            Some(Json::Num(n)) if *n >= 0.0 => *n as u32,
            _ => return Err(damaged("an annotation needs a page")),
        };
        let kind = match item.get("kind") {
            Some(Json::Str(k)) if k == "text" => match item.get("rects") {
                Some(Json::Arr(rs)) => AnnotationKind::TextHighlight {
                    rects: rs.iter().map(rect_from).collect::<Result<_, _>>()?,
                },
                _ => return Err(damaged("a text highlight needs rects")),
            },
            Some(Json::Str(k)) if k == "area" => AnnotationKind::AreaHighlight {
                rect: rect_from(
                    item.get("rect")
                        .ok_or_else(|| damaged("an area highlight needs a rect"))?,
                )?,
            },
            _ => return Err(damaged("unknown annotation kind")),
        };
        let color = match item.get("color") {
            Some(Json::Str(s)) => s.clone(),
            _ => return Err(damaged("an annotation needs a color")),
        };
        let opt = |k: &str| match item.get(k) {
            Some(Json::Str(s)) => Some(s.clone()),
            _ => None,
        };
        out.push(Annotation {
            id,
            page,
            kind,
            color,
            note: opt("note"),
            quote: opt("quote"),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_in_view_with_overscan() {
        let ten = vec![100.0_f32; 10];
        assert_eq!(visible(&ten, 10.0, 250.0, 200.0, 0), 2..5);
        assert_eq!(visible(&ten, 10.0, 900.0, 400.0, 3), 5..10);
    }

    #[test]
    fn links_parse_and_format() {
        let l = parse_link("[[file.pdf#page=3&selection=1,0,2,5|a quote]]").expect("link");
        assert_eq!((l.page, l.label.as_deref()), (Some(3), Some("a quote")));
        assert_eq!(format_link("a b.pdf", 2, true), "![[a b.pdf#page=2]]");
        assert!(parse_link("[[note.md#page=3]]").is_none());
    }

    #[test]
    fn the_next_annotation_id_never_wraps_onto_an_existing_one() {
        let mut annotation = Annotation {
            id: "a18446744073709551615".to_string(),
            page: 1,
            kind: AnnotationKind::AreaHighlight {
                rect: RectF::default(),
            },
            color: "yellow".to_string(),
            note: None,
            quote: None,
        };
        assert_eq!(next_id(&[annotation.clone()]), "a18446744073709551616");
        annotation.id = format!("a{}", u128::MAX);
        assert_eq!(
            next_id(&[annotation.clone()]),
            "a340282366920938463463374607431768211456",
            "at u128::MAX the next id is 2^128 as a decimal, never the existing id itself"
        );
        annotation.id = "a999".to_string();
        assert_eq!(next_id(&[annotation]), "a1000");
    }

    #[test]
    fn the_cache_evicts_the_oldest() {
        let mut c = new_cache(200);
        let img = |n: usize| PageImage {
            width: 1,
            height: 1,
            rgba: vec![0; n],
        };
        let k = |p| PageKey {
            page: p,
            zoom_percent: 100,
        };
        c.put(k(1), img(100));
        c.put(k(2), img(100));
        c.put(k(3), img(100));
        assert!(!c.contains(k(1)) && c.contains(k(3)));
        assert_eq!(c.bytes(), 200);
    }
}
