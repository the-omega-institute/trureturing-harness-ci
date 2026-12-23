//! Explicit-command boundary, distinct from certificate / full-admission rendering.
use super::*;
use render::{findings, json};
fn render_stage(
    result: Result<Completed>,
    plane: &[render::Diagnostic],
    report: bool,
) -> Result<Output> {
    match result {
        Err(message) => Ok(render::failure(plane, true, message)),
        Ok(set) => {
            let (exit, stderr) = findings(&set, report)?;
            Ok(Output {
                exit,
                stdout: json(Some(&set), plane)?,
                stderr,
            })
        }
    }
}

pub enum Canonical {
    Accepted,
    Failure(String),
}

// A failed context construction is outside RuleCatalog's catch and before
// current canonicalization. A returned catalog failure is still an outcome.
fn passes<C: FnMut() -> Option<Duration>, W: Write>(
    timing: &mut Timing<C, W>,
    plane: &[render::Diagnostic],
    run: impl FnOnce(&mut Timing<C, W>) -> std::result::Result<Result<Completed>, Output>,
) -> std::result::Result<Result<Completed>, Output> {
    timing
        .measure(
            "rule-passes",
            |clock| {
                let outcome = run(clock)?;
                let blocked = match &outcome {
                    Err(_) => true,
                    Ok(set) => {
                        render::decision(set)
                            .map_err(|e| render::failure(plane, false, e))?
                            .0
                            & 4
                            != 0
                    }
                };
                Ok((outcome, blocked))
            },
            |(_, blocked)| *blocked,
        )
        .map(|(result, _)| result)
}

fn finish(
    result: Result<Completed>,
    plane: &[render::Diagnostic],
    canonical: Option<Canonical>,
) -> Output {
    let current = canonical.is_some();
    let failure = |e| render::failure(plane, false, e);
    let report = !matches!(canonical, Some(Canonical::Failure(_)));
    let mut output = match render_stage(result, plane, report) {
        Ok(output) => output,
        Err(e) => return failure(e),
    };
    if let Some(Canonical::Failure(message)) = canonical {
        output.exit = 2;
        output.stderr = format!("INFRASTRUCTURE_FAILURE {message}\n");
    }
    // RenderExplicit checks the range before writing either stream.
    if current && output.exit == 3 {
        return Output {
            exit: 2,
            stderr:
                "INFRASTRUCTURE_FAILURE output: explicit command returned an invalid exit code\n"
                    .into(),
            ..Output::default()
        };
    }
    output
}

/// Starts after scribe-verify. prepare creates the current context callbacks.
/// A returned canonical failure differs from a thrown validation error.
pub fn check_current<C, W, P, B>(
    timing: &mut Timing<C, W>,
    plane: &[render::Diagnostic],
    prepare: impl FnOnce() -> Result<(P, B)>,
    canonicalize: impl FnOnce() -> Result<Canonical>,
) -> Output
where
    C: FnMut() -> Option<Duration>,
    W: Write,
    P: FnMut() -> Result<Vec<Diagnostic>>,
    B: FnMut(u8) -> Result<Vec<Finding>>,
{
    let result = passes(timing, plane, |clock| {
        let (paths, body) = prepare().map_err(|e| render::failure(plane, false, e))?;
        Ok(current(clock, paths, body))
    });
    let result = match result {
        Ok(result) => result,
        Err(output) => return output,
    };
    let canonical = timing.measure(
        "canonicalization",
        |_| canonicalize(),
        |c| matches!(c, Canonical::Failure(_)),
    );
    match canonical {
        Ok(c) => finish(result, plane, Some(c)),
        Err(e) => render::failure(plane, false, e),
    }
}

/// Starts after topology and bootstrap. prepare may return the existing
/// CheckedScope::delta_context failure with its original streams.
pub fn check_delta<'a, C, W>(
    timing: &mut Timing<C, W>,
    plane: &[render::Diagnostic],
    prepare: impl FnOnce() -> std::result::Result<DeltaRuleContext<'a>, Output>,
    mut body: impl FnMut(&DeltaRuleContext<'a>, DeltaRule) -> Result<Vec<Finding>>,
) -> Output
where
    C: FnMut() -> Option<Duration>,
    W: Write,
{
    match passes(timing, plane, |clock| {
        let ctx = prepare()?;
        Ok(delta(clock, &ctx, |rule| body(&ctx, rule)))
    }) {
        Ok(result) => finish(result, plane, None),
        Err(output) => output,
    }
}
