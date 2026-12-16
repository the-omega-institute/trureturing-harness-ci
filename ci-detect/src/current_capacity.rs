use crate::policy;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Counts {
    soft: u32,
    hard: u32,
    tolerance: u32,
    artifacts: Vec<Row>,
    directories: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    path: String,
    count: u32,
}

#[derive(Serialize)]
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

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
