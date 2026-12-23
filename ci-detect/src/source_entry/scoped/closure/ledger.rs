//! SL-019 scans the original snapshot. Only the verified, optional TOWER
//! member is appended. Formal task discovery sees the snapshot alone.
use super::{CheckedScope, Finding, Result, Snapshot, manifest::Policy};
use crate::{
    gid::semantic_path,
    ledger,
    policy::{
        address::{self, Slot},
        generality,
        ledger::{Format, Route},
        ledger_scan::Options,
        status,
    },
    source_entry::{materials, process, rules},
    tower,
};
use std::{collections::HashSet, path::Path};

mod record;
mod scalar;
mod scan;
#[cfg(test)]
mod tests;

type Tasks = HashSet<Vec<u16>>;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

impl CheckedScope {
    pub(super) fn current_ledger(&self, managed: &Path) -> Result<Vec<Finding>> {
        findings(&self.inputs.current, &self.policy, managed)
    }
}

pub(super) fn tasks(snapshot: &Snapshot) -> Result<Tasks> {
    let mut formal: Vec<_> = snapshot
        .files
        .iter()
        .filter(|(p, _)| {
            generality::formal(&wide(p), &b"D5/".map(u16::from), &b".lean".map(u16::from))
        })
        .collect();
    formal.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
    let mut found = Tasks::new();
    for (_, entry) in formal {
        let text = wide(process::strict(entry.bytes())?);
        let mut start = 0;
        while let Some(offset) = status::next_task(&text, start) {
            start = offset + 8;
            found.insert(text[offset..start].to_vec());
        }
    }
    Ok(found)
}

fn format_issue(raw: &[u8]) -> Result<Option<String>> {
    let bom = raw.starts_with(b"\xef\xbb\xbf");
    let text = if bom {
        Vec::new()
    } else {
        wide(process::strict(raw)?)
    };
    let trailing = crate::policy::ledger::first_trailing(&text) < text.len();
    Ok(
        match ledger::check(&text, bom, trailing, raw.contains(&b'\r')) {
            (Format::Bom, _) => Some("structured artifact must not start with a BOM".into()),
            (Format::Whitespace, line) => Some(format!(
                "structured artifact has trailing whitespace on line {line}"
            )),
            (Format::Ending, _) => Some("structured artifact must end with exactly one LF".into()),
            (Format::Clean, _) => None,
        },
    )
}

fn tower_diagnostic(managed: &Path, raw: &[u8]) -> Result<Option<String>> {
    let program = managed.with_file_name("trureturing-admission");
    let reply = process::helper(
        managed,
        program
            .to_str()
            .ok_or("invalid admission executable path")?,
        &["tower-schema"],
        raw,
        64 * 1024,
    )?;
    if reply.code != 0 {
        return Err(format!(
            "TOWER schema reader failed: {}",
            String::from_utf8_lossy(&reply.error).trim_end()
        ));
    }
    let message: Option<String> = serde_json::from_slice(&reply.data)
        .map_err(|_| "TOWER schema reader returned invalid JSON")?;
    if message.as_deref() == Some("") {
        return Err("TOWER schema reader returned an empty diagnostic".into());
    }
    Ok(message)
}

fn findings(current: &Snapshot, policy: &Policy, managed: &Path) -> Result<Vec<Finding>> {
    let published = materials::published_tower(current, managed)?;
    let files = current
        .files
        .iter()
        .map(|(p, f)| (p.as_str(), f.bytes()))
        .chain(published.as_deref().map(|raw| ("tools/TOWER.yaml", raw)));
    let mut rows = Vec::new();
    let mut codes = None;
    for (path, raw) in files {
        if semantic_path::historical(path) != 0 {
            continue;
        }
        let route = ledger::classify(&wide(path), rules::resolved(path, policy)?);
        let governed = matches!(
            route,
            Route::Tower | Route::GovernedJson | Route::GovernedYaml
        );
        if governed && let Some(message) = format_issue(raw)? {
            rows.push(Finding::new(path, &message, None));
            continue;
        }
        if route == Route::Tower {
            if let Some(message) = tower_diagnostic(managed, raw)? {
                rows.push(Finding::new(
                    path,
                    &format!("invalid TOWER schema: {message}"),
                    None,
                ));
            }
            continue;
        }
        // The first non-skipped, non-tower file triggers the full TASK scan,
        // even if that file has no structured scanner.
        if codes.is_none() {
            codes = Some(tasks(current)?);
        }
        let mut scan = Scan {
            path,
            tasks: codes.as_ref().expect("initialized above"),
            rows: &mut rows,
        };
        match route {
            Route::Json | Route::GovernedJson => {
                let text = process::strict(raw)?.trim_start_matches('\u{feff}');
                match materials::document(text) {
                    Ok(doc) => {
                        scan.walk(doc.get().as_bytes(), "$", Slot::Entry, governed, governed)?
                    }
                    Err(_) if governed => scan.report("structured anomaly scan cannot parse JSON"),
                    Err(_) => (),
                }
            }
            Route::Yaml | Route::GovernedYaml => scan.yaml(process::strict(raw)?, governed)?,
            Route::Chronicle => scan.blocks(process::strict(raw)?)?,
            Route::Other => (),
            Route::Tower => unreachable!(),
        }
    }
    Ok(rows)
}

struct Scan<'a> {
    path: &'a str,
    tasks: &'a Tasks,
    rows: &'a mut Vec<Finding>,
}

impl Scan<'_> {
    fn report(&mut self, message: &str) {
        self.rows.push(Finding::new(self.path, message, None));
    }

    fn yaml(&mut self, text: &str, governed: bool) -> Result<()> {
        let value = match tower::yaml::parse_ledger(text) {
            Ok(v) => v,
            Err(e) => {
                self.report(&format!("structured anomaly scan cannot parse YAML: {e}"));
                return Ok(());
            }
        };
        // YamlSubsetParser serializes its ordered mapping before walking it.
        yaml_depth(&value, 0)?;
        let bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        let slot = address::yaml_root(
            &wide(self.path),
            &b"tools/ci/workflows/".map(u16::from),
            &b".github/workflows/".map(u16::from),
        );
        self.walk(&bytes, "$", slot, true, governed)
    }

    fn blocks(&mut self, mut text: &str) -> Result<()> {
        let mut index = 0;
        while let Some((_, after)) = text.split_once("<!-- STRATALINT-LEDGER\n") {
            let Some((body, tail)) = after.split_once("\n-->") else {
                break;
            };
            text = tail;
            index += 1;
            if let Ok(doc) = materials::document(body) {
                self.walk(
                    doc.get().as_bytes(),
                    &format!("ledger block {index}:$"),
                    Slot::None,
                    true,
                    false,
                )?;
            } else {
                self.report(&format!("invalid structured ledger block {index}"));
            }
        }
        Ok(())
    }
}

// SerializeToElement checks container depth before serializing the next
// value, including a scalar in the sixty-fourth mapping.
pub(super) fn yaml_depth(value: &tower::yaml::Value, depth: usize) -> Result<()> {
    use tower::yaml::Value;
    if depth == 64 {
        return Err("A possible object cycle was detected. This can either be due to a cycle or if the object depth is larger than the maximum allowed depth of 64. Consider using ReferenceHandler.Preserve on JsonSerializerOptions to support cycles. Path: $.".into());
    }
    match value {
        Value::Map(m) => m.values().try_for_each(|v| yaml_depth(v, depth + 1)),
        Value::List(a) => a.iter().try_for_each(|v| yaml_depth(v, depth + 1)),
        _ => Ok(()),
    }
}
