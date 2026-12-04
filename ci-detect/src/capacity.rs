use crate::policy::{ArtifactCapacity, current_artifact_capacity, current_directory_exceeded};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Count {
    path: String,
    count: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CurrentCapacity {
    soft: u32,
    hard: u32,
    tolerance: u32,
    artifacts: Vec<Count>,
    directories: Vec<Count>,
}

#[derive(Serialize)]
struct Finding {
    path: String,
    message: String,
    observe: bool,
}

/// The snapshot reader supplies the registered artifacts and directory counts in rule order.
pub fn write_findings(input: impl Read, output: impl Write) -> crate::Result<()> {
    let CurrentCapacity {
        soft,
        hard,
        tolerance,
        artifacts,
        directories,
    } = serde_json::from_reader(input)?;
    let mut findings = Vec::new();
    for Count { path, count } in artifacts {
        let (message, observe) = match current_artifact_capacity(count, soft, hard) {
            ArtifactCapacity::WithinLimit => continue,
            ArtifactCapacity::Observe => (
                format!("artifact spans {count} lines (soft limit {soft}, hard limit {hard})"),
                true,
            ),
            ArtifactCapacity::Exceeded => (format!("artifact exceeds {hard} lines"), false),
        };
        findings.push(Finding {
            path,
            message,
            observe,
        });
    }
    for Count { path, count } in directories {
        if current_directory_exceeded(count, tolerance) {
            findings.push(Finding {
                path,
                message: format!(
                    "directory contains {count} files (repository tolerance {tolerance})"
                ),
                observe: false,
            });
        }
    }
    serde_json::to_writer(output, &findings)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::write_findings;
    use serde_json::{Value, json};

    #[test]
    fn current_rule_keeps_inclusive_limits_and_finding_order() {
        let input = json!({
            "soft":800,"hard":1000,"tolerance":192,
            "artifacts":[{"path":"z","count":800},{"path":"y","count":801},
                         {"path":"w","count":1000},{"path":"x","count":1001}],
            "directories":[{"path":"a","count":192},{"path":"b","count":193}]
        });
        let mut output = Vec::new();
        write_findings(input.to_string().as_bytes(), &mut output).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&output).unwrap(),
            json!([
                {"path":"y","message":"artifact spans 801 lines (soft limit 800, hard limit 1000)","observe":true},
                {"path":"w","message":"artifact spans 1000 lines (soft limit 800, hard limit 1000)","observe":true},
                {"path":"x","message":"artifact exceeds 1000 lines","observe":false},
                {"path":"b","message":"directory contains 193 files (repository tolerance 192)","observe":false}
            ])
        );
    }
}
