//! The shared TRX writer counts all rows as executed. A classified guard
//! instead records NotExecuted, retaining the other observations and IDs.
use std::{
    io::{self, Write},
    path::Path,
    sync::Arc,
};
use trx_writer::{Run, Summary};

pub fn interrupted(
    run: Run<'_>,
    directory: &Path,
    guards: &[(&str, &str, Arc<str>)],
) -> io::Result<Summary> {
    let stage = tempfile::tempdir_in(directory)?;
    let summary = run.finish(stage.path())?;
    let mut xml = std::fs::read_to_string(stage.path().join("canonical.trx"))?;
    if summary.error != guards.len() {
        return Err(io::Error::other("inconsistent guard count"));
    }
    for (id, _, _) in guards {
        let key = format!("testId=\"{id}\"");
        let row = xml
            .find(&key)
            .ok_or_else(|| io::Error::other("missing guard"))?;
        let (header, _) = xml[row..]
            .split_once('>')
            .ok_or_else(|| io::Error::other("incomplete guard result"))?;
        let state = row
            + header
                .find("outcome=\"Error\"")
                .ok_or_else(|| io::Error::other("missing guard outcome"))?;
        xml.replace_range(
            state..state + "outcome=\"Error\"".len(),
            "outcome=\"NotExecuted\"",
        );
    }
    let total = summary.total;
    let executed = total - guards.len();
    let start = xml
        .rfind("<ResultSummary ")
        .ok_or_else(|| io::Error::other("missing summary"))?;
    xml.truncate(start);
    let outcome = if summary.failed > 0 {
        "Failed"
    } else {
        "Completed"
    };
    let mut report = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(
        report,
        r#"{xml}<ResultSummary outcome="{outcome}"><Counters total="{total}" executed="{executed}" passed="{}" failed="{}" error="0" timeout="0" aborted="0" notExecuted="{}"/></ResultSummary></TestRun>"#,
        summary.passed,
        summary.failed,
        guards.len()
    )?;
    report.as_file().sync_all()?;
    report
        .persist_noclobber(directory.join("canonical.trx"))
        .map_err(|e| e.error)?;
    Ok(summary)
}
