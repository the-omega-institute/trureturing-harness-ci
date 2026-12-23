use super::{Output, Result};
use crate::{policy::stage, stage_json};

pub(super) struct Diagnostic {
    pub rule: i32,
    pub title: String,
    pub severity: i32,
    pub effect: i32,
    pub path: String,
    pub message: String,
}

#[derive(Default)]
pub(super) struct Stage {
    pub executed: Vec<i32>,
    pub skipped: Vec<i32>,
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
        0,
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
    for d in stage.diagnostics.iter().chain(plane) {
        field(&mut facts, &mut text, &format!("SL-{:03}", d.rule))?;
        field(&mut facts, &mut text, &d.title)?;
        facts.extend([d.severity, d.effect]);
        field(&mut facts, &mut text, &d.path)?;
        field(&mut facts, &mut text, &d.message)?;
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
    let facts: Vec<_> = stage
        .diagnostics
        .iter()
        .map(|d| match (d.effect, d.rule) {
            (1, _) => 1,
            (2, 22) => 3,
            (2, _) => 2,
            _ => 0,
        })
        .collect();
    let (code, indices) = stage::decide(&facts).ok_or("invalid native stage decision")?;
    let mut stderr = String::new();
    for i in indices {
        let d = &stage.diagnostics[i as usize];
        let line = format!("SL-{:03} {}: {}", d.rule, d.path, d.message);
        stderr.push_str(&String::from_utf16_lossy(&stage::line(
            &line.encode_utf16().collect::<Vec<_>>(),
        )));
    }
    Ok(Output {
        exit: code & 3,
        stdout,
        stderr,
    })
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
