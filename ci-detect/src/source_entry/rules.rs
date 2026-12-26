use super::{
    Result, Snapshot,
    manifest::Policy,
    materials,
    render::{Diagnostic, Stage},
    scoped,
};
use crate::{
    coordinates::{self, Event},
    current_capacity::{self, snapshot},
    finding_order,
    gid::semantic_path,
    git_release::Changes,
    policy::{self, source_catalog},
};
use std::{cell::RefCell, path::Path};
use unicode_general_category::{GeneralCategory as Category, get_general_category};

// Same descriptors and priority as the source subset of RuleCatalog.
pub(super) const PRIORITY: &[u8] = &[
    22, 23, 2, 12, 31, 26, 6, 25, 4, 10, 11, 21, 28, 15, 19, 8, 20, 1, 17, 3, 30, 32, 34,
];

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Finding {
    path: String,
    message: String,
    observe: bool,
}

fn capacity(data: Option<Vec<u8>>, delta: bool) -> Result<Vec<Finding>> {
    let input = data.ok_or("invalid native capacity snapshot")?;
    let mut output = vec![];
    if delta {
        current_capacity::run_delta(&input[..], &mut output)
    } else {
        current_capacity::run(&input[..], &mut output)
    }
    .map_err(|e| e.to_string())?;
    serde_json::from_slice(&output).map_err(|e| e.to_string())
}
fn stamp(stage: &mut Stage, findings: &[Finding]) -> Result<()> {
    for row in findings {
        let (severity, effect) = source_catalog::stamp(2, 1, if row.observe { 0 } else { -1 })
            .ok_or("invalid native finding metadata")?;
        stage.diagnostics.push(Diagnostic {
            rule: 3,
            title: "Capacity pressure".into(),
            severity,
            effect,
            path: row.path.as_str().into(),
            message: row.message.as_str().into(),
        });
    }
    Ok(())
}
fn wide<'a>(paths: impl Iterator<Item = &'a String>) -> Vec<Vec<u16>> {
    paths.map(|p| p.encode_utf16().collect()).collect()
}
fn views(names: &[Vec<u16>]) -> Vec<&[u16]> {
    names.iter().map(Vec::as_slice).collect()
}
fn lines(bytes: &[u8]) -> Option<u32> {
    text_lines(std::str::from_utf8(bytes).ok()?)
}
fn text_lines(text: &str) -> Option<u32> {
    policy::artifact_lines(&text.encode_utf16().collect::<Vec<_>>())
        .try_into()
        .ok()
}
fn current_findings(current: &Snapshot, names: &[&[u16]], managed: &Path) -> Result<Vec<Finding>> {
    let selection = match materials::read(current, managed) {
        Ok(rows) => rows,
        Err(materials::Failure::Invalid(message)) => {
            return Ok(vec![Finding {
                path: materials::registry(current).into(),
                message,
                observe: false,
            }]);
        }
        Err(materials::Failure::Infrastructure(message)) => return Err(message),
    };
    let materials = wide(selection.iter().map(|(p, _)| p));
    let request = snapshot::current([800, 1000, 192], names, &views(&materials), |i| {
        lines(&selection[i].1)
    });
    capacity(request, false)
}

fn delta_findings(
    names: &[&[u16]],
    baseline: &Snapshot,
    changes: &Changes,
    count: impl FnMut(usize) -> Option<u32>,
) -> Result<Vec<Finding>> {
    let original = wide(baseline.files.keys());
    let entries = wide(changes.keys());
    let kinds: Vec<_> = changes.values().map(|&n| i32::from(n)).collect();
    let request = snapshot::delta(
        [3000, 96, 192],
        names,
        &views(&original),
        &views(&entries),
        &kinds,
        count,
    );
    capacity(request, true)
}

fn scoped_rows(rows: Vec<Finding>) -> Vec<scoped::Finding> {
    rows.into_iter()
        .map(|row| scoped::Finding::new(&row.path, &row.message, row.observe.then_some(0)))
        .collect()
}

pub(super) fn current_capacity(current: &Snapshot, managed: &Path) -> Result<Vec<scoped::Finding>> {
    let names = wide(current.files.keys());
    current_findings(current, &views(&names), managed).map(scoped_rows)
}

pub(super) fn delta_capacity(
    current: &Snapshot,
    baseline: &Snapshot,
    changes: &Changes,
) -> Result<Vec<scoped::Finding>> {
    let names = wide(current.files.keys());
    // The snapshot writer stops at the first failed line-count request.
    // Preserve that Text error separately from a malformed capacity request.
    let mut failure = None;
    let result = delta_findings(&views(&names), baseline, changes, |i| {
        let (path, file) = current.files.get_index(i)?;
        let text = if semantic_path::historical(path) >= 2 {
            ""
        } else {
            super::process::strict(file.bytes())
                .map_err(|e| failure = Some(e))
                .ok()?
        };
        text_lines(text)
    });
    match failure {
        Some(error) => Err(error),
        None => result.map(scoped_rows),
    }
}

fn stratum(s: &str) -> Option<i32> {
    let key = s.trim();
    if let Ok(value) = key.parse::<i32>() {
        return Some(value);
    }
    key.split(',').try_fold(0, |bits, part| {
        let i = match part.trim() {
            "S0" => 0,
            "S1" => 1,
            "S2" => 2,
            "S3" => 3,
            "S4" => 4,
            _ => return None,
        };
        Some(bits | i)
    })
}

pub(super) fn path_findings(current: &Snapshot, policy: &Policy) -> Result<Vec<Diagnostic>> {
    let names = wide(current.files.keys());
    let mut rows = Vec::new();
    paths(current, &views(&names), policy, &mut rows)?;
    Ok(rows)
}

fn paths(
    current: &Snapshot,
    names: &[&[u16]],
    policy: &Policy,
    out: &mut Vec<Diagnostic>,
) -> Result<()> {
    validate_paths(
        3,
        names,
        |i| current.files.get_index(i).map(|(p, _)| p.as_str()),
        policy,
        out,
    )
}

// The content delegates call Validate on one path. A composition diagnostic
// belongs to the complete inventory and must not suppress a valid file.
pub(super) fn valid_path(path: &str, policy: &Policy) -> Result<bool> {
    Ok(path_issues(path, policy)?.is_empty())
}

pub(super) fn path_issues(path: &str, policy: &Policy) -> Result<Vec<Diagnostic>> {
    let name: Vec<_> = path.encode_utf16().collect();
    let mut issues = Vec::new();
    validate_paths(0, &[&name], |_| Some(path), policy, &mut issues)?;
    Ok(issues)
}

pub(super) fn resolved(path: &str, policy: &Policy) -> Result<bool> {
    Ok(valid_path(path, policy)? && crate::gid::resolved_gid(path).is_some())
}

fn validate_paths<'a>(
    mode: u32,
    names: &[&[u16]],
    lookup: impl Fn(usize) -> Option<&'a str>,
    policy: &Policy,
    out: &mut Vec<Diagnostic>,
) -> Result<()> {
    let diagnostics = RefCell::new(out);
    finding_order::evaluate_with(
        mode,
        names,
        &|event, index, x, y, first, second| {
            let path = lookup(index as usize).ok_or(())?;
            let flags = match event {
                Event::Scope => 1,
                Event::Match => return Ok(policy.lookup(if x.is_empty() { path } else { x })),
                Event::Letters => u32::from(x.encode_utf16().all(|unit| {
                    unit <= 127
                        || char::from_u32(unit.into()).is_some_and(|c| {
                            matches!(
                                get_general_category(c),
                                Category::UppercaseLetter
                                    | Category::LowercaseLetter
                                    | Category::TitlecaseLetter
                                    | Category::ModifierLetter
                                    | Category::OtherLetter
                            )
                        })
                })),
                Event::Domain => {
                    let parsed = stratum(x);
                    let found = if parsed.is_some() || x.is_empty() {
                        policy.domains.get(y)
                    } else {
                        None
                    };
                    return Ok((
                        u32::from(parsed.is_some()) | (2 * u32::from(found.is_some())),
                        parsed.unwrap_or_default(),
                        found.copied().unwrap_or_default(),
                    ));
                }
                Event::Artifact | Event::PathSelector => match policy.evidence.get(x) {
                    Some((selectors, _)) if event == Event::Artifact => {
                        1 | (2 * u32::from(selectors.iter().any(|s| s == y)))
                    }
                    Some((_, paths)) => u32::from(paths.iter().any(|s| s == y)),
                    None => 0,
                },
                Event::Shape | Event::Policy => {
                    diagnostics.borrow_mut().push(Diagnostic {
                        rule: event as i32,
                        title: if event == Event::Policy {
                            "Machine field and GID grammar"
                        } else {
                            y
                        }
                        .to_owned(),
                        severity: first,
                        effect: second,
                        path: path.into(),
                        message: x.into(),
                    });
                    0
                }
            };
            Ok((flags, first, second))
        },
        2,
        1,
    )
    .map_err(|_| "invalid native repository entry decision".into())
}

pub(super) fn evaluate(
    current: &Snapshot,
    baseline: Option<&Snapshot>,
    changes: &Changes,
    policy: &Policy,
    managed: &Path,
) -> Result<Stage> {
    let names = wide(current.files.keys());
    let paths_now = views(&names);
    let findings = current_findings(current, &paths_now, managed)?;
    let mut mask = 0;
    if baseline.is_some() {
        let inputs = materials::build_inputs(current, managed)?;
        for path in changes.keys() {
            mask = coordinates::source_impact(path, mask, inputs.contains(path));
        }
    }
    let stages: Vec<_> =
        policy::source_stages(baseline.is_some(), true, mask & 1 != 0, mask & 2 != 0)
            .into_iter()
            .map(i32::from)
            .collect();
    let plan = source_catalog::plan(&stages, PRIORITY).ok_or("invalid native source plan")?;
    let (actions, ids) = plan.split_at(stages.len() + 1);
    let mut result = Stage {
        executed: ids[..2].to_vec(),
        skipped: ids[2..].to_vec(),
        ..Stage::default()
    };
    for step in actions {
        match step {
            0 => stamp(&mut result, &findings)?,
            1 => {
                let base = baseline.ok_or("source delta requires a protected snapshot")?;
                let rows = delta_findings(&paths_now, base, changes, |i| {
                    lines(current.files.get_index(i)?.1.bytes())
                })?;
                stamp(&mut result, &rows)?;
            }
            2 => paths(current, &paths_now, policy, &mut result.diagnostics)?,
            _ => return Err("unknown source stage".into()),
        }
    }
    Ok(result)
}
