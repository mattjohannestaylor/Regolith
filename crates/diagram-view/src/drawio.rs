//! Drawing a raw draw.io file (`.drawio`, or a `drawio` fence) as SVG (REQ-DGM-6, D360).
//!
//! The first page is drawn: boxes in their shapes and colours, labels, and the lines between them.
//! draw.io has hundreds of shapes; one that is not known here is drawn as a box with its label, so
//! nothing of the content is missing. Nothing is evaluated or fetched, and the file is never written.

use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;

use base64::Engine as _;
use quick_xml::events::{BytesStart, Event};

use crate::{DiagramError, attr, escape};

/// Most shapes and lines that are drawn; a larger file is refused rather than drawn in part.
const MAX_CELLS: usize = 20_000;
/// Most bytes one compressed page may unpack to.
const MAX_PAGE_BYTES: u64 = 16 * 1024 * 1024;
/// How deep groups may be nested. A deeper chain is a loop or an attack.
const MAX_DEPTH: usize = 64;
/// Room around the drawing.
const MARGIN: f64 = 12.0;
/// Average width of a letter, as a part of the font size.
const LETTER: f64 = 0.55;

type Point = (f64, f64);

#[derive(Clone, Debug, Default)]
struct Cell {
    id: String,
    parent: String,
    label: String,
    style: BTreeMap<String, String>,
    vertex: bool,
    edge: bool,
    source: String,
    target: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    /// The place is measured along a line or as a part of the parent, not in points.
    relative: bool,
    source_point: Option<Point>,
    target_point: Option<Point>,
    waypoints: Vec<Point>,
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn centre(&self) -> Point {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    fn at(&self, fx: f64, fy: f64) -> Point {
        (self.x + self.width * fx, self.y + self.height * fy)
    }

    /// Where the line from the centre to `to` leaves the box.
    fn border_towards(&self, to: Point) -> Point {
        let (cx, cy) = self.centre();
        let (dx, dy) = (to.0 - cx, to.1 - cy);
        if dx == 0.0 && dy == 0.0 {
            return (cx, cy);
        }
        let sx = if dx == 0.0 {
            f64::INFINITY
        } else {
            self.width / 2.0 / dx.abs()
        };
        let sy = if dy == 0.0 {
            f64::INFINITY
        } else {
            self.height / 2.0 / dy.abs()
        };
        let s = sx.min(sy).min(1.0);
        (cx + dx * s, cy + dy * s)
    }
}

/// The page to draw: the file itself, or the unpacked text of its first page.
fn first_page(xml: &str) -> Result<String, DiagramError> {
    let damaged = |what: &str| DiagramError::Damaged(what.to_string());
    let Some(at) = xml.find("<diagram") else {
        return Ok(xml.to_string());
    };
    let open = at
        + xml[at..]
            .find('>')
            .ok_or_else(|| damaged("unclosed page"))?;
    if xml[..open].ends_with('/') {
        return Ok(String::new());
    }
    let end = xml[open..]
        .find("</diagram")
        .map(|end| open + end)
        .ok_or_else(|| damaged("unclosed page"))?;
    let page = xml[open + 1..end].trim();
    if page.is_empty() || page.starts_with('<') {
        return Ok(page.to_string());
    }
    // A packed page: percent-encoded text, deflated, in base64.
    let packed: String = page.split_whitespace().collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(packed)
        .map_err(|_| damaged("a page that is neither XML nor packed XML"))?;
    let mut text = Vec::new();
    flate2::read::DeflateDecoder::new(bytes.as_slice())
        .take(MAX_PAGE_BYTES + 1)
        .read_to_end(&mut text)
        .map_err(|_| damaged("a packed page that does not unpack"))?;
    if text.len() as u64 > MAX_PAGE_BYTES {
        return Err(damaged("a packed page over 16 MB"));
    }
    Ok(percent_decoded(&text))
}

fn percent_decoded(text: &[u8]) -> String {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == b'%'
            && let (Some(high), Some(low)) = (
                text.get(i + 1).copied().and_then(hex),
                text.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(high * 16 + low);
            i += 3;
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `rounded=1;fillColor=#fff;ellipse` as names and values; a word alone names the shape.
fn style_of(text: &str) -> BTreeMap<String, String> {
    let mut style = BTreeMap::new();
    for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('=') {
            Some((key, value)) => style.insert(key.trim().to_string(), value.trim().to_string()),
            None => style.insert("shape".to_string(), part.to_string()),
        };
    }
    style
}

fn read_cells(xml: &str) -> Result<Vec<Cell>, DiagramError> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut cells: Vec<Cell> = Vec::new();
    // A cell with data of its own is wrapped in an element that carries its id and label.
    let mut wrapper: Option<(String, String)> = None;
    let mut buf = Vec::new();
    loop {
        // draw.io writes geometry as a self-closing `<mxGeometry .../>`, which quick-xml reports as
        // `Empty`, not `Start`.
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e) | Event::Empty(e)) => {
                let text = |name: &[u8]| attr(&e, name, &reader);
                match e.local_name().as_ref() {
                    b"object" | b"UserObject" => {
                        wrapper = Some((
                            text(b"id").unwrap_or_default(),
                            text(b"label").unwrap_or_default(),
                        ));
                    }
                    b"mxCell" => {
                        if cells.len() >= MAX_CELLS {
                            return Err(DiagramError::Render(format!(
                                "more than {MAX_CELLS} shapes"
                            )));
                        }
                        let (id, label) = wrapper.take().unwrap_or_default();
                        let is = |name: &[u8]| text(name).as_deref() == Some("1");
                        cells.push(Cell {
                            id: text(b"id").unwrap_or(id),
                            label: text(b"value").unwrap_or(label),
                            parent: text(b"parent").unwrap_or_default(),
                            style: style_of(&text(b"style").unwrap_or_default()),
                            vertex: is(b"vertex"),
                            edge: is(b"edge"),
                            source: text(b"source").unwrap_or_default(),
                            target: text(b"target").unwrap_or_default(),
                            ..Cell::default()
                        });
                    }
                    b"mxGeometry" => {
                        if let Some(cell) = cells.last_mut() {
                            cell.relative = text(b"relative").as_deref() == Some("1");
                            cell.x = number(&e, b"x", &reader).unwrap_or(0.0);
                            cell.y = number(&e, b"y", &reader).unwrap_or(0.0);
                            cell.width = number(&e, b"width", &reader).unwrap_or(0.0).max(0.0);
                            cell.height = number(&e, b"height", &reader).unwrap_or(0.0).max(0.0);
                        }
                    }
                    b"mxPoint" => {
                        if let Some(cell) = cells.last_mut() {
                            let point = (
                                number(&e, b"x", &reader).unwrap_or(0.0),
                                number(&e, b"y", &reader).unwrap_or(0.0),
                            );
                            match text(b"as").as_deref() {
                                Some("sourcePoint") => cell.source_point = Some(point),
                                Some("targetPoint") => cell.target_point = Some(point),
                                Some(_) => {}
                                None => cell.waypoints.push(point),
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => return Ok(cells),
            Err(e) => return Err(DiagramError::Damaged(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
}

fn number(e: &BytesStart<'_>, name: &[u8], reader: &quick_xml::Reader<&[u8]>) -> Option<f64> {
    attr(e, name, reader)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() < 1e7)
}

struct Page {
    cells: Vec<Cell>,
    by_id: HashMap<String, usize>,
}

impl Page {
    fn new(cells: Vec<Cell>) -> Self {
        let by_id = cells
            .iter()
            .enumerate()
            // A cell without an id is nobody's parent and no end of a line.
            .filter(|(_, cell)| !cell.id.is_empty())
            .map(|(i, cell)| (cell.id.clone(), i))
            .collect();
        Page { cells, by_id }
    }

    fn cell(&self, id: &str) -> Option<&Cell> {
        self.by_id.get(id).map(|i| &self.cells[*i])
    }

    /// Where the parent of a cell stands. Places are written relative to it.
    fn origin(&self, cell: &Cell) -> Point {
        let (mut x, mut y) = (0.0, 0.0);
        let mut parent = self.cell(&cell.parent);
        for _ in 0..MAX_DEPTH {
            let Some(p) = parent.filter(|p| p.vertex) else {
                break;
            };
            if p.relative {
                if let Some(over) = self.cell(&p.parent) {
                    x += p.x * over.width;
                    y += p.y * over.height;
                }
            } else {
                x += p.x;
                y += p.y;
            }
            parent = self.cell(&p.parent);
        }
        (x, y)
    }

    fn rect(&self, cell: &Cell) -> Rect {
        let (ox, oy) = self.origin(cell);
        let (x, y) = match self.cell(&cell.parent).filter(|p| p.vertex) {
            Some(p) if cell.relative => (cell.x * p.width, cell.y * p.height),
            _ => (cell.x, cell.y),
        };
        Rect {
            x: ox + x,
            y: oy + y,
            width: cell.width,
            height: cell.height,
        }
    }

    /// Hidden, or inside a group that is hidden or folded.
    fn hidden(&self, cell: &Cell) -> bool {
        let mut at = Some(cell);
        for _ in 0..MAX_DEPTH {
            let Some(c) = at else { return false };
            if c.style.get("visible").is_some_and(|v| v == "0") {
                return true;
            }
            at = self.cell(&c.parent);
        }
        true
    }

    /// The points of a line, from box to box.
    fn route(&self, edge: &Cell) -> Vec<Point> {
        let (ox, oy) = self.origin(edge);
        let shift = |p: Point| (p.0 + ox, p.1 + oy);
        let way: Vec<Point> = edge.waypoints.iter().copied().map(shift).collect();
        let end = |id: &str, free: Option<Point>| -> Option<(Option<Rect>, Point)> {
            match self.cell(id).filter(|c| c.vertex) {
                Some(cell) => {
                    let rect = self.rect(cell);
                    Some((Some(rect), rect.centre()))
                }
                None => free.map(|p| (None, shift(p))),
            }
        };
        let (Some((from, a)), Some((to, b))) = (
            end(&edge.source, edge.source_point),
            end(&edge.target, edge.target_point),
        ) else {
            return Vec::new();
        };
        let fixed = |rect: Option<Rect>, x: &str, y: &str| -> Option<Point> {
            let part = |key: &str| edge.style.get(key)?.parse::<f64>().ok();
            Some(rect?.at(part(x)?.clamp(0.0, 1.0), part(y)?.clamp(0.0, 1.0)))
        };
        let exit = fixed(from, "exitX", "exitY");
        let entry = fixed(to, "entryX", "entryY");
        let square = edge
            .style
            .get("edgeStyle")
            .is_some_and(|s| s.contains("rthogonal") || s.contains("elbow"));
        let mut middle = way;
        if middle.is_empty() && square {
            middle = corners(from, exit.unwrap_or(a), to, entry.unwrap_or(b));
        }
        let first = middle.first().copied().unwrap_or(entry.unwrap_or(b));
        let last = middle.last().copied().unwrap_or(exit.unwrap_or(a));
        let leave = |rect: Option<Rect>, centre: Point, towards: Point| match rect {
            // A square line leaves a side straight on when it can.
            Some(r) if square && towards.0 >= r.x && towards.0 <= r.x + r.width => {
                r.border_towards_vertical(towards)
            }
            Some(r) if square && towards.1 >= r.y && towards.1 <= r.y + r.height => {
                r.border_towards_horizontal(towards)
            }
            Some(r) => r.border_towards(towards),
            None => centre,
        };
        let start = exit.unwrap_or_else(|| leave(from, a, first));
        let stop = entry.unwrap_or_else(|| leave(to, b, last));
        let mut points = vec![start];
        points.extend(middle);
        points.push(stop);
        points.dedup_by(|a, b| (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5);
        points
    }
}

impl Rect {
    fn border_towards_vertical(&self, to: Point) -> Point {
        let y = if to.1 < self.centre().1 {
            self.y
        } else {
            self.y + self.height
        };
        (to.0, y)
    }

    fn border_towards_horizontal(&self, to: Point) -> Point {
        let x = if to.0 < self.centre().0 {
            self.x
        } else {
            self.x + self.width
        };
        (x, to.1)
    }
}

/// The corners of a square line without points of its own: straight when the boxes face each other,
/// else with one bend in the middle of the gap between them.
fn corners(from: Option<Rect>, a: Point, to: Option<Rect>, b: Point) -> Vec<Point> {
    let span = |r: Option<Rect>, p: Point| {
        r.map_or((p.0, p.0, p.1, p.1), |r| {
            (r.x, r.x + r.width, r.y, r.y + r.height)
        })
    };
    let (al, ar, at, ab) = span(from, a);
    let (bl, br, bt, bb) = span(to, b);
    if (a.0 - b.0).abs() < 0.5 || (a.1 - b.1).abs() < 0.5 {
        return Vec::new();
    }
    if ar <= bl || br <= al {
        let x = if ar <= bl {
            (ar + bl) / 2.0
        } else {
            (br + al) / 2.0
        };
        vec![(x, a.1), (x, b.1)]
    } else if ab <= bt || bb <= at {
        let y = if ab <= bt {
            (ab + bt) / 2.0
        } else {
            (bb + at) / 2.0
        };
        vec![(a.0, y), (b.0, y)]
    } else {
        Vec::new()
    }
}

/// A colour of the file: `#rgb` or `#rrggbb`. `None` for "none"; anything else is the default.
fn colour(style: &BTreeMap<String, String>, key: &str, default: &str) -> Option<String> {
    match style.get(key).map(String::as_str) {
        Some("none") => None,
        Some(c)
            if matches!(c.len(), 4 | 7)
                && c.starts_with('#')
                && c[1..].bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Some(c.to_string())
        }
        _ => Some(default.to_string()),
    }
}

fn value(style: &BTreeMap<String, String>, key: &str, default: f64) -> f64 {
    style
        .get(key)
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

fn is_on(style: &BTreeMap<String, String>, key: &str) -> bool {
    style.get(key).is_some_and(|v| v == "1")
}

/// The lines of a label. A label may be HTML: its breaks are kept, its other tags are not.
fn label_lines(cell: &Cell) -> Vec<String> {
    let mut text = cell.label.clone();
    if is_on(&cell.style, "html") {
        let mut plain = String::new();
        let mut rest = text.as_str();
        while let Some(open) = rest.find('<') {
            plain.push_str(&rest[..open]);
            let Some(close) = rest[open..].find('>') else {
                rest = &rest[open..];
                break;
            };
            let tag = rest[open + 1..open + close].to_ascii_lowercase();
            let name = tag
                .split(|c: char| c.is_whitespace() || c == '/')
                .find(|s| !s.is_empty())
                .unwrap_or("");
            let breaks = match name {
                "br" | "hr" => true,
                "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" => !plain.is_empty(),
                _ => false,
            };
            if breaks && (matches!(name, "br" | "hr") || !plain.ends_with('\n')) {
                plain.push('\n');
            }
            rest = &rest[open + close + 1..];
        }
        plain.push_str(rest);
        text = plain
            .replace("&nbsp;", " ")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&amp;", "&");
    }
    let mut lines: Vec<String> = text.lines().map(|l| l.trim().to_string()).collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// Break lines that are wider than `width` between words.
fn wrapped(lines: Vec<String>, width: f64, size: f64) -> Vec<String> {
    let most = ((width / (size * LETTER)) as usize).max(4);
    let mut out = Vec::new();
    for line in lines {
        let mut now = String::new();
        for word in line.split_whitespace() {
            if !now.is_empty() && now.chars().count() + 1 + word.chars().count() > most {
                out.push(std::mem::take(&mut now));
            }
            if !now.is_empty() {
                now.push(' ');
            }
            now.push_str(word);
        }
        out.push(now);
    }
    out
}

/// How far the drawing reaches.
#[derive(Clone, Copy, Debug)]
struct Extent {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Extent {
    fn add(&mut self, (x, y): Point) {
        self.left = self.left.min(x);
        self.top = self.top.min(y);
        self.right = self.right.max(x);
        self.bottom = self.bottom.max(y);
    }
}

fn text_lines(
    out: &mut String,
    lines: &[String],
    style: &BTreeMap<String, String>,
    size: f64,
    (x, middle): Point,
    anchor: &str,
) {
    let color = colour(style, "fontColor", "#000000").unwrap_or_else(|| "#000000".to_string());
    let face = value(style, "fontStyle", 0.0) as i64;
    let mut looks = String::new();
    if face & 1 != 0 {
        looks.push_str(" font-weight=\"bold\"");
    }
    if face & 2 != 0 {
        looks.push_str(" font-style=\"italic\"");
    }
    let step = size * 1.2;
    let first = middle - step * (lines.len() as f64 - 1.0) / 2.0 + size * 0.35;
    for (i, line) in lines.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
        out.push_str(&format!(
            "<text x=\"{x:.1}\" y=\"{:.1}\" font-size=\"{size}\" font-family=\"sans-serif\" text-anchor=\"{anchor}\" fill=\"{color}\"{looks}>{}</text>",
            first + step * i as f64,
            escape(line)
        ));
    }
}

fn draw_vertex(out: &mut String, cell: &Cell, rect: Rect, extent: &mut Extent) {
    let style = &cell.style;
    let shape = style.get("shape").map_or("", String::as_str);
    let Rect {
        x,
        y,
        width: w,
        height: h,
    } = rect;
    let size = value(style, "fontSize", 12.0).clamp(1.0, 400.0);
    let lane = shape == "swimlane";
    let bare = matches!(shape, "text" | "group" | "edgeLabel" | "image")
        || style.contains_key("group")
        || (w == 0.0 && h == 0.0);
    if !bare {
        let fill = colour(style, "fillColor", "#ffffff").unwrap_or_else(|| "none".to_string());
        let stroke = colour(style, "strokeColor", "#000000").unwrap_or_else(|| "none".to_string());
        let dash = if is_on(style, "dashed") {
            " stroke-dasharray=\"3 3\""
        } else {
            ""
        };
        let paint = format!(
            "fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{}\"{dash}",
            value(style, "strokeWidth", 1.0).clamp(0.0, 100.0)
        );
        let polygon = |points: &[Point]| {
            let points: Vec<String> = points
                .iter()
                .map(|(fx, fy)| format!("{:.1},{:.1}", x + w * fx, y + h * fy))
                .collect();
            format!("<polygon points=\"{}\" {paint}/>", points.join(" "))
        };
        out.push_str(&match shape {
            "ellipse" | "doubleEllipse" => format!(
                "<ellipse cx=\"{:.1}\" cy=\"{:.1}\" rx=\"{:.1}\" ry=\"{:.1}\" {paint}/>",
                x + w / 2.0,
                y + h / 2.0,
                w / 2.0,
                h / 2.0
            ),
            "rhombus" => polygon(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
            "triangle" => polygon(&[(0.0, 0.0), (1.0, 0.5), (0.0, 1.0)]),
            "hexagon" => polygon(&[
                (0.2, 0.0),
                (0.8, 0.0),
                (1.0, 0.5),
                (0.8, 1.0),
                (0.2, 1.0),
                (0.0, 0.5),
            ]),
            "parallelogram" => polygon(&[(0.2, 0.0), (1.0, 0.0), (0.8, 1.0), (0.0, 1.0)]),
            "cylinder" | "cylinder3" | "datastore" => {
                let cap = (h * 0.12).min(15.0);
                let (r, b) = (x + w, y + h - cap);
                let (rx, top) = (w / 2.0, y + cap);
                format!(
                    "<path d=\"M{x:.1} {top:.1} A{rx:.1} {cap:.1} 0 0 1 {r:.1} {top:.1} L{r:.1} {b:.1} A{rx:.1} {cap:.1} 0 0 1 {x:.1} {b:.1} Z M{x:.1} {top:.1} A{rx:.1} {cap:.1} 0 0 0 {r:.1} {top:.1}\" {paint}/>"
                )
            }
            _ => {
                let round = if is_on(style, "rounded") {
                    let part = value(style, "arcSize", 15.0).clamp(0.0, 50.0) / 100.0;
                    format!(" rx=\"{:.1}\"", w.min(h) * part)
                } else {
                    String::new()
                };
                format!(
                    "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"{round} {paint}/>"
                )
            }
        });
        if lane {
            let head = value(style, "startSize", 23.0).clamp(0.0, h);
            out.push_str(&format!(
                "<path d=\"M{x:.1} {0:.1} L{1:.1} {0:.1}\" fill=\"none\" stroke=\"{stroke}\"/>",
                y + head,
                x + w
            ));
        }
        extent.add((x, y));
        extent.add((x + w, y + h));
    }
    let mut lines = label_lines(cell);
    if lines.is_empty() {
        return;
    }
    if style.get("whiteSpace").is_some_and(|v| v == "wrap") && w > 0.0 {
        lines = wrapped(lines, w - 4.0, size);
    }
    let (at, anchor) = match style.get("align").map(String::as_str) {
        Some("left") => (x + 4.0, "start"),
        Some("right") => (x + w - 4.0, "end"),
        _ => (x + w / 2.0, "middle"),
    };
    let tall = lines.len() as f64 * size * 1.2;
    let middle = if lane {
        y + value(style, "startSize", 23.0).clamp(0.0, h) / 2.0
    } else {
        match (
            style.get("verticalLabelPosition").map(String::as_str),
            style.get("verticalAlign").map(String::as_str),
        ) {
            (Some("bottom"), _) => y + h + 4.0 + tall / 2.0,
            (Some("top"), _) => y - 4.0 - tall / 2.0,
            (_, Some("top")) => y + 4.0 + tall / 2.0,
            (_, Some("bottom")) => y + h - 4.0 - tall / 2.0,
            _ => y + h / 2.0,
        }
    };
    add_text_extent(extent, &lines, size, (at, middle), anchor);
    text_lines(out, &lines, style, size, (at, middle), anchor);
}

fn add_text_extent(
    extent: &mut Extent,
    lines: &[String],
    size: f64,
    (x, middle): Point,
    anchor: &str,
) {
    let wide = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f64 * size * LETTER;
    let left = match anchor {
        "start" => x,
        "end" => x - wide,
        _ => x - wide / 2.0,
    };
    let half = lines.len() as f64 * size * 0.6;
    extent.add((left, middle - half));
    extent.add((left + wide, middle + half));
}

/// The point at `part` of the length of a line, 0 to 1.
fn along(points: &[Point], part: f64) -> Point {
    let length = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1);
    let total: f64 = points.windows(2).map(|w| length(w[0], w[1])).sum();
    let mut left = total * part.clamp(0.0, 1.0);
    for w in points.windows(2) {
        let step = length(w[0], w[1]);
        if step >= left && step > 0.0 {
            let f = left / step;
            return (
                w[0].0 + (w[1].0 - w[0].0) * f,
                w[0].1 + (w[1].1 - w[0].1) * f,
            );
        }
        left -= step;
    }
    points.last().copied().unwrap_or((0.0, 0.0))
}

fn arrow_head(out: &mut String, from: Point, tip: Point, stroke: &str, hollow: bool) {
    let length = (tip.0 - from.0).hypot(tip.1 - from.1);
    if length < 0.5 {
        return;
    }
    let (ux, uy) = ((tip.0 - from.0) / length, (tip.1 - from.1) / length);
    let (bx, by) = (tip.0 - ux * 9.0, tip.1 - uy * 9.0);
    let fill = if hollow { "#ffffff" } else { stroke };
    out.push_str(&format!(
        "<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\" fill=\"{fill}\" stroke=\"{stroke}\"/>",
        tip.0,
        tip.1,
        bx - uy * 4.0,
        by + ux * 4.0,
        bx + uy * 4.0,
        by - ux * 4.0
    ));
}

fn draw_edge(out: &mut String, edge: &Cell, points: &[Point], extent: &mut Extent) {
    let [first, second, ..] = points else { return };
    let (last, before) = (points[points.len() - 1], points[points.len() - 2]);
    let style = &edge.style;
    let Some(stroke) = colour(style, "strokeColor", "#000000") else {
        return;
    };
    let dash = if is_on(style, "dashed") {
        " stroke-dasharray=\"3 3\""
    } else {
        ""
    };
    let pairs: Vec<String> = points
        .iter()
        .map(|(x, y)| format!("{x:.1},{y:.1}"))
        .collect();
    out.push_str(&format!(
        "<polyline points=\"{}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{}\"{dash}/>",
        pairs.join(" "),
        value(style, "strokeWidth", 1.0).clamp(0.0, 100.0)
    ));
    let head = |key: &str, default: &str| {
        let kind = style.get(key).map_or(default, String::as_str).to_string();
        (kind != "none").then(|| {
            style
                .get(&key.replace("Arrow", "Fill"))
                .is_some_and(|f| f == "0")
        })
    };
    if let Some(hollow) = head("endArrow", "classic") {
        arrow_head(out, before, last, &stroke, hollow);
    }
    if let Some(hollow) = head("startArrow", "none") {
        arrow_head(out, *second, *first, &stroke, hollow);
    }
    points.iter().for_each(|p| extent.add(*p));
}

/// A label on a line, on a patch of the paper's colour so the line does not run through the words.
fn draw_line_label(out: &mut String, label: &Cell, at: Point, extent: &mut Extent) {
    let lines = label_lines(label);
    if lines.is_empty() {
        return;
    }
    let size = value(&label.style, "fontSize", 11.0).clamp(1.0, 400.0);
    let wide = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f64 * size * LETTER;
    let tall = lines.len() as f64 * size * 1.2;
    let (l, t, r, b) = (
        at.0 - wide / 2.0 - 1.0,
        at.1 - tall / 2.0,
        at.0 + wide / 2.0 + 1.0,
        at.1 + tall / 2.0,
    );
    out.push_str(&format!(
        "<path d=\"M{l:.1} {t:.1} H{r:.1} V{b:.1} H{l:.1} Z\" fill=\"#ffffff\"/>"
    ));
    add_text_extent(extent, &lines, size, at, "middle");
    text_lines(out, &lines, &label.style, size, at, "middle");
}

/// Draw a raw draw.io file.
pub(crate) fn svg(xml: &str) -> Result<String, DiagramError> {
    if !xml.contains("</mx") {
        return Err(DiagramError::Damaged("unclosed diagram".to_string()));
    }
    let page = Page::new(read_cells(&first_page(xml)?)?);
    let mut extent = Extent {
        left: f64::INFINITY,
        top: f64::INFINITY,
        right: f64::NEG_INFINITY,
        bottom: f64::NEG_INFINITY,
    };
    let mut body = String::new();
    let mut labels = String::new();
    for cell in &page.cells {
        if (!cell.vertex && !cell.edge) || page.hidden(cell) {
            continue;
        }
        if cell.edge {
            let points = page.route(cell);
            draw_edge(&mut body, cell, &points, &mut extent);
            if points.len() > 1 {
                draw_line_label(&mut labels, cell, along(&points, 0.5), &mut extent);
            }
            continue;
        }
        match page.cell(&cell.parent).filter(|p| p.edge) {
            Some(edge) => {
                // -1 is the start of the line, 1 its end.
                let points = page.route(edge);
                if points.len() > 1 {
                    let at = along(&points, (cell.x + 1.0) / 2.0);
                    draw_line_label(&mut labels, cell, at, &mut extent);
                }
            }
            None => draw_vertex(&mut body, cell, page.rect(cell), &mut extent),
        }
    }
    body.push_str(&labels);
    let (x, y, width, height) = if extent.left.is_finite() {
        (
            extent.left - MARGIN,
            extent.top - MARGIN,
            (extent.right - extent.left + 2.0 * MARGIN).ceil(),
            (extent.bottom - extent.top + 2.0 * MARGIN).ceil(),
        )
    } else {
        (0.0, 0.0, 320.0, 180.0)
    };
    // draw.io's paper is white and its lines are black, whatever stands around the picture.
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" width=\"{width}\" height=\"{height}\"><path d=\"M0 0 H{width} V{height} H0 Z\" fill=\"#ffffff\"/><g transform=\"translate({:.1} {:.1})\">{body}</g></svg>",
        -x, -y
    ))
}
