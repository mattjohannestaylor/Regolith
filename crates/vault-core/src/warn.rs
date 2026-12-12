//! Durability warnings from the write paths, delivered where the caller can keep them.
//!
//! A folder-sync failure after a landed save is a warning, not a failed save: the bytes are
//! on disk, only the rename's durability is in question. The library crates have no log of
//! their own, so [`emit`] sends the warning to stderr (all a CLI or headless caller has) and,
//! when the window build has installed a sink with [`install`], to that sink too — the app
//! log, which is where a desktop user can actually find it (audit F2, D356).

use std::sync::{Arc, OnceLock};

type Sink = Arc<dyn Fn(&str) + Send + Sync>;

static SINK: OnceLock<Sink> = OnceLock::new();

/// Install the process-wide warning sink (the window build forwards it to the app log).
/// The first install wins; later calls are ignored, so a second caller cannot steal the
/// channel mid-run.
pub fn install(sink: impl Fn(&str) + Send + Sync + 'static) {
    let _ = SINK.set(Arc::new(sink));
}

/// Warn: to stderr always, and to the installed sink when there is one. `message` is the
/// detail without the `regolith:` prefix (the prefix is added for stderr here; the sink
/// receives the message as given).
pub fn emit(message: &str) {
    eprintln!("regolith: {message}");
    if let Some(sink) = SINK.get() {
        sink(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn emit_reaches_the_installed_sink() {
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&seen);
        install(move |message| captured.lock().expect("captured").push(message.to_string()));
        emit("warning: saved x but syncing its folder failed (test); the file is on disk");
        let seen = seen.lock().expect("captured");
        assert!(
            seen.iter()
                .any(|m| m.contains("syncing its folder failed (test)")),
            "the sink saw the warning: {seen:?}"
        );
    }
}
