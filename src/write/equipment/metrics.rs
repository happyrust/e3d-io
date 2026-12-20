//! Opt-in phase timings for equipment preview and commit, scoped to the current thread.
use serde_json::{json, Value};
use std::{cell::RefCell, collections::BTreeMap, time::Instant};

#[derive(Default)]
struct Stats {
    phases: BTreeMap<&'static str, f64>,
    scanned: u64,
}

thread_local! {
    static STATS: RefCell<Option<Stats>> = const { RefCell::new(None) };
}

pub(super) struct Measurement(bool);

impl Measurement {
    pub(super) fn start() -> Self {
        let enabled = std::env::var_os("E3DIO_WRITE_METRICS").as_deref() == Some("1".as_ref());
        if enabled {
            STATS.with_borrow_mut(|slot| *slot = Some(Stats::default()));
        }
        Self(enabled)
    }

    pub(super) fn finish(self, mut output: Value) -> Value {
        if self.0 {
            if let Some(stats) = STATS.take() {
                output["metrics"] = json!({
                    "phase_ms": stats.phases,
                    "full_scan_bytes": stats.scanned,
                });
            }
        }
        output
    }
}

impl Drop for Measurement {
    fn drop(&mut self) {
        if self.0 {
            STATS.take();
        }
    }
}

pub(in crate::write) struct Timer(&'static str, Option<Instant>);

pub(in crate::write) fn time(name: &'static str) -> Timer {
    Timer(
        name,
        STATS.with_borrow(|s| s.as_ref().map(|_| Instant::now())),
    )
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(start) = self.1 {
            record(self.0, start.elapsed());
        }
    }
}

pub(super) fn record(name: &'static str, elapsed: std::time::Duration) {
    STATS.with_borrow_mut(|s| {
        if let Some(stats) = s {
            *stats.phases.entry(name).or_default() += elapsed.as_secs_f64() * 1000.;
        }
    });
}

pub(super) fn scanned(bytes: u64) {
    STATS.with_borrow_mut(|s| {
        if let Some(stats) = s {
            stats.scanned += bytes;
        }
    });
}
