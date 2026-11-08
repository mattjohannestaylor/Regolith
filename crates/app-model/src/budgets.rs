//! The performance budgets of section 7.5 of the specification, as data (REQ-ED-9).
//!
//! The numbers are the ones the specification's table gives. A benchmark compares its measurement with the budget
//! here, so the limit lives in one place. Budgets marked `[A]` in the specification are assumptions the owner confirms
//! at Gate 0 (G0-7); the `assumed` field keeps that visible. Pure.

/// The unit a budget is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Milliseconds.
    Milliseconds,
    /// Seconds.
    Seconds,
    /// Megabytes of resident memory.
    Megabytes,
    /// Percent of one CPU core.
    Percent,
    /// Frames per second.
    FramesPerSecond,
}

/// Whether a budget is a ceiling (a measurement must not exceed it) or a floor (it must not fall below).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    /// At most this.
    AtMost,
    /// At least this (frame rates).
    AtLeast,
}

/// One budget of section 7.5.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// A stable name for the metric, used by benchmarks and reports.
    pub id: &'static str,
    /// The metric as the specification names it.
    pub metric: &'static str,
    /// The limit, in `unit`.
    pub limit: f64,
    /// The unit of `limit`.
    pub unit: Unit,
    /// Whether `limit` is a ceiling or a floor.
    pub bound: Bound,
    /// True when the specification marks the number `[A]`, an assumption to confirm at Gate 0.
    pub assumed: bool,
}

/// Every budget of section 7.5, in the order of the specification's table.
pub const BUDGETS: &[Budget] = &[
    Budget {
        id: "cold_start_empty",
        metric: "Cold start to interactive, empty vault",
        limit: 400.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "cold_start_10k_warm",
        metric: "Cold start to interactive, 10k-note vault, warm cache",
        limit: 1.0,
        unit: Unit::Seconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "open_note_50kb",
        metric: "Open a typical note (up to 50 KB)",
        limit: 50.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "open_note_1mb",
        metric: "Open a 1 MB note",
        limit: 300.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "key_latency_p99_1mb",
        metric: "Key-to-frame latency, p99, 1 MB note",
        limit: 16.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "scroll_fps",
        metric: "Scroll with 20 images and 10 diagrams in range",
        limit: 60.0,
        unit: Unit::FramesPerSecond,
        bound: Bound::AtLeast,
        assumed: false,
    },
    Budget {
        id: "search_p95_50k",
        metric: "Search as you type, p95, 50k notes",
        limit: 50.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "switcher_p95_50k",
        metric: "Quick switcher keystroke, p95, 50k notes",
        limit: 16.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "index_build_10k",
        metric: "Full index build, 10k notes (UI stays responsive)",
        limit: 60.0,
        unit: Unit::Seconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "file_change_searchable",
        metric: "File change to searchable",
        limit: 1.0,
        unit: Unit::Seconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "idle_rss_10k",
        metric: "Idle RSS, 10k-note vault, one note open",
        limit: 150.0,
        unit: Unit::Megabytes,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "idle_cpu",
        metric: "Idle CPU",
        limit: 1.0,
        unit: Unit::Percent,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "idle_cpu_settled_graph",
        metric: "Idle CPU with a settled graph on screen",
        limit: 1.0,
        unit: Unit::Percent,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "graph_first_frame",
        metric: "Global graph, 10k notes and 50k links: first frame from cached layout",
        limit: 500.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: true,
    },
    Budget {
        id: "graph_pan_zoom_floor",
        metric: "Graph pan and zoom at that size (30 fps floor)",
        limit: 30.0,
        unit: Unit::FramesPerSecond,
        bound: Bound::AtLeast,
        assumed: true,
    },
    Budget {
        id: "extra_window_rss",
        metric: "Additional window on an already open vault",
        limit: 20.0,
        unit: Unit::Megabytes,
        bound: Bound::AtMost,
        assumed: true,
    },
    Budget {
        id: "open_today",
        metric: "\"Open today's note\", excluding file creation",
        limit: 100.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: true,
    },
    Budget {
        id: "git_status_10k",
        metric: "Git status refresh, 10k files",
        limit: 300.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: false,
    },
    Budget {
        id: "autosave_10k",
        metric: "Autosave snapshot, 10k files, one changed",
        limit: 500.0,
        unit: Unit::Milliseconds,
        bound: Bound::AtMost,
        assumed: false,
    },
];

/// The budget with this id, if there is one.
pub fn budget(id: &str) -> Option<&'static Budget> {
    BUDGETS.iter().find(|b| b.id == id)
}

/// Whether a measurement is within its budget: at most the limit for a ceiling, at least it for a floor. `None` when
/// there is no budget with that id, or the measurement is not a number. The unit of `measured` is the budget's unit.
pub fn within_budget(id: &str, measured: f64) -> Option<bool> {
    if !measured.is_finite() {
        return None;
    }
    let b = budget(id)?;
    Some(match b.bound {
        Bound::AtMost => measured <= b.limit,
        Bound::AtLeast => measured >= b.limit,
    })
}
