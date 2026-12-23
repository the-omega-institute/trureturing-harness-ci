use super::{Output, Result};
use crate::{policy::stage, stage_json};

// Issued catalog fields are nullable UTF-16, including isolated surrogates.
// Keep the original units through sorting and the JSON sizing pass.
#[derive(Debug)]
pub(super) struct Text(pub Option<Vec<u16>>);
impl From<&str> for Text {
    fn from(s: &str) -> Self {
        Self(Some(s.encode_utf16().collect()))
    }
}

#[derive(Debug)]
pub(super) struct Diagnostic {
    pub rule: i32,
    pub title: String,
    pub severity: i32,
    pub effect: i32,
    pub path: Text,
    pub message: Text,
}

#[derive(Debug)]
pub(super) struct Deferred {
    pub rule: u8,
    pub case: &'static str,
    pub title: &'static str,
}

#[derive(Default, Debug)]
pub(super) struct Stage {
    pub executed: Vec<i32>,
    pub skipped: Vec<i32>,
    pub deferred: Vec<Deferred>,
    pub diagnostics: Vec<Diagnostic>,
}
impl Stage {
    pub fn blocked(&self) -> bool {
        self.diagnostics.iter().any(|d| d.effect == 1)
    }
}
fn field(facts: &mut Vec<i32>, text: &mut Vec<u16>, input: &str) -> Result<()> {
    let start = text.len();
    text.extend(input.encode_utf16());
    facts.push(
        (text.len() - start)
            .try_into()
            .map_err(|_| "invalid native stage JSON length")?,
    );
    Ok(())
}
pub(super) fn json(rules: Option<&Stage>, plane: &[Diagnostic]) -> Result<Vec<u8>> {
    let empty = Stage::default();
    let stage = rules.unwrap_or(&empty);
    let mut facts = vec![i32::from(rules.is_some())];
    for n in [
        stage.executed.len(),
        stage.skipped.len(),
        stage.deferred.len(),
        stage.diagnostics.len(),
        plane.len(),
    ] {
        facts.push(
            n.try_into()
                .map_err(|_| "invalid native stage JSON length")?,
        );
    }
    let mut text = vec![];
    for id in stage.executed.iter().chain(&stage.skipped) {
        field(&mut facts, &mut text, &format!("SL-{id:03}"))?;
    }
    for row in &stage.deferred {
        field(&mut facts, &mut text, &format!("SL-{:03}", row.rule))?;
        field(&mut facts, &mut text, row.case)?;
        field(&mut facts, &mut text, row.title)?;
    }
    for d in stage.diagnostics.iter().chain(plane) {
        field(&mut facts, &mut text, &format!("SL-{:03}", d.rule))?;
        field(&mut facts, &mut text, &d.title)?;
        facts.extend([d.severity, d.effect]);
        for Text(value) in [&d.path, &d.message] {
            if let Some(units) = value {
                facts.push(
                    units
                        .len()
                        .try_into()
                        .map_err(|_| "invalid native stage JSON length")?,
                );
                text.extend_from_slice(units);
            } else {
                facts.push(-1);
            }
        }
    }
    let size = stage_json::render(&facts, &text, None).ok_or("invalid native stage JSON length")?;
    let mut output = vec![0; size];
    if stage_json::render(&facts, &text, Some(&mut output)) != Some(size) {
        return Err("invalid native stage JSON".into());
    }
    Ok(output)
}
pub(super) fn completed(stage: Stage, plane: &[Diagnostic]) -> Result<Output> {
    let stdout = json(Some(&stage), plane)?;
    let (exit, stderr) = findings(&stage, true)?;
    Ok(Output {
        exit,
        stdout,
        stderr,
    })
}

pub(super) fn decision(set: &Stage) -> Result<(i32, Vec<i32>)> {
    i32::try_from(set.diagnostics.len()).map_err(|_| "invalid native stage decision")?;
    let facts: Vec<_> = set
        .diagnostics
        .iter()
        .map(|d| stage::fact(d.rule, d.effect))
        .collect();
    stage::decide(&facts).ok_or_else(|| "invalid native stage decision".into())
}

pub(super) fn findings(set: &Stage, report: bool) -> Result<(i32, String)> {
    let (code, indices) = decision(set)?;
    let mut stderr = String::new();
    if report {
        for index in indices {
            let d = set
                .diagnostics
                .get(index as usize)
                .ok_or("invalid native stage diagnostic index")?;
            let mut text: Vec<_> = format!("SL-{:03} ", d.rule).encode_utf16().collect();
            text.extend_from_slice(d.path.0.as_deref().unwrap_or_default());
            text.extend(": ".encode_utf16());
            text.extend_from_slice(d.message.0.as_deref().unwrap_or_default());
            let line = stage::line(&text);
            i32::try_from(line.len()).map_err(|_| "invalid native stage line length")?;
            stderr.push_str(&String::from_utf16_lossy(&line));
        }
    }
    Ok((code & 3, stderr))
}

pub(super) fn failure(plane: &[Diagnostic], direct: bool, message: String) -> Output {
    let prefix = if direct {
        ""
    } else {
        "INFRASTRUCTURE_FAILURE "
    };
    match json(None, plane) {
        Ok(stdout) => Output {
            exit: 2,
            stdout,
            stderr: format!("{prefix}{message}\n"),
        },
        Err(error) => Output {
            exit: 2,
            stderr: format!("INFRASTRUCTURE_FAILURE {error}\n"),
            ..Output::default()
        },
    }
}
