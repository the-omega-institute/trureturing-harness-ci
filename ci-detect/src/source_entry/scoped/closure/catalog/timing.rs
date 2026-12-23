use std::{
    io::Write,
    time::{Duration, Instant},
};

/// Relative timestamps; None models an unavailable timestamp.
/// Timing is written before stdout and the final diagnostic stderr.
pub struct Timing<C, W> {
    pub clock: C,
    pub sink: W,
}

pub fn realtime<W: Write>(sink: W) -> Timing<impl FnMut() -> Option<Duration>, W> {
    let origin = Instant::now();
    Timing {
        clock: move || Some(origin.elapsed()),
        sink,
    }
}

impl<C: FnMut() -> Option<Duration>, W: Write> Timing<C, W> {
    pub(super) fn measure<T, E>(
        &mut self,
        name: &str,
        action: impl FnOnce(&mut Self) -> Result<T, E>,
        failed: impl FnOnce(&T) -> bool,
    ) -> Result<T, E> {
        let start = (self.clock)();
        let result = action(self);
        let status = if result.as_ref().map(failed).unwrap_or(true) {
            "failed"
        } else {
            "passed"
        };
        if let Some(elapsed) = start.and_then(|s| (self.clock)()?.checked_sub(s))
            && elapsed >= Duration::from_secs(1)
        {
            // TimeSpan has 100 ns ticks. Only fixed ASCII stage names are used.
            let seconds = (elapsed.as_nanos() / 100) as f64 / 10_000_000.0;
            let _ = writeln!(
                self.sink,
                r#"{{"event":"gate_stage_timing","level":"information","scope":"admission-check","stage":"{name}","status":"{status}","elapsed_seconds":{seconds}}}"#
            );
        }
        result
    }
}
