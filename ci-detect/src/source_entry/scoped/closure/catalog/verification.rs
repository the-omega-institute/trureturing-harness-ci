//! Synchronous boundary between the validated scope and the two rule passes.
use super::{DescribeLatexRecord, Output, Result, Timing, dispatch, render, timing};
use crate::source_entry::scoped::{AuthenticatedModule, CheckedScope, Inputs};
use indexmap::IndexMap;
use std::{io::Write, path::Path, time::Duration};

/// A content rejection is reserved for ScribeVerificationException(1).
/// SDK infrastructure failures and ordinary exceptions keep their prefix.
pub enum ScribeFailure {
    Rejected(String),
    Infrastructure(String),
}

/// Borrow only the original snapshot and the authenticated report. Paths
/// selected by the plan are distinct from both the changes and Lean targets.
pub struct Verification<'a> {
    inputs: &'a Inputs,
    pub report: &'a IndexMap<String, AuthenticatedModule>,
    pub selected: Vec<&'a str>,
    pub projection_affected: bool,
}

impl Inputs {
    /// Original worktree files for Scribe selection and verification. Do not
    /// substitute report files or Inspector supplements for snapshot bytes.
    pub fn snapshot(&self) -> impl Iterator<Item = (&str, Option<&[u8]>)> {
        self.current
            .files
            .iter()
            .map(|(path, file)| (path.as_str(), file.body.as_deref()))
    }

    /// An indexed pin or analyzer can be absent from the worktree. Conversely,
    /// an untracked file has an inventory row but no Git index mode.
    pub fn index_modes(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.current
            .inventory
            .iter()
            .map(|(path, mode)| (path.as_str(), mode.as_deref()))
    }
}

impl Verification<'_> {
    pub fn changes(&self) -> &[String] {
        &self.inputs.paths
    }

    pub fn snapshot(&self) -> impl Iterator<Item = (&str, Option<&[u8]>)> {
        self.inputs.snapshot()
    }

    pub fn index_modes(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.inputs.index_modes()
    }
}

impl CheckedScope {
    /// The caller supplies the in-process Scribe verifier and the two syntax
    /// scanners. Even an empty selection may require projection verification.
    pub fn run<'a>(
        &self,
        managed: &Path,
        verify: impl FnOnce(
            Verification<'_>,
        )
            -> std::result::Result<&'a [DescribeLatexRecord<'a>], ScribeFailure>,
        count: impl FnMut(&str) -> Result<[i32; 8]>,
        scan: impl FnMut(&str) -> Result<Vec<Vec<u16>>>,
    ) -> Output {
        self.run_verified(
            managed,
            verify,
            |records| self.current_rules(managed, Some(records), count),
            scan,
        )
    }

    pub(in crate::source_entry::scoped::closure) fn run_verified<T>(
        &self,
        managed: &Path,
        verify: impl FnOnce(Verification<'_>) -> std::result::Result<T, ScribeFailure>,
        current: impl FnOnce(T) -> Output,
        scan: impl FnMut(&str) -> Result<Vec<Vec<u16>>>,
    ) -> Output {
        use dispatch::ScopedPass;
        match dispatch::scoped_pass(
            self.profile.is_some(),
            self.inputs.prepared.is_some(),
            self.inputs.baseline.is_some(),
        ) {
            ScopedPass::Incomplete => self.inputs.failure("missing protected comparison".into()),
            ScopedPass::Delta => self.delta_rules(managed, scan),
            ScopedPass::VerifyCurrent => {
                let rows = self.verify(&mut timing::realtime(std::io::stderr()), verify);
                match rows {
                    Ok(records) => current(records),
                    Err(output) => output,
                }
            }
        }
    }

    pub(super) fn verify<T, C: FnMut() -> Option<Duration>, W: Write>(
        &self,
        timing: &mut Timing<C, W>,
        verify: impl FnOnce(Verification<'_>) -> std::result::Result<T, ScribeFailure>,
    ) -> std::result::Result<T, Output> {
        timing
            .measure(
                "scribe-verify",
                |_| {
                    verify(Verification {
                        inputs: &self.inputs,
                        report: self.files(),
                        selected: self.plan().paths().collect(),
                        projection_affected: self.plan().projection_affected,
                    })
                },
                |_| false,
            )
            .map_err(|failure| match failure {
                ScribeFailure::Infrastructure(message) => self.inputs.failure(message),
                ScribeFailure::Rejected(message) => {
                    match render::json(None, &self.inputs.observations) {
                        Ok(stdout) => Output {
                            exit: 1,
                            stdout,
                            stderr: format!("{message}\n"),
                        },
                        Err(error) => self.inputs.failure(error),
                    }
                }
            })
    }
}
