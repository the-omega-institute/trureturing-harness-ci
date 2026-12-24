//! Legacy timeout diagnostics are an ordered snapshot taken before cleanup.
//! The wire names refer to the original runner's outcomes. Record only
//! observations actually made by this invocation, never infer stream EOF
//! from process exit.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
pub(super) struct Observations(Arc<Mutex<State>>);
#[derive(Default)]
struct State {
    sequence: u64,
    fields: HashMap<&'static str, String>,
    bytes: HashMap<&'static str, usize>,
    stdin_failed: bool,
}
impl State {
    fn record(&mut self, key: &'static str, value: impl std::fmt::Display, cancelled: bool) {
        self.sequence += 1;
        self.fields.insert(
            key,
            format!("{value}#{}(cancel-requested={cancelled})", self.sequence),
        );
    }
    fn get(&self, k: &str) -> &str {
        self.fields.get(k).map(String::as_str).unwrap_or("unknown")
    }
    fn status(&self, k: &str) -> &str {
        if self.fields.contains_key(k) {
            "RanToCompletion"
        } else {
            "WaitingForActivation"
        }
    }
}
impl Observations {
    pub(super) fn new(streaming: bool) -> Self {
        let obs = Self::default();
        if !streaming {
            obs.record("stdout.bytes", 0);
        }
        obs.record("stderr.bytes", 0);
        obs
    }
    pub(super) fn record(&self, key: &'static str, value: impl std::fmt::Display) {
        self.0.lock().unwrap().record(key, value, false);
    }
    pub(super) fn stdin_closed(&self, failed: bool) {
        let mut state = self.0.lock().unwrap();
        state.record("stdin.close", "completed", false);
        state.stdin_failed = failed;
    }
    pub(super) fn read(&self, channel: &'static str, n: usize) {
        let mut state = self.0.lock().unwrap();
        let (bytes, eof) = if channel == "stderr" {
            ("stderr.bytes", "stderr.eof")
        } else {
            ("stdout.bytes", "stdout.eof")
        };
        if !state.fields.contains_key(bytes) {
            return;
        }
        if n == 0 {
            state.record(eof, "observed", false);
        } else {
            let total = state.bytes.entry(bytes).or_default();
            *total += n;
            let count = *total;
            state.record(bytes, count, false);
        }
    }
    pub(super) fn timeout(&self, program: &str, seconds: u64, exited: bool) -> String {
        let mut state = self.0.lock().unwrap();
        state.record("cancellation.callback", "invoked", true);
        if !exited {
            state.record(
                "exit-wait.complete",
                "threw(System.Threading.Tasks.TaskCanceledException)",
                true,
            );
        }
        state.record(
            "has-exited.before-cleanup",
            format!("{exited}(cancel-before=true)"),
            true,
        );
        let entries = [
            "stdin",
            "stdin.write",
            "stdin.flush",
            "stdin.close",
            "stdout.bytes",
            "stdout.eof",
            "stdout.complete",
            "stderr.bytes",
            "stderr.eof",
            "stderr.complete",
            "exit-wait.complete",
            "cancellation.callback",
            "has-exited.before-cleanup",
        ]
        .iter()
        .map(|k| format!("{k}={}", state.get(k)))
        .collect::<Vec<_>>()
        .join("; ");
        let stdin = if state.stdin_failed {
            "Faulted"
        } else if state.fields.contains_key("stdin") {
            "RanToCompletion"
        } else {
            state.status("stdin.close")
        };
        let wait = if exited {
            "RanToCompletion"
        } else {
            "Canceled"
        };
        format!(
            "{program} timed out after {seconds} seconds; completion observations [record-order-only; unknown=not-observed; snapshot=non-atomic-before-cleanup; exception-site=completion-arbitration; exception-type=System.Threading.Tasks.TaskCanceledException; exception-message=A task was canceled.; token=shared-linked; caller-cancel-requested=false; {entries}; stdout.bytes.before-cancel={}; stderr.bytes.before-cancel={}; task-status-sampled-before-cleanup: stdout={}, stderr={}, stdin={stdin}, exit-wait={wait}]",
            state.get("stdout.bytes"),
            state.get("stderr.bytes"),
            state.status("stdout.complete"),
            state.status("stderr.complete")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherited_input_preserves_the_observed_reader_order() {
        for early_read in [true, false] {
            let obs = Observations::new(true);
            if early_read {
                obs.read("stderr", 17);
            }
            obs.record("stdin", "not-redirected");
            if !early_read {
                obs.read("stderr", 17);
            }
            let message = obs.timeout("git", 120, false);
            let (read, input) = if early_read { (2, 3) } else { (3, 2) };
            assert!(message.contains(&format!("stdin=not-redirected#{input}(")));
            for field in ["stderr.bytes", "stderr.bytes.before-cancel"] {
                assert!(message.contains(&format!("{field}=17#{read}(")));
            }
            assert!(message.contains("stdout.bytes=unknown"));
            assert!(message.contains("stdin.write=unknown"));
        }
    }
}
