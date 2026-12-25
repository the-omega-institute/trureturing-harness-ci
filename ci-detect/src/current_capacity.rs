use crate::policy;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{Read, Write};

pub(crate) mod snapshot;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Counts {
    soft: u32,
    hard: u32,
    tolerance: u32,
    artifacts: Vec<Row>,
    directories: Vec<Row>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    path: String,
    count: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Finding {
    path: String,
    message: String,
    observe: bool,
}

/// The caller supplies registered, ordered counts and the limits shared by the other SL-003 callers.
pub fn run(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let Counts {
        soft,
        hard,
        tolerance,
        artifacts,
        directories,
    } = serde_json::from_reader(input)?;
    if soft > hard {
        return Err("invalid artifact capacity limits".into());
    }
    let mut findings = Vec::new();
    for (directory, rows) in [(false, artifacts), (true, directories)] {
        for Row { path, count } in rows {
            let level = policy::current_capacity(count, soft, hard, directory, tolerance);
            let message = match (level, directory) {
                (0, _) => continue,
                (1, false) => {
                    format!("artifact spans {count} lines (soft limit {soft}, hard limit {hard})")
                }
                (2, false) => format!("artifact exceeds {hard} lines"),
                (2, true) => {
                    format!("directory contains {count} files (repository tolerance {tolerance})")
                }
                _ => return Err("invalid current capacity result".into()),
            };
            findings.push(Finding {
                path,
                message,
                observe: level == 1,
            });
        }
    }
    serde_json::to_writer(output, &findings)?;
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Delta<K = Kind> {
    document: u32,
    limit: usize,
    tolerance: usize,
    changes: Vec<Change<K>>,
    directories: Vec<Directory>,
}

#[derive(Deserialize)]
enum Kind {
    Added,
    Modified,
    Deleted,
    Copied,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Change<K = Kind> {
    path: String,
    kind: K,
    // Require an explicit null when the candidate body is missing.
    #[serde(deserialize_with = "Option::deserialize")]
    lines: Option<u32>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Directory {
    path: String,
    present: Vec<bool>,
}

pub fn run_delta(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let Delta {
        document,
        limit,
        tolerance,
        changes,
        directories,
    }: Delta = serde_json::from_reader(input)?;
    if limit > tolerance {
        return Err("invalid directory capacity limits".into());
    }
    let mut touched = HashSet::new();
    let mut findings = Vec::new();
    for Change { path, kind, lines } in &changes {
        touched.insert(path.rsplit_once('/').map_or(".", |(parent, _)| parent));
        if policy::library_document_blocks(
            matches!(kind, Kind::Added),
            matches!(kind, Kind::Modified),
            path.starts_with("Library/"),
            path.rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md")),
            *lines,
            document,
        ) {
            let count = lines.ok_or("missing document count")?;
            findings.push(Finding {
                path: path.clone(),
                message: format!("library document spans {count} lines (hard limit {document}); split material into separate notes and link related notes"),
                observe: false,
            });
        }
    }
    for Directory { path, present } in directories {
        let count = present.len();
        let level = policy::delta_directory(touched.contains(path.as_str()), &present, limit);
        let message = match level {
            0 => continue,
            1 => format!(
                "directory is overfull at {count} files (admission limit {limit}, repository tolerance {tolerance}), but this change introduced no capacity-counted path absent from the protected baseline; split per CLAUDE.md 8"
            ),
            2 => format!(
                "directory contains {count} files (admission limit {limit}, repository tolerance {tolerance}; split per CLAUDE.md 8)"
            ),
            _ => return Err("invalid delta capacity result".into()),
        };
        findings.push(Finding {
            path,
            message,
            observe: level == 1,
        });
    }
    serde_json::to_writer(output, &findings)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceFacts {
    protected: bool,
    recheck: bool,
    changed: bool,
    affected: bool,
}

pub fn stages(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let SourceFacts {
        protected,
        recheck,
        changed,
        affected,
    } = serde_json::from_reader(input)?;
    let plan = policy::source_stages(protected, recheck, changed, affected);
    serde_json::to_writer(output, &plan)?;
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Audit {
    hard: u32,
    limit: u32,
    tolerance: u32,
    artifacts: Vec<Row>,
    directories: Vec<Row>,
}

// The repository audit receives the complete index, including data files.
pub(crate) fn index_audit_request(files: &[(String, u32)]) -> impl Serialize {
    use crate::capacity_facts;
    let names: Vec<Vec<_>> = files
        .iter()
        .map(|(path, _)| path.encode_utf16().collect())
        .collect();
    let paths: Vec<_> = names.iter().map(Vec::as_slice).collect();
    let artifacts = files
        .iter()
        .zip(&paths)
        .filter(|(_, path)| capacity_facts::exclusions(path) & 2 == 0)
        .map(|((path, count), _)| Row {
            path: path.clone(),
            count: *count,
        })
        .collect();
    let directories = capacity_facts::groups(&paths, None, true)
        .into_iter()
        .map(|(name, group)| Row {
            path: String::from_utf16_lossy(name),
            count: group.count as u32,
        })
        .collect();
    Audit {
        hard: 1000,
        limit: 96,
        tolerance: 192,
        artifacts,
        directories,
    }
}

// Only the CLI sorts the combined findings. audit-counts keeps input order.
pub(crate) fn index_audit_reply(data: &[u8]) -> Result<Vec<(String, String)>, String> {
    const INVALID: &str = "invalid audit-counts diagnostics";
    let mut rows: Vec<Finding> = serde_json::from_slice(data).map_err(|_| INVALID)?;
    if rows
        .iter()
        .any(|row| row.path.is_empty() || row.message.is_empty())
    {
        return Err(INVALID.into());
    }
    rows.sort_by(|a, b| {
        a.path
            .encode_utf16()
            .cmp(b.path.encode_utf16())
            .then_with(|| a.message.encode_utf16().cmp(b.message.encode_utf16()))
    });
    Ok(rows
        .into_iter()
        .map(|row| (row.path, row.message))
        .collect())
}

pub fn audit(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let Audit {
        hard,
        limit,
        tolerance,
        artifacts,
        directories,
    } = serde_json::from_reader(input)?;
    if limit > tolerance {
        return Err("invalid audit capacity limits".into());
    }
    let mut findings = Vec::new();
    for (directory, rows) in [(false, artifacts), (true, directories)] {
        for Row { path, count } in rows {
            if !policy::capacity_audit_blocks(count, hard, directory, tolerance) {
                continue;
            }
            let message = if directory {
                format!(
                    "directory contains {count} files (admission limit {limit}, repository tolerance {tolerance}; split per CLAUDE.md 8)"
                )
            } else {
                format!("artifact spans {count} lines (hard limit {hard})")
            };
            findings.push(Finding {
                path,
                message,
                observe: false,
            });
        }
    }
    serde_json::to_writer(output, &findings)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn source_order_and_recheck_for_every_combination() {
        for mask in 0..16 {
            let request = json!({
                "protected":mask & 8 != 0, "recheck":mask & 4 != 0,
                "changed":mask & 2 != 0, "affected":mask & 1 != 0,
            });
            let mut buf = Vec::new();
            stages(&serde_json::to_vec(&request).unwrap()[..], &mut buf).unwrap();
            let expected = match mask {
                9 | 11 | 13 | 14 | 15 => "[1,2]",
                _ => "[2]",
            };
            assert_eq!(buf, expected.as_bytes());
        }
        assert!(stages(&b"{}"[..], Vec::new()).is_err());
    }

    #[test]
    fn index_audit_only_reports_strict_hard_limit_violations() {
        let request = json!({
            "hard":1000, "limit":96, "tolerance":192,
            "artifacts":[{"path":"ok","count":1000},{"path":"long","count":1001}],
            "directories":[{"path":"ok","count":192},{"path":".","count":193}]
        });
        let mut buf = Vec::new();
        audit(&serde_json::to_vec(&request).unwrap()[..], &mut buf).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&buf).unwrap(),
            json!([
                {"Path":"long","Message":"artifact spans 1001 lines (hard limit 1000)","Observe":false},
                {"Path":".","Message":"directory contains 193 files (admission limit 96, repository tolerance 192; split per CLAUDE.md 8)","Observe":false}
            ])
        );
    }

    #[test]
    fn document_findings_precede_touched_directory_findings() {
        let request = json!({
            "document":3000,"limit":2,"tolerance":4,
            "changes":[
                {"path":"Library/a.md","kind":"Modified","lines":3000},
                {"path":"Library/z.Md","kind":"Added","lines":3001},
                {"path":"Library/a.md.bak","kind":"Added","lines":3001},
                {"path":"library/lower.md","kind":"Added","lines":3001},
                {"path":"Library/missing.md","kind":"Modified","lines":null},
                {"path":"Library/copy.md","kind":"Copied","lines":3001},
                {"path":"Library/d.md","kind":"Deleted","lines":3001},
                {"path":"Library/b.md","kind":"Modified","lines":3002},
                {"path":"root","kind":"Deleted","lines":null}
            ],
            "directories":[
                {"path":"unrelated","present":[true,true,false]},
                {"path":".","present":[true,true,true]},
                {"path":"library","present":[true,false]},
                {"path":"Library","present":[true,true,false]}
            ]
        });
        let mut buf = Vec::new();
        run_delta(&serde_json::to_vec(&request).unwrap()[..], &mut buf).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&buf).unwrap(),
            json!([
                {"Path":"Library/z.Md","Message":"library document spans 3001 lines (hard limit 3000); split material into separate notes and link related notes","Observe":false},
                {"Path":"Library/b.md","Message":"library document spans 3002 lines (hard limit 3000); split material into separate notes and link related notes","Observe":false},
                {"Path":".","Message":"directory is overfull at 3 files (admission limit 2, repository tolerance 4), but this change introduced no capacity-counted path absent from the protected baseline; split per CLAUDE.md 8","Observe":true},
                {"Path":"Library","Message":"directory contains 3 files (admission limit 2, repository tolerance 4; split per CLAUDE.md 8)","Observe":false}
            ])
        );
    }

    #[test]
    fn refuses_partial_delta_and_unknown_change_kinds() {
        for change in [
            json!({"path":"Library/a.md", "kind":"Modified"}),
            json!({"path":"Library/a.md", "kind":"Unknown", "lines":3001}),
            json!({"path":"Library/a.md", "kind":"Added", "lines":-1}),
        ] {
            let request = json!({
                "document":3000,"limit":96,"tolerance":192,"changes":[change],"directories":[]
            });
            let mut buf = Vec::new();
            assert!(run_delta(&serde_json::to_vec(&request).unwrap()[..], &mut buf).is_err());
            assert!(buf.is_empty());
        }
    }

    #[test]
    fn preserves_order_and_classifies_both_limits() {
        let request = json!({
            "soft":800,"hard":1000,"tolerance":192,
            "artifacts":[{"path":"ok","count":800},{"path":"z","count":801},
                {"path":"a","count":1000},{"path":"a\nb","count":1001}],
            "directories":[{"path":"ok","count":192},{"path":".","count":193}]
        });
        let mut buf = vec![];
        run(&serde_json::to_vec(&request).unwrap()[..], &mut buf).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&buf).unwrap(),
            json!([
                {"Path":"z","Message":"artifact spans 801 lines (soft limit 800, hard limit 1000)","Observe":true},
                {"Path":"a","Message":"artifact spans 1000 lines (soft limit 800, hard limit 1000)","Observe":true},
                {"Path":"a\nb","Message":"artifact exceeds 1000 lines","Observe":false},
                {"Path":".","Message":"directory contains 193 files (repository tolerance 192)","Observe":false}
            ])
        );
    }

    #[test]
    fn refuses_inconsistent_bounds_and_partial_counts() {
        for data in [
            r#"{"soft":3,"hard":2,"tolerance":1,"artifacts":[],"directories":[]}"#,
            r#"{"soft":1,"hard":2,"tolerance":1,"artifacts":[{"path":"x","count":-1}],"directories":[]}"#,
            r#"{"soft":1,"hard":2,"tolerance":1,"artifacts":[]}"#,
        ] {
            let mut buf = vec![];
            assert!(run(data.as_bytes(), &mut buf).is_err());
            assert!(buf.is_empty());
        }
    }
}
