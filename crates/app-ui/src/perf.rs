//! Performance records for the window (REQ-PERF-1, REQ-PERF-2, D220): how long a frame took to build,
//! how long the user waited from an input to the frame that showed it, how much memory the process
//! holds, and how long a tooltip took to appear or go away.
//!
//! Everything here is pure except [`rss_mb`] and [`ActionTimer`], so the numbers a run reports can be
//! unit-tested without a window. The window feeds it from `render` and writes the lines to the app log,
//! where every other timing already goes (D190).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::applog::AppLog;

/// The budget the owner set for a dev build: one frame's UI work should fit in 16 ms (60 frames a
/// second). A frame at or over this is counted as slow and logged.
pub const FRAME_BUDGET: Duration = Duration::from_millis(16);

/// A pacing summary every ten seconds, whether or not anything was slow: a static window then says
/// `0 frames`, which is proof it is not repainting, and a busy one says how busy.
pub const SUMMARY_EVERY: Duration = Duration::from_secs(10);

/// A gap longer than this is a pause, not continuous drawing: the frames around it are not counted
/// as one run, so a window that draws 55 frames in a 3 s burst and then sleeps does not report a low
/// frame rate for the whole ten-second window, and a click a second apart is not "one fps" (D220).
const ACTIVE_GAP: Duration = Duration::from_millis(200);

/// A slow frame is logged at most this often, so a run of slow frames cannot flood the vault's log.
const SLOW_EVERY: Duration = Duration::from_secs(1);

/// What `begin` remembered about the frame it started.
#[derive(Clone, Copy, Debug)]
pub struct FrameStart {
    pub at: Instant,
    pub index: u64,
    pub gap: Option<Duration>,
}

/// One frame's numbers, as recorded by [`FrameStats::end`].
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInfo {
    pub index: u64,
    pub build: Duration,
    pub gap: Option<Duration>,
    pub input: Option<Duration>,
    pub slow: bool,
}

/// Frame pacing for one window: build time, the wait between frames, and input latency.
#[derive(Debug)]
pub struct FrameStats {
    window_start: Instant,
    last_frame: Option<Instant>,
    frames: u64,
    build_total: Duration,
    build_max: Duration,
    gap_max: Duration,
    input_max: Duration,
    slow_frames: u64,
    /// Sum of the gaps between frames drawn back to back, and how many such gaps: the time the
    /// window was actually drawing, which is what a frame rate is measured over (D220).
    active_total: Duration,
    active_frames: u64,
    last_slow_log: Instant,
    first_frame_at: Option<Instant>,
}

impl FrameStats {
    pub fn new(now: Instant) -> Self {
        FrameStats {
            window_start: now,
            last_frame: None,
            frames: 0,
            build_total: Duration::ZERO,
            build_max: Duration::ZERO,
            gap_max: Duration::ZERO,
            input_max: Duration::ZERO,
            slow_frames: 0,
            active_total: Duration::ZERO,
            active_frames: 0,
            last_slow_log: now,
            first_frame_at: None,
        }
    }

    /// Start a frame. The gap is the wait since the previous frame; `None` for the first one.
    pub fn begin(&mut self, at: Instant) -> FrameStart {
        let gap = self
            .last_frame
            .map(|previous| at.saturating_duration_since(previous));
        self.last_frame = Some(at);
        self.frames += 1;
        FrameStart {
            at,
            index: self.frames,
            gap,
        }
    }

    /// Finish a frame with the time its UI took to build and, when an input started it, how long the
    /// user waited for it. Returns the frame's numbers; the caller decides what to log.
    pub fn end(
        &mut self,
        start: FrameStart,
        build: Duration,
        input: Option<Duration>,
    ) -> FrameInfo {
        self.build_total += build;
        self.build_max = self.build_max.max(build);
        if let Some(gap) = start.gap {
            self.gap_max = self.gap_max.max(gap);
            if gap <= ACTIVE_GAP {
                self.active_total += gap;
                self.active_frames += 1;
            }
        }
        if let Some(latency) = input {
            self.input_max = self.input_max.max(latency);
        }
        let slow = build >= FRAME_BUDGET;
        if slow {
            self.slow_frames += 1;
        }
        self.first_frame_at.get_or_insert(start.at);
        FrameInfo {
            index: start.index,
            build,
            gap: start.gap,
            input,
            slow,
        }
    }

    /// How long the first frame took to arrive after the counters were created, if one has.
    pub fn first_frame_after(&self) -> Option<Duration> {
        self.first_frame_at
            .map(|at| at.saturating_duration_since(self.window_start))
    }

    /// True when a slow frame may be logged now (at most once a second).
    pub fn may_log_slow(&mut self, at: Instant) -> bool {
        if at.saturating_duration_since(self.last_slow_log) < SLOW_EVERY {
            return false;
        }
        self.last_slow_log = at;
        true
    }

    /// The pacing summary when the ten-second window has elapsed, then a fresh window. `None` while
    /// the window is still open.
    pub fn summary_if_due(&mut self, at: Instant) -> Option<String> {
        let elapsed = at.saturating_duration_since(self.window_start);
        if elapsed < SUMMARY_EVERY {
            return None;
        }
        let seconds = elapsed.as_secs_f64();
        let rss = rss_mb()
            .map(|mb| format!(", rss {mb} MB"))
            .unwrap_or_default();
        let line = if self.frames == 0 {
            format!("window idle for {seconds:.1} s, no frames{rss}")
        } else if self.active_frames == 0 {
            let noun = if self.frames == 1 { "frame" } else { "frames" };
            format!(
                "window {} separate {noun} in {seconds:.1} s (no continuous drawing), build max {:.1} ms{rss}",
                self.frames,
                self.build_max.as_secs_f64() * 1000.0
            )
        } else {
            let active = self.active_total.as_secs_f64();
            let fps = self.active_frames as f64 / active;
            let average = self.build_total.as_secs_f64() * 1000.0 / self.frames as f64;
            let input = if self.input_max.is_zero() {
                String::new()
            } else {
                format!(", input max {} ms", self.input_max.as_millis())
            };
            format!(
                "window {} frames in {seconds:.1} s: {} drawn in {active:.2} active s ({fps:.1} fps), build avg {average:.1} ms, max {:.1} ms, gap max {:.1} ms{input}, slow {}, budget {} ms{rss}",
                self.frames,
                self.active_frames,
                self.build_max.as_secs_f64() * 1000.0,
                self.gap_max.as_secs_f64() * 1000.0,
                self.slow_frames,
                FRAME_BUDGET.as_millis()
            )
        };
        self.window_start = at;
        self.frames = 0;
        self.build_total = Duration::ZERO;
        self.build_max = Duration::ZERO;
        self.gap_max = Duration::ZERO;
        self.input_max = Duration::ZERO;
        self.slow_frames = 0;
        self.active_total = Duration::ZERO;
        self.active_frames = 0;
        Some(line)
    }

    /// The frames counted since the last summary.
    pub fn frames(&self) -> u64 {
        self.frames
    }
}

/// Hover enter/leave times per control, so a tooltip can say how long it took to appear after the
/// pointer arrived and how long it took to disappear after the pointer left.
#[derive(Debug, Default)]
pub struct HoverTrace {
    entered: HashMap<String, Instant>,
    left: HashMap<String, Instant>,
    menu_opened: Option<Instant>,
}

impl HoverTrace {
    /// The pointer entered `id`.
    pub fn enter(&mut self, id: &str, at: Instant) {
        self.left.remove(id);
        self.entered.insert(id.to_string(), at);
    }

    /// The pointer left `id`.
    pub fn leave(&mut self, id: &str, at: Instant) {
        self.left.insert(id.to_string(), at);
    }

    /// Tells at every frame whether a menu is open. Only the change from closed to open is timed.
    pub fn menu_is_open(&mut self, open: bool, at: Instant) {
        self.menu_opened = open.then(|| self.menu_opened.unwrap_or(at));
    }

    /// Whether a menu opened after the pointer came to `id`: the tooltip of the button that opened a
    /// menu would cover the menu's rows. A row of the menu itself is entered later and keeps its tooltip.
    pub fn under_menu(&self, id: &str) -> bool {
        match (self.menu_opened, self.entered.get(id)) {
            (Some(opened), Some(entered)) => *entered < opened,
            _ => false,
        }
    }

    /// When the pointer entered `id`, if it did.
    pub fn entered_at(&self, id: &str) -> Option<Instant> {
        self.entered.get(id).copied()
    }

    /// How long after the pointer arrived the tooltip appeared. `None` if the pointer never entered.
    pub fn shown_after(&self, id: &str, at: Instant) -> Option<Duration> {
        self.entered
            .get(id)
            .map(|entered| at.saturating_duration_since(*entered))
    }

    /// How long after the pointer left the tooltip went away. `None` if it never left.
    pub fn hidden_after(&self, id: &str, at: Instant) -> Option<Duration> {
        self.left
            .get(id)
            .map(|left| at.saturating_duration_since(*left))
    }
}

/// The process's resident memory in whole megabytes, from `/proc/self/status` on Linux.
///
/// Only Linux is instrumented for now (the owner's order: get Linux functional first). Other
/// platforms report `None`, which drops the figure from the line instead of inventing one.
pub fn rss_mb() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb / 1024);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Times one action and writes its duration to the app log when it finishes, including on an early
/// return. Every action the window performs gets its own record this way (D220).
#[derive(Debug)]
pub struct ActionTimer {
    log: Arc<AppLog>,
    label: String,
    started: Instant,
    logged: bool,
}

impl ActionTimer {
    pub fn start(log: Arc<AppLog>, label: impl Into<String>) -> Self {
        ActionTimer {
            log,
            label: label.into(),
            started: Instant::now(),
            logged: false,
        }
    }

    /// Log the duration now and stop the timer.
    pub fn finish(mut self) -> Duration {
        let elapsed = self.started.elapsed();
        self.log_now(elapsed);
        elapsed
    }

    fn log_now(&mut self, elapsed: Duration) {
        if self.logged {
            return;
        }
        self.logged = true;
        self.log.event(
            "perf",
            &format!(
                "action {} in {:.1} ms",
                self.label,
                elapsed.as_secs_f64() * 1000.0
            ),
        );
    }
}

impl Drop for ActionTimer {
    fn drop(&mut self) {
        let elapsed = self.started.elapsed();
        self.log_now(elapsed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    #[test]
    fn frame_numbers_and_the_summary_report_the_budget() {
        let start = Instant::now();
        let mut stats = FrameStats::new(start);
        for i in 0..3 {
            let frame = stats.begin(start + Duration::from_millis(100 * i));
            stats.end(
                frame,
                Duration::from_millis(5 + i),
                Some(Duration::from_millis(9)),
            );
        }
        let summary = stats
            .summary_if_due(start + Duration::from_secs(10))
            .expect("a summary is due after ten seconds");
        assert!(summary.contains("3 frames in 10.0 s"), "{summary}");
        assert!(summary.contains("2 drawn in 0.20 active s"), "{summary}");
        assert!(summary.contains("10.0 fps"), "{summary}");
        assert!(summary.contains("build avg 6.0 ms"), "{summary}");
        assert!(summary.contains("max 7.0 ms"), "{summary}");
        assert!(summary.contains("input max 9 ms"), "{summary}");
        assert!(summary.contains("slow 0"), "{summary}");
        assert_eq!(stats.frames(), 0, "the summary opens a new window");
    }

    #[test]
    fn an_idle_window_reports_no_frames_instead_of_zero_fps() {
        let start = Instant::now();
        let mut stats = FrameStats::new(start);
        let summary = stats
            .summary_if_due(start + Duration::from_secs(10))
            .expect("a summary is due");
        assert!(
            summary.contains("window idle for 10.0 s, no frames"),
            "{summary}"
        );
    }

    #[test]
    fn a_slow_frame_is_counted_and_logged_at_most_once_a_second() {
        let start = Instant::now();
        let mut stats = FrameStats::new(start);
        let frame = stats.begin(start);
        let info = stats.end(frame, FRAME_BUDGET, None);
        assert!(info.slow);
        assert!(
            !stats.may_log_slow(start + Duration::from_millis(100)),
            "a second slow frame right after the first is not logged again"
        );
        assert!(
            stats.may_log_slow(start + Duration::from_millis(1_100)),
            "the next second may log one slow frame"
        );
        let frame = stats.begin(start + Duration::from_millis(1_200));
        assert!(stats.end(frame, FRAME_BUDGET * 2, None).slow);
        assert!(!stats.may_log_slow(start + Duration::from_millis(1_300)));
    }

    #[test]
    fn the_button_that_opened_a_menu_keeps_its_tooltip_back_and_the_rows_do_not() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut trace = HoverTrace::default();
        trace.enter("button", at(0));
        assert!(!trace.under_menu("button"), "no menu is open");
        trace.menu_is_open(true, at(10));
        trace.enter("row", at(20));
        trace.menu_is_open(true, at(30));
        assert!(trace.under_menu("button"));
        assert!(
            !trace.under_menu("row"),
            "the menu opened before the pointer came"
        );
        trace.menu_is_open(false, at(40));
        assert!(!trace.under_menu("button"), "the menu is closed again");
    }

    #[test]
    fn hover_delays_are_the_wait_before_show_and_after_leave() {
        let start = Instant::now();
        let mut trace = HoverTrace::default();
        trace.enter("format-button 3", start);
        assert_eq!(
            trace.shown_after("format-button 3", start + Duration::from_millis(500)),
            Some(Duration::from_millis(500))
        );
        trace.leave("format-button 3", start + Duration::from_millis(900));
        assert_eq!(
            trace.hidden_after("format-button 3", start + Duration::from_millis(1400)),
            Some(Duration::from_millis(500))
        );
        assert_eq!(trace.shown_after("never", start), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn resident_memory_is_read_from_the_process() {
        let mb = rss_mb().expect("Linux exposes VmRSS");
        assert!(mb > 0, "a running test process holds some memory");
    }

    #[test]
    fn every_action_timer_writes_one_record() {
        let dir = scratch_root().join(format!("regolith-perf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = Arc::new(AppLog::open(&dir).expect("a log"));
        {
            let _timer = ActionTimer::start(log.clone(), "save");
        }
        let text = std::fs::read_to_string(log.path()).unwrap();
        assert_eq!(
            text.matches("perf     action save").count(),
            1,
            "one action record: {text}"
        );
        assert!(text.contains("action save in "), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
