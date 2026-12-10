//! The chart block `rg-chart` (6.18.6, REQ-BLK-10, REQ-BLK-13): YAML to a validated spec to a
//! deterministic SVG.
//!
//! The same spec, theme and width give the same bytes: there is no randomness, no clock and no
//! hash-map iteration anywhere, and every number is written with a fixed number of decimals.
//! Colors come from the theme's terminal palette (REQ-VIS-5) through [`ChartTheme::series`].

use regolith_markdown_syntax::{Yaml, YamlValue, parse_yaml};

use crate::common::{
    BlockError, LIMIT_POINTS, LIMIT_SMALL_BYTES, coord, fixed, group_thousands, number,
    scalar_text, trim_number, unknown_key, xml_escape,
};

/// The kinds of chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartType {
    /// Vertical bars per category, clustered or stacked.
    Bar,
    /// A line per series over the categories.
    Line,
    /// Filled areas per series over the categories, stacked or overlaid.
    Area,
    /// One slice per category of the first series.
    Pie,
    /// Points on two numeric axes.
    Scatter,
}

impl ChartType {
    /// The word used in the YAML.
    pub fn word(self) -> &'static str {
        match self {
            ChartType::Bar => "bar",
            ChartType::Line => "line",
            ChartType::Area => "area",
            ChartType::Pie => "pie",
            ChartType::Scatter => "scatter",
        }
    }
}

/// How axis numbers are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberFormat {
    /// `1,234.5`
    Number,
    /// A fraction as a percentage: `0.25` is `25%`.
    Percent,
    /// Days since 1970-01-01 as `YYYY-MM-DD`.
    Date,
}

/// One axis.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    /// The axis title.
    pub label: Option<String>,
    /// Fixed lower bound.
    pub min: Option<f64>,
    /// Fixed upper bound.
    pub max: Option<f64>,
    /// Wanted number of ticks, 2 to 20.
    pub ticks: Option<usize>,
    /// Number format of the tick labels.
    pub format: NumberFormat,
}

impl Default for Axis {
    fn default() -> Self {
        Axis {
            label: None,
            min: None,
            max: None,
            ticks: None,
            format: NumberFormat::Number,
        }
    }
}

/// One series.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    /// Its name, for the legend.
    pub name: Option<String>,
    /// Values per category (every type but scatter).
    pub values: Vec<f64>,
    /// Points (scatter).
    pub points: Vec<(f64, f64)>,
}

/// Where the legend goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Legend {
    /// Shown below when there is more than one series, or for a pie.
    Auto,
    /// Above the plot.
    Top,
    /// Below the plot.
    Bottom,
    /// Not shown.
    None,
}

/// A validated chart.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartSpec {
    /// The kind.
    pub chart_type: ChartType,
    /// Title above the chart.
    pub title: Option<String>,
    /// The text alternative given by the author (REQ-BLK-13).
    pub alt: Option<String>,
    /// Horizontal axis.
    pub x: Axis,
    /// Vertical axis.
    pub y: Axis,
    /// Category names.
    pub labels: Vec<String>,
    /// The data.
    pub series: Vec<Series>,
    /// Legend placement.
    pub legend: Legend,
    /// Height in pixels, 120 to 800.
    pub height: u32,
    /// Stack bars or areas.
    pub stacked: bool,
}

const KEYS: [&str; 10] = [
    "type", "title", "alt", "x", "y", "labels", "series", "legend", "height", "stacked",
];
const AXIS_KEYS: [&str; 5] = ["label", "min", "max", "ticks", "format"];
const SERIES_KEYS: [&str; 3] = ["name", "values", "points"];

/// Parse and validate the source of an `rg-chart` block.
pub fn parse_chart(source: &str) -> Result<ChartSpec, BlockError> {
    if source.len() > LIMIT_SMALL_BYTES {
        return Err(BlockError::whole("the block is larger than 16 KB"));
    }
    let y = parse_yaml(source)?;
    chart_from_yaml(&y)
}

/// Validate a parsed mapping as a chart.
pub fn chart_from_yaml(root: &Yaml) -> Result<ChartSpec, BlockError> {
    let YamlValue::Map(entries) = &root.value else {
        return Err(if root.is_null() {
            BlockError::new(1, 1, "a chart needs at least `type:` and `series:`")
        } else {
            BlockError::at(root, "a chart is a mapping of keys, such as `type: bar`")
        });
    };
    let mut chart_type: Option<(ChartType, &Yaml)> = None;
    let mut spec = ChartSpec {
        chart_type: ChartType::Bar,
        title: None,
        alt: None,
        x: Axis::default(),
        y: Axis::default(),
        labels: Vec::new(),
        series: Vec::new(),
        legend: Legend::Auto,
        height: 240,
        stacked: false,
    };
    let mut stacked_at: Option<&Yaml> = None;
    let mut series_at: Option<&Yaml> = None;
    for e in entries {
        let v = &e.value;
        match e.key.as_str() {
            "type" => {
                let word = v.as_str().unwrap_or("");
                let t = match word {
                    "bar" => ChartType::Bar,
                    "line" => ChartType::Line,
                    "area" => ChartType::Area,
                    "pie" => ChartType::Pie,
                    "scatter" => ChartType::Scatter,
                    _ => {
                        return Err(BlockError::at(
                            v,
                            "type must be bar, line, area, pie or scatter",
                        ));
                    }
                };
                chart_type = Some((t, v));
            }
            "title" => spec.title = Some(text_value(v, "title")?),
            "alt" => spec.alt = Some(text_value(v, "alt")?),
            "x" => spec.x = axis_from(v)?,
            "y" => spec.y = axis_from(v)?,
            "labels" => {
                let Some(items) = v.as_seq() else {
                    return Err(BlockError::at(v, "labels must be a list"));
                };
                for it in items {
                    match scalar_text(it) {
                        Some(t) => spec.labels.push(t),
                        None => return Err(BlockError::at(it, "a label must be text or a number")),
                    }
                }
            }
            "series" => {
                series_at = Some(v);
                let Some(items) = v.as_seq() else {
                    return Err(BlockError::at(v, "series must be a list"));
                };
                for it in items {
                    spec.series.push(series_from(it)?);
                }
            }
            "legend" => {
                spec.legend = match v.as_str() {
                    Some("auto") => Legend::Auto,
                    Some("top") => Legend::Top,
                    Some("bottom") => Legend::Bottom,
                    Some("none") => Legend::None,
                    _ => {
                        return Err(BlockError::at(
                            v,
                            "legend must be auto, top, bottom or none",
                        ));
                    }
                };
            }
            "height" => {
                let h = number(v, "height")?;
                if h.fract() != 0.0 || !(120.0..=800.0).contains(&h) {
                    return Err(BlockError::at(
                        v,
                        "height must be a whole number from 120 to 800",
                    ));
                }
                spec.height = h as u32;
            }
            "stacked" => match v.as_bool() {
                Some(b) => {
                    spec.stacked = b;
                    stacked_at = Some(v);
                }
                None => return Err(BlockError::at(v, "stacked must be true or false")),
            },
            _ => return Err(unknown_key(e, &KEYS)),
        }
    }
    let Some((t, type_at)) = chart_type else {
        return Err(BlockError::at(
            root,
            "`type` is required (bar, line, area, pie or scatter)",
        ));
    };
    spec.chart_type = t;
    if spec.series.is_empty() {
        return Err(BlockError::at(
            series_at.unwrap_or(root),
            "`series` is required and needs at least one series",
        ));
    }
    if spec.stacked && !matches!(t, ChartType::Bar | ChartType::Area) {
        return Err(BlockError::at(
            stacked_at.unwrap_or(root),
            "stacked only applies to bar and area charts",
        ));
    }
    let mut points = 0usize;
    for (i, s) in spec.series.iter().enumerate() {
        let item = series_at
            .and_then(|v| v.as_seq())
            .and_then(|l| l.get(i))
            .unwrap_or(root);
        if t == ChartType::Scatter {
            if s.points.is_empty() {
                return Err(BlockError::at(
                    item,
                    "a scatter series needs `points: [[x, y], ...]`",
                ));
            }
        } else {
            if !s.points.is_empty() {
                return Err(BlockError::at(
                    item,
                    "`points` is only for scatter charts; use `values`",
                ));
            }
            if s.values.is_empty() {
                return Err(BlockError::at(item, "a series needs `values: [...]`"));
            }
            if !spec.labels.is_empty() && s.values.len() != spec.labels.len() {
                return Err(BlockError::at(
                    item,
                    format!(
                        "this series has {} values but there are {} labels",
                        s.values.len(),
                        spec.labels.len()
                    ),
                ));
            }
        }
        points += s.values.len() + s.points.len();
    }
    if points > LIMIT_POINTS {
        return Err(BlockError::at(
            series_at.unwrap_or(root),
            "too many data points (the limit is 5,000)",
        ));
    }
    if t == ChartType::Pie {
        if spec.series.len() != 1 {
            return Err(BlockError::at(
                type_at,
                "a pie chart takes exactly one series",
            ));
        }
        if let Some(neg) = spec.series[0].values.iter().find(|v| **v < 0.0) {
            return Err(BlockError::at(
                type_at,
                format!("a pie chart cannot show a negative value ({neg})"),
            ));
        }
        if spec.series[0].values.iter().sum::<f64>() <= 0.0 {
            return Err(BlockError::at(
                type_at,
                "the values of a pie chart add up to zero",
            ));
        }
    }
    for (axis, name) in [(&spec.x, "x"), (&spec.y, "y")] {
        if let (Some(lo), Some(hi)) = (axis.min, axis.max)
            && lo >= hi
        {
            return Err(BlockError::at(
                root,
                format!("{name}.min must be less than {name}.max"),
            ));
        }
    }
    Ok(spec)
}

fn text_value(v: &Yaml, what: &str) -> Result<String, BlockError> {
    scalar_text(v).ok_or_else(|| BlockError::at(v, format!("{what} must be text")))
}

pub(crate) fn axis_from(v: &Yaml) -> Result<Axis, BlockError> {
    let Some(entries) = v.as_map() else {
        return Err(BlockError::at(
            v,
            "an axis is a mapping such as `{ label: Month }`",
        ));
    };
    let mut a = Axis::default();
    for e in entries {
        let w = &e.value;
        match e.key.as_str() {
            "label" => a.label = Some(text_value(w, "label")?),
            "min" => a.min = Some(number(w, "min")?),
            "max" => a.max = Some(number(w, "max")?),
            "ticks" => {
                let n = number(w, "ticks")?;
                if n.fract() != 0.0 || !(2.0..=20.0).contains(&n) {
                    return Err(BlockError::at(
                        w,
                        "ticks must be a whole number from 2 to 20",
                    ));
                }
                a.ticks = Some(n as usize);
            }
            "format" => {
                a.format = match w.as_str() {
                    Some("number") => NumberFormat::Number,
                    Some("percent") => NumberFormat::Percent,
                    Some("date") => NumberFormat::Date,
                    _ => return Err(BlockError::at(w, "format must be number, percent or date")),
                };
            }
            _ => return Err(unknown_key(e, &AXIS_KEYS)),
        }
    }
    Ok(a)
}

fn series_from(v: &Yaml) -> Result<Series, BlockError> {
    let Some(entries) = v.as_map() else {
        return Err(BlockError::at(
            v,
            "a series is a mapping with `name` and `values`",
        ));
    };
    let mut s = Series {
        name: None,
        values: Vec::new(),
        points: Vec::new(),
    };
    for e in entries {
        let w = &e.value;
        match e.key.as_str() {
            "name" => s.name = Some(text_value(w, "name")?),
            "values" => {
                let Some(items) = w.as_seq() else {
                    return Err(BlockError::at(w, "values must be a list of numbers"));
                };
                for it in items {
                    s.values.push(number(it, "a value")?);
                }
            }
            "points" => {
                let Some(items) = w.as_seq() else {
                    return Err(BlockError::at(w, "points must be a list of [x, y] pairs"));
                };
                for it in items {
                    match it.as_seq() {
                        Some([x, y]) => s.points.push((number(x, "x")?, number(y, "y")?)),
                        _ => return Err(BlockError::at(it, "a point is a pair `[x, y]`")),
                    }
                }
            }
            _ => return Err(unknown_key(e, &SERIES_KEYS)),
        }
    }
    Ok(s)
}

/// Colors and font of a rendering. Hex colors; the series colors are the theme's terminal palette
/// (`ansi-1` to `ansi-6` and the bright variants, REQ-VIS-5), filled in by the caller.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartTheme {
    /// A stable id of the theme; part of the cache key.
    pub id: String,
    /// Text color.
    pub foreground: String,
    /// Axis line and secondary text color.
    pub muted: String,
    /// Grid line color.
    pub grid: String,
    /// CSS font family for all text.
    pub font_family: String,
    /// Series colors, used in order and cycled. Never empty.
    pub series: Vec<String>,
}

impl Default for ChartTheme {
    fn default() -> Self {
        ChartTheme {
            id: "default".to_string(),
            foreground: "#c5c8c6".to_string(),
            muted: "#808080".to_string(),
            grid: "#3a3a3a".to_string(),
            font_family: "sans-serif".to_string(),
            series: [
                "#ff2b3b", "#ff8a8a", "#ffb3b3", "#ffd166", "#8ecbff", "#e9edf1", "#c9bdc1",
                "#8a5a62",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        }
    }
}

/// A drawn chart.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartSvg {
    /// The SVG document.
    pub svg: String,
    /// Width in px.
    pub width: u32,
    /// Height in px.
    pub height: u32,
    /// The text alternative: the author's `alt`, else the `title`, else the generated summary (REQ-BLK-13).
    pub alt: String,
}

/// The generated summary: `Chart: bar, 3 series, 12 points` (REQ-BLK-13).
pub fn summary(spec: &ChartSpec) -> String {
    let points: usize = spec
        .series
        .iter()
        .map(|s| s.values.len() + s.points.len())
        .sum();
    let n = spec.series.len();
    format!(
        "Chart: {}, {} series, {} {}",
        spec.chart_type.word(),
        n,
        points,
        if points == 1 { "point" } else { "points" }
    )
}

/// The wanted step sizes are 1, 2 or 5 times a power of ten. Returns the smallest such step for
/// which `[lo, hi]` needs no more than 8 ticks (4 to 8 in practice).
pub fn nice_step(lo: f64, hi: f64, target: usize) -> f64 {
    let range = hi - lo;
    if range.is_nan() || range <= 0.0 || !range.is_finite() {
        return 1.0;
    }
    let max_ticks = if target > 6 { target + 2 } else { 8 };
    let raw = range / target.max(2) as f64;
    let exp = raw.log10().floor() as i32;
    let mut best = 10f64.powi(exp + 1);
    'search: for e in (exp - 2)..=(exp + 1) {
        for m in [1.0, 2.0, 5.0] {
            let step = m * 10f64.powi(e);
            let first = (lo / step - 1e-9).ceil();
            let last = (hi / step + 1e-9).floor();
            if last - first + 1.0 <= max_ticks as f64 {
                best = step;
                break 'search;
            }
        }
    }
    best
}

/// The tick values inside `[lo, hi]` for `step`, as exact multiples.
pub fn tick_values(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let first = (lo / step - 1e-9).ceil() as i64;
    let last = (hi / step + 1e-9).floor() as i64;
    let mut out = Vec::new();
    for k in first..=last {
        out.push(k as f64 * step);
        if out.len() > 64 {
            break;
        }
    }
    out
}

/// The axis range and step for data in `[dmin, dmax]`, honouring fixed bounds.
fn axis_range(dmin: f64, dmax: f64, axis: &Axis, include_zero: bool) -> (f64, f64, f64) {
    let (mut lo, mut hi) = (dmin, dmax);
    if include_zero {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    if hi.is_nan() || lo.is_nan() || hi <= lo {
        lo -= 1.0;
        hi += 1.0;
        if include_zero && dmin >= 0.0 {
            lo = 0.0;
        }
    }
    let target = axis.ticks.unwrap_or(6);
    let step = nice_step(lo, hi, target);
    let nice_lo = (lo / step + 1e-9).floor() * step;
    let nice_hi = (hi / step - 1e-9).ceil() * step;
    let lo_final = axis.min.unwrap_or(nice_lo);
    let mut hi_final = axis.max.unwrap_or(nice_hi);
    if hi_final <= lo_final {
        hi_final = lo_final + 1.0; // fixed bounds that the data does not fill
    }
    let step_final = if axis.min.is_some() || axis.max.is_some() {
        nice_step(lo_final, hi_final, target)
    } else {
        step
    };
    (lo_final, hi_final, step_final)
}

fn decimals_for(step: f64) -> usize {
    if step >= 1.0 || step <= 0.0 {
        0
    } else {
        ((-step.log10()).ceil() as usize).min(6)
    }
}

/// Days since 1970-01-01 as `YYYY-MM-DD` (proleptic Gregorian).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    // A tick can be a huge finite value saturated to i64::MAX by `as`; do not overflow here.
    let z = z.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn format_tick(v: f64, step: f64, format: NumberFormat) -> String {
    match format {
        NumberFormat::Number => {
            let d = decimals_for(step);
            group_thousands(&fixed(v, d))
        }
        NumberFormat::Percent => {
            let d = decimals_for(step * 100.0);
            format!("{}%", group_thousands(&fixed(v * 100.0, d)))
        }
        NumberFormat::Date => {
            let (y, m, d) = civil_from_days(v.round() as i64);
            format!("{y:04}-{m:02}-{d:02}")
        }
    }
}

struct Out {
    s: String,
}

impl Out {
    fn push(&mut self, t: &str) {
        self.s.push_str(t);
        self.s.push('\n');
    }
}

fn truncate_label(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('\u{2026}');
        t
    }
}

fn color(theme: &ChartTheme, i: usize) -> &str {
    if theme.series.is_empty() {
        "#808080"
    } else {
        &theme.series[i % theme.series.len()]
    }
}

/// A legend entry per name, wrapped into rows; returns its height and writes the entries at `top`.
fn legend(
    out: &mut Out,
    entries: &[(String, String)],
    width: f64,
    top: f64,
    theme: &ChartTheme,
) -> f64 {
    if entries.is_empty() {
        return 0.0;
    }
    let mut rows: Vec<Vec<(usize, f64)>> = vec![Vec::new()];
    let mut used = 0.0;
    for (i, (_, label)) in entries.iter().enumerate() {
        let w = 18.0 + label.chars().count() as f64 * 6.2 + 14.0;
        if used + w > width - 16.0 && !rows.last().is_some_and(Vec::is_empty) {
            rows.push(Vec::new());
            used = 0.0;
        }
        rows.last_mut().expect("a row exists").push((i, w));
        used += w;
    }
    for (r, row) in rows.iter().enumerate() {
        let total: f64 = row.iter().map(|(_, w)| w).sum();
        let mut x = ((width - total) / 2.0).max(8.0);
        let y = top + r as f64 * 18.0;
        for &(i, w) in row {
            let (c, label) = &entries[i];
            out.push(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"10\" fill=\"{}\"/>",
                coord(x),
                coord(y + 3.0),
                xml_escape(c)
            ));
            out.push(&format!(
                "<text x=\"{}\" y=\"{}\" fill=\"{}\" font-size=\"11\">{}</text>",
                coord(x + 15.0),
                coord(y + 12.0),
                xml_escape(&theme.foreground),
                xml_escape(label)
            ));
            x += w;
        }
    }
    rows.len() as f64 * 18.0 + 4.0
}

/// Draw a chart at `width` px. Deterministic: the same arguments give the same bytes.
pub fn render_chart(spec: &ChartSpec, theme: &ChartTheme, width: u32) -> ChartSvg {
    let width = width.clamp(240, 2000);
    let w = width as f64;
    let h = spec.height as f64;
    // REQ-BLK-13: the author's `alt`, else the `title`, else the generated summary.
    let alt = spec
        .alt
        .clone()
        .or_else(|| spec.title.clone())
        .unwrap_or_else(|| summary(spec));
    let mut out = Out { s: String::new() };
    out.push(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {}\" width=\"{width}\" height=\"{}\" role=\"img\" font-family=\"{}\">",
        spec.height,
        spec.height,
        xml_escape(&theme.font_family)
    ));
    out.push(&format!(
        "<title>{}</title>",
        xml_escape(spec.title.as_deref().unwrap_or(&alt))
    ));
    out.push(&format!("<desc>{}</desc>", xml_escape(&alt)));

    // Legend entries.
    let entries: Vec<(String, String)> = if spec.chart_type == ChartType::Pie {
        let total: f64 = spec.series[0].values.iter().sum();
        spec.series[0]
            .values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let name = spec
                    .labels
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("{}", i + 1));
                (
                    color(theme, i).to_string(),
                    format!("{} ({}%)", name, trim_number(v / total * 100.0, 1)),
                )
            })
            .collect()
    } else {
        spec.series
            .iter()
            .enumerate()
            .map(|(i, s)| {
                (
                    color(theme, i).to_string(),
                    s.name
                        .clone()
                        .unwrap_or_else(|| format!("Series {}", i + 1)),
                )
            })
            .collect()
    };
    let show_legend = match spec.legend {
        Legend::None => false,
        Legend::Auto => spec.series.len() > 1 || spec.chart_type == ChartType::Pie,
        _ => true,
    };
    let legend_top = spec.legend == Legend::Top;

    let mut top = 10.0;
    if let Some(t) = &spec.title {
        out.push(&format!(
            "<text x=\"{}\" y=\"20\" text-anchor=\"middle\" fill=\"{}\" font-size=\"14\" font-weight=\"600\">{}</text>",
            coord(w / 2.0),
            xml_escape(&theme.foreground),
            xml_escape(&truncate_label(t, (w / 7.5) as usize))
        ));
        top = 30.0;
    }
    let mut bottom_pad = 8.0;
    if show_legend && legend_top {
        top += legend(&mut out, &entries, w, top, theme);
    }
    // Reserve the legend below before computing the plot box; it is drawn at the end.
    let legend_rows_h = if show_legend && !legend_top {
        let mut tmp = Out { s: String::new() };
        legend(&mut tmp, &entries, w, 0.0, theme)
    } else {
        0.0
    };
    bottom_pad += legend_rows_h;

    if spec.chart_type == ChartType::Pie {
        let plot_h = (h - top - bottom_pad).max(40.0);
        let r = (plot_h / 2.0 - 4.0).min(w / 2.0 - 12.0).max(10.0);
        let cx = w / 2.0;
        let cy = top + plot_h / 2.0;
        let vals = &spec.series[0].values;
        let total: f64 = vals.iter().sum();
        let nonzero = vals.iter().filter(|v| **v > 0.0).count();
        let mut angle = -std::f64::consts::FRAC_PI_2;
        for (i, v) in vals.iter().enumerate() {
            if *v <= 0.0 {
                continue;
            }
            let sweep = v / total * std::f64::consts::TAU;
            if nonzero == 1 {
                out.push(&format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>",
                    coord(cx),
                    coord(cy),
                    coord(r),
                    xml_escape(color(theme, i))
                ));
            } else {
                let (a0, a1) = (angle, angle + sweep);
                let (x0, y0) = (cx + r * a0.cos(), cy + r * a0.sin());
                let (x1, y1) = (cx + r * a1.cos(), cy + r * a1.sin());
                let large = if sweep > std::f64::consts::PI { 1 } else { 0 };
                out.push(&format!(
                    "<path d=\"M{} {}L{} {}A{} {} 0 {} 1 {} {}Z\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                    coord(cx),
                    coord(cy),
                    coord(x0),
                    coord(y0),
                    coord(r),
                    coord(r),
                    large,
                    coord(x1),
                    coord(y1),
                    xml_escape(color(theme, i)),
                    xml_escape(&theme.grid)
                ));
            }
            angle += sweep;
        }
        if show_legend && !legend_top {
            legend(&mut out, &entries, w, h - legend_rows_h - 2.0, theme);
        }
        out.push("</svg>");
        return ChartSvg {
            svg: out.s,
            width,
            height: spec.height,
            alt,
        };
    }

    // Plot box.
    let n_cat = if spec.chart_type == ChartType::Scatter {
        0
    } else {
        spec.labels.len().max(
            spec.series
                .iter()
                .map(|s| s.values.len())
                .max()
                .unwrap_or(0),
        )
    };
    let y_title_w = if spec.y.label.is_some() { 16.0 } else { 0.0 };
    let x_title_h = if spec.x.label.is_some() { 16.0 } else { 0.0 };
    let left = 52.0 + y_title_w;
    let right = 16.0;
    let axis_label_h = 22.0;
    let px = left;
    let py = top + 6.0;
    let pw = (w - left - right).max(40.0);
    let ph = (h - py - axis_label_h - x_title_h - bottom_pad).max(30.0);

    // Value range.
    let stacked = spec.stacked && matches!(spec.chart_type, ChartType::Bar | ChartType::Area);
    let (dmin, dmax) = match spec.chart_type {
        ChartType::Scatter => {
            let ys = spec
                .series
                .iter()
                .flat_map(|s| s.points.iter().map(|p| p.1));
            (
                ys.clone().fold(f64::INFINITY, f64::min),
                ys.fold(f64::NEG_INFINITY, f64::max),
            )
        }
        _ if stacked => {
            let mut lo = 0.0f64;
            let mut hi = 0.0f64;
            for c in 0..n_cat {
                let (mut pos, mut neg) = (0.0, 0.0);
                for s in &spec.series {
                    let v = s.values.get(c).copied().unwrap_or(0.0);
                    if v >= 0.0 { pos += v } else { neg += v }
                }
                lo = lo.min(neg);
                hi = hi.max(pos);
            }
            (lo, hi)
        }
        _ => {
            let vs = spec.series.iter().flat_map(|s| s.values.iter().copied());
            (
                vs.clone().fold(f64::INFINITY, f64::min),
                vs.fold(f64::NEG_INFINITY, f64::max),
            )
        }
    };
    let zero_based = matches!(spec.chart_type, ChartType::Bar | ChartType::Area);
    let (ylo, yhi, ystep) = axis_range(dmin, dmax, &spec.y, zero_based);
    let ymap = |v: f64| py + ph - (v - ylo) / (yhi - ylo) * ph;

    // Grid and y ticks.
    for t in tick_values(ylo, yhi, ystep) {
        let y = ymap(t);
        out.push(&format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
            coord(px),
            coord(y),
            coord(px + pw),
            coord(y),
            xml_escape(&theme.grid)
        ));
        out.push(&format!(
            "<text x=\"{}\" y=\"{}\" text-anchor=\"end\" fill=\"{}\" font-size=\"11\">{}</text>",
            coord(px - 6.0),
            coord(y + 4.0),
            xml_escape(&theme.muted),
            xml_escape(&format_tick(t, ystep, spec.y.format))
        ));
    }
    out.push(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
        coord(px),
        coord(py),
        coord(px),
        coord(py + ph),
        xml_escape(&theme.muted)
    ));

    let bottom = py + ph;
    out.push(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
        coord(px),
        coord(bottom),
        coord(px + pw),
        coord(bottom),
        xml_escape(&theme.muted)
    ));

    if spec.chart_type == ChartType::Scatter {
        let xs = spec
            .series
            .iter()
            .flat_map(|s| s.points.iter().map(|p| p.0));
        let (xmin, xmax) = (
            xs.clone().fold(f64::INFINITY, f64::min),
            xs.fold(f64::NEG_INFINITY, f64::max),
        );
        let (xlo, xhi, xstep) = axis_range(xmin, xmax, &spec.x, false);
        let xmap = |v: f64| px + (v - xlo) / (xhi - xlo) * pw;
        for t in tick_values(xlo, xhi, xstep) {
            let x = xmap(t);
            out.push(&format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                coord(x),
                coord(bottom),
                coord(x),
                coord(bottom + 4.0),
                xml_escape(&theme.muted)
            ));
            out.push(&format!(
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" fill=\"{}\" font-size=\"11\">{}</text>",
                coord(x),
                coord(bottom + 16.0),
                xml_escape(&theme.muted),
                xml_escape(&format_tick(t, xstep, spec.x.format))
            ));
        }
        for (i, s) in spec.series.iter().enumerate() {
            for &(x, y) in &s.points {
                if x < xlo || x > xhi || y < ylo || y > yhi {
                    continue;
                }
                out.push(&format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"3\" fill=\"{}\"/>",
                    coord(xmap(x)),
                    coord(ymap(y)),
                    xml_escape(color(theme, i))
                ));
            }
        }
    } else {
        let band = pw / n_cat.max(1) as f64;
        // Category labels, thinned so they do not overlap.
        let longest = spec
            .labels
            .iter()
            .map(|l| l.chars().count().min(12))
            .max()
            .unwrap_or(2);
        let per_label = longest as f64 * 6.2 + 8.0;
        let every = ((per_label / band).ceil() as usize).max(1);
        for c in 0..n_cat {
            if c % every != 0 {
                continue;
            }
            let label = spec
                .labels
                .get(c)
                .cloned()
                .unwrap_or_else(|| format!("{}", c + 1));
            out.push(&format!(
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" fill=\"{}\" font-size=\"11\">{}</text>",
                coord(px + band * (c as f64 + 0.5)),
                coord(bottom + 16.0),
                xml_escape(&theme.muted),
                xml_escape(&truncate_label(&label, 12))
            ));
        }
        let ns = spec.series.len();
        match spec.chart_type {
            ChartType::Bar => {
                let group_w = band * 0.8;
                for c in 0..n_cat {
                    let gx = px + band * c as f64 + band * 0.1;
                    let (mut pos, mut neg) = (0.0f64, 0.0f64);
                    for (i, s) in spec.series.iter().enumerate() {
                        let Some(&v) = s.values.get(c) else { continue };
                        let (x, bw, y0, y1) = if stacked {
                            if v >= 0.0 {
                                let from = pos;
                                pos += v;
                                (gx, group_w, from, pos)
                            } else {
                                let from = neg;
                                neg += v;
                                (gx, group_w, from, neg)
                            }
                        } else {
                            let each = group_w / ns as f64;
                            (gx + each * i as f64, each, 0.0, v)
                        };
                        let (ta, tb) = (ymap(y0.clamp(ylo, yhi)), ymap(y1.clamp(ylo, yhi)));
                        let (top_y, hh) = if ta < tb {
                            (ta, tb - ta)
                        } else {
                            (tb, ta - tb)
                        };
                        out.push(&format!(
                            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                            coord(x),
                            coord(top_y),
                            coord((bw - if ns > 1 && !stacked { 1.0 } else { 0.0 }).max(1.0)),
                            coord(hh),
                            xml_escape(color(theme, i))
                        ));
                    }
                }
            }
            ChartType::Line => {
                for (i, s) in spec.series.iter().enumerate() {
                    let pts: Vec<String> = s
                        .values
                        .iter()
                        .enumerate()
                        .map(|(c, v)| {
                            format!(
                                "{},{}",
                                coord(px + band * (c as f64 + 0.5)),
                                coord(ymap(v.clamp(ylo, yhi)))
                            )
                        })
                        .collect();
                    out.push(&format!(
                        "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\" stroke-linejoin=\"round\"/>",
                        pts.join(" "),
                        xml_escape(color(theme, i))
                    ));
                    if s.values.len() <= 60 {
                        for (c, v) in s.values.iter().enumerate() {
                            out.push(&format!(
                                "<circle cx=\"{}\" cy=\"{}\" r=\"3\" fill=\"{}\"/>",
                                coord(px + band * (c as f64 + 0.5)),
                                coord(ymap(v.clamp(ylo, yhi))),
                                xml_escape(color(theme, i))
                            ));
                        }
                    }
                }
            }
            ChartType::Area => {
                let mut below = vec![0.0f64; n_cat];
                for (i, s) in spec.series.iter().enumerate() {
                    let mut top_pts = Vec::new();
                    let mut base_pts = Vec::new();
                    for (c, below_c) in below.iter_mut().enumerate() {
                        let v = s.values.get(c).copied().unwrap_or(0.0);
                        let (lo_v, hi_v) = if stacked {
                            (*below_c, *below_c + v)
                        } else {
                            (0.0, v)
                        };
                        let x = px + band * (c as f64 + 0.5);
                        top_pts.push(format!(
                            "{},{}",
                            coord(x),
                            coord(ymap(hi_v.clamp(ylo, yhi)))
                        ));
                        base_pts.push(format!(
                            "{},{}",
                            coord(x),
                            coord(ymap(lo_v.clamp(ylo, yhi)))
                        ));
                        if stacked {
                            *below_c += v;
                        }
                    }
                    base_pts.reverse();
                    out.push(&format!(
                        "<polygon points=\"{} {}\" fill=\"{}\" fill-opacity=\"0.45\" stroke=\"{}\" stroke-width=\"1.5\"/>",
                        top_pts.join(" "),
                        base_pts.join(" "),
                        xml_escape(color(theme, i)),
                        xml_escape(color(theme, i))
                    ));
                }
            }
            ChartType::Pie | ChartType::Scatter => {}
        }
    }

    if let Some(l) = &spec.x.label {
        out.push(&format!(
            "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" fill=\"{}\" font-size=\"11\">{}</text>",
            coord(px + pw / 2.0),
            coord(bottom + axis_label_h + 10.0),
            xml_escape(&theme.foreground),
            xml_escape(&truncate_label(l, 60))
        ));
    }
    if let Some(l) = &spec.y.label {
        let cx = 12.0;
        let cy = py + ph / 2.0;
        out.push(&format!(
            "<text transform=\"rotate(-90 {} {})\" x=\"{}\" y=\"{}\" text-anchor=\"middle\" fill=\"{}\" font-size=\"11\">{}</text>",
            coord(cx),
            coord(cy),
            coord(cx),
            coord(cy),
            xml_escape(&theme.foreground),
            xml_escape(&truncate_label(l, 40))
        ));
    }
    if show_legend && !legend_top {
        legend(&mut out, &entries, w, h - legend_rows_h - 2.0, theme);
    }
    out.push("</svg>");
    ChartSvg {
        svg: out.s,
        width,
        height: spec.height,
        alt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: &str = "type: bar\ntitle: Notes per month\nx: { label: Month }\ny: { label: Notes, min: 0 }\nlabels: [Jan, Feb, Mar]\nseries:\n  - name: 2026\n    values: [12, 18, 15]\n";

    fn spec(src: &str) -> ChartSpec {
        parse_chart(src).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_example_of_the_specification_is_a_valid_chart() {
        let s = spec(BAR);
        assert_eq!(s.chart_type, ChartType::Bar);
        assert_eq!(s.labels, vec!["Jan", "Feb", "Mar"]);
        assert_eq!(s.series[0].values, vec![12.0, 18.0, 15.0]);
        assert_eq!(s.series[0].name.as_deref(), Some("2026"));
        assert_eq!(s.y.min, Some(0.0));
        assert_eq!(s.height, 240);
        assert_eq!(summary(&s), "Chart: bar, 1 series, 3 points");
    }

    #[test]
    fn nice_ticks_use_one_two_or_five_times_a_power_of_ten_and_give_four_to_eight_ticks() {
        let cases = [
            (0.0, 18.0),
            (0.0, 1.0),
            (0.0, 100.0),
            (3.0, 97.0),
            (0.0, 0.07),
            (-5.0, 5.0),
            (0.0, 12_345.0),
            (1000.0, 1001.0),
        ];
        for (lo, hi) in cases {
            let step = nice_step(lo, hi, 6);
            let mantissa = step / 10f64.powi(step.log10().floor() as i32);
            assert!(
                [1.0, 2.0, 5.0, 10.0]
                    .iter()
                    .any(|m| (mantissa - m).abs() < 1e-9),
                "{lo}..{hi}: step {step} has mantissa {mantissa}"
            );
            let n = tick_values((lo / step).floor() * step, (hi / step).ceil() * step, step).len();
            assert!((3..=9).contains(&n), "{lo}..{hi}: {n} ticks at step {step}");
        }
        assert_eq!(nice_step(0.0, 18.0, 6), 5.0);
        assert_eq!(nice_step(0.0, 1.0, 6), 0.2);
    }

    #[test]
    fn rendering_twice_gives_the_same_bytes_and_a_title_and_a_description() {
        let s = spec(BAR);
        let t = ChartTheme::default();
        let a = render_chart(&s, &t, 640);
        let b = render_chart(&s, &t, 640);
        assert_eq!(a, b);
        assert!(a.svg.starts_with("<svg "));
        assert!(a.svg.contains("<title>Notes per month</title>"));
        // REQ-BLK-13: with no `alt`, the `title` is the text alternative, so the description repeats it.
        assert!(a.svg.contains("<desc>Notes per month</desc>"));
        assert!(a.svg.trim_end().ends_with("</svg>"));
        assert_eq!(a.alt, "Notes per month");
        // With neither `alt` nor `title`, the generated summary is the title and the description.
        let plain = spec("type: bar\nlabels: [Jan, Feb, Mar]\nseries:\n  - values: [12, 18, 15]\n");
        let p = render_chart(&plain, &t, 640);
        assert!(
            p.svg
                .contains("<title>Chart: bar, 1 series, 3 points</title>")
        );
        assert!(
            p.svg
                .contains("<desc>Chart: bar, 1 series, 3 points</desc>")
        );
        assert_eq!(p.alt, "Chart: bar, 1 series, 3 points");
        assert!(!a.svg.contains("NaN") && !a.svg.contains("inf"));
    }

    #[test]
    fn an_author_alt_replaces_the_generated_summary() {
        let s = spec(&format!("{BAR}alt: Notes written each month\n"));
        let r = render_chart(&s, &ChartTheme::default(), 640);
        assert_eq!(r.alt, "Notes written each month");
        assert!(r.svg.contains("<desc>Notes written each month</desc>"));
    }

    #[test]
    fn every_type_renders_and_text_is_escaped() {
        for t in ["bar", "line", "area"] {
            let s = spec(&format!(
                "type: {t}\nlabels: [\"<a>\", b]\nseries:\n  - name: \"x & y\"\n    values: [1, -2]\n  - values: [3, 4]\n"
            ));
            let r = render_chart(&s, &ChartTheme::default(), 500);
            assert!(
                r.svg.contains("&lt;a&gt;") && r.svg.contains("x &amp; y"),
                "{t}"
            );
            assert!(!r.svg.contains("<a>"));
        }
        let s = spec("type: scatter\nseries:\n  - name: S\n    points: [[1, 2], [3, 4], [5, 1]]\n");
        assert!(
            render_chart(&s, &ChartTheme::default(), 500)
                .svg
                .contains("<circle")
        );
        let s = spec("type: pie\nlabels: [A, B, C]\nseries:\n  - values: [1, 2, 1]\n");
        let r = render_chart(&s, &ChartTheme::default(), 500);
        assert_eq!(r.svg.matches("<path").count(), 3);
        assert!(r.svg.contains("A (25%)") && r.svg.contains("B (50%)"));
        let s = spec("type: pie\nlabels: [A]\nseries:\n  - values: [5]\n");
        assert!(
            render_chart(&s, &ChartTheme::default(), 500)
                .svg
                .contains("<circle")
        );
    }

    #[test]
    fn stacked_and_the_legend_options_work() {
        let s = spec(
            "type: bar\nstacked: true\nlegend: top\nlabels: [a, b]\nseries:\n  - name: one\n    values: [1, 2]\n  - name: two\n    values: [3, 4]\n",
        );
        let r = render_chart(&s, &ChartTheme::default(), 500);
        assert_eq!(
            r.svg.matches("<rect").count(),
            4 + 2,
            "four bars and two legend swatches"
        );
        let s = spec(
            "type: bar\nlegend: none\nlabels: [a]\nseries:\n  - values: [1]\n  - values: [2]\n",
        );
        assert_eq!(
            render_chart(&s, &ChartTheme::default(), 500)
                .svg
                .matches("<rect")
                .count(),
            2
        );
    }

    #[test]
    fn errors_name_the_key_the_line_and_the_column() {
        let e = parse_chart("typ: bar\nseries:\n  - values: [1]\n").expect_err("unknown key");
        assert_eq!((e.line, e.col), (1, 1));
        assert!(e.message.contains("did you mean `type`"), "{}", e.message);
        let e = parse_chart("type: donut\nseries:\n  - values: [1]\n").expect_err("type");
        assert_eq!((e.line, e.col), (1, 7));
        let e = parse_chart("type: bar\nlabels: [a, b]\nseries:\n  - values: [1]\n")
            .expect_err("length");
        assert_eq!(e.line, 4);
        assert!(e.message.contains("1 values but there are 2 labels"));
        let e = parse_chart("type: bar\nstacked: true\nseries:\n  - values: [1]\nheight: 50\n")
            .expect_err("height");
        assert_eq!(e.line, 5);
        let e = parse_chart("type: line\nstacked: true\nseries:\n  - values: [1]\n")
            .expect_err("stacked");
        assert_eq!(e.line, 2);
        assert!(parse_chart("type: pie\nseries:\n  - values: [1]\n  - values: [2]\n").is_err());
        assert!(parse_chart("type: pie\nseries:\n  - values: [-1, 2]\n").is_err());
        assert!(parse_chart("type: scatter\nseries:\n  - values: [1]\n").is_err());
        assert!(parse_chart("type: bar\nseries:\n  - points: [[1, 2]]\n").is_err());
        assert!(
            parse_chart("type: bar\ny: { min: 5, max: 1 }\nseries:\n  - values: [1]\n").is_err()
        );
        assert!(parse_chart("").is_err());
        assert!(parse_chart("a: &x 1\n").is_err());
    }

    #[test]
    fn more_than_five_thousand_points_is_an_error_and_a_thousand_is_fast_enough() {
        let over = format!(
            "type: line\nseries:\n  - values: [{}]\n",
            vec!["1"; 5001].join(",")
        );
        assert!(
            over.len() < 16 * 1024,
            "the size limit must not hide the point limit"
        );
        let e = parse_chart(&over).expect_err("5,001 points");
        assert!(e.message.contains("5,000"), "{e}");
        let at_limit = format!(
            "type: line\nseries:\n  - values: [{}]\n",
            vec!["1"; 5000].join(",")
        );
        assert!(parse_chart(&at_limit).is_ok());
        let thousand = format!(
            "type: line\nseries:\n  - values: [{}]\n",
            (0..1000)
                .map(|i| (i % 37).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let s = spec(&thousand);
        let t = std::time::Instant::now();
        let r = render_chart(&s, &ChartTheme::default(), 800);
        assert!(r.svg.len() > 1000);
        assert!(
            t.elapsed().as_millis() < 1000,
            "the budget is 50 ms in release; this is very generous"
        );
    }

    #[test]
    fn dates_percents_and_thousands_format_ticks() {
        assert_eq!(
            format_tick(19_000.0, 100.0, NumberFormat::Date),
            "2022-01-08"
        );
        assert_eq!(format_tick(0.25, 0.05, NumberFormat::Percent), "25%");
        assert_eq!(
            format_tick(1_234_567.0, 100_000.0, NumberFormat::Number),
            "1,234,567"
        );
        assert_eq!(format_tick(0.5, 0.1, NumberFormat::Number), "0.5");
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert!(!format_tick(1e308, 1e307, NumberFormat::Date).is_empty());
    }
}
