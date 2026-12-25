//! The installed projection sees the original snapshot and the semantic
//! change manifest, including deletions. Inspector supplements stay separate.
use super::{Inputs, LeanPlan, Output};
use crate::policy::lean_plan::{
    ProjectionFile, ProjectionReply, projection_file, projection_reply,
};
use crate::source_entry::{Result, process, snapshot::Snapshot};
use base64::{Engine, engine::general_purpose::STANDARD};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::value::{RawValue, to_raw_value};
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

const INPUT_MANIFEST: &str = crate::report_sources::REGISTRATIONS[3];
const ENGINEERING_MANIFEST: &str = "Meta/engineering-projects.json";
const ARGUMENTS: [&str; 4] = [
    "lean-inputs",
    "--projection-affected",
    "--snapshot-from",
    "-",
];
const OUTPUT_LIMIT: usize = 1024 * 1024;

#[derive(Serialize)]
struct Request<'a> {
    files: IndexMap<&'a str, Option<Box<RawValue>>>,
    changes: &'a [String],
}

fn request(snapshot: &Snapshot, changes: &[String]) -> Result<Vec<u8>> {
    let mut files = IndexMap::new();
    for (path, file) in &snapshot.files {
        let value = match projection_file(
            path == INPUT_MANIFEST,
            path == ENGINEERING_MANIFEST,
            path.starts_with("Meta/ReportProducers/"),
            file.body.is_some(),
        ) {
            ProjectionFile::Missing => {
                return Err(format!("Missing projection snapshot contents: {path}"));
            }
            ProjectionFile::Null => None,
            // The byte[] writer emits Base64 directly, including literal '+'.
            ProjectionFile::Bytes => {
                Some(to_raw_value(&STANDARD.encode(file.bytes())).map_err(|e| e.to_string())?)
            }
        };
        files.insert(path.as_str(), value);
    }
    crate::source_entry::managed_json::encode(&Request { files, changes })
}

fn response(output: process::Output<Vec<u8>>) -> Result<bool> {
    match projection_reply(output.code, &output.data) {
        ProjectionReply::Exit => {
            let message = String::from_utf8_lossy(&output.error).trim_end().to_owned();
            Err(if message.is_empty() {
                format!("Scribe projection exited {}.", output.code)
            } else {
                message
            })
        }
        ProjectionReply::Affected => Ok(true),
        ProjectionReply::Unaffected => Ok(false),
        ProjectionReply::Invalid => Err("Invalid Scribe projection response.".into()),
    }
}

pub(super) fn binding(
    delta: bool,
    lookup: impl FnOnce(&str) -> Option<OsString>,
) -> Option<OsString> {
    let variable = if delta {
        "TRURETURING_DELTA_SCRIBE_PROJECTION"
    } else {
        "TRURETURING_SCRIBE_PROJECTION"
    };
    lookup(variable).filter(|value| !value.is_empty())
}

impl Inputs {
    /// Scribe owns selection, local projection and fixture loading. Resolve
    /// the captured external binding only after the definition callback.
    pub fn plan(
        &self,
        root: &Path,
        scribe: impl FnOnce(&IndexSet<String>) -> Result<IndexMap<String, Vec<String>>>,
        local: impl FnOnce() -> Result<bool>,
        fixtures: impl FnOnce() -> Result<Vec<String>>,
    ) -> std::result::Result<LeanPlan, Output> {
        self.plan_with(scribe, || {
            let affected = match self.installed_projection_with(
                root,
                self.projection.as_deref(),
                process::helper,
            )? {
                Some(value) => value,
                None => local()?,
            };
            affected.then(fixtures).transpose()
        })
    }

    fn installed_projection_with(
        &self,
        root: &Path,
        executable: Option<&OsStr>,
        run: impl FnOnce(&Path, &str, &[&str], &[u8], usize) -> Result<process::Output<Vec<u8>>>,
    ) -> Result<Option<bool>> {
        let Some(executable) = executable else {
            return Ok(None);
        };
        let input = request(&self.current, &self.paths)?;
        let output = run(
            root,
            &executable.to_string_lossy(),
            &ARGUMENTS,
            &input,
            OUTPUT_LIMIT,
        )?;
        response(output).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_entry::{Prepared, snapshot::Entry};
    use std::sync::Arc;

    fn snapshot(entries: &[(&str, Option<&[u8]>)]) -> Snapshot {
        let mut snapshot = Snapshot::default();
        for &(path, body) in entries {
            snapshot.files.insert(
                path.into(),
                Entry {
                    body: body.map(Arc::from),
                    identity: None,
                    mode: "100644",
                },
            );
        }
        snapshot
    }

    fn output(code: i32, data: &[u8], error: &[u8]) -> process::Output<Vec<u8>> {
        process::Output {
            code,
            data: data.to_vec(),
            error: error.to_vec(),
        }
    }

    fn invoke(
        inputs: &Inputs,
        run: impl FnOnce(&[u8]) -> Result<process::Output<Vec<u8>>>,
    ) -> Result<Option<bool>> {
        inputs.installed_projection_with(
            Path::new("repo"),
            Some(OsStr::new("scribe")),
            |_, _, _, bytes, _| run(bytes),
        )
    }

    #[test]
    fn captured_binding_is_lazy_and_failure_does_not_allow_local_projection() {
        let mut inputs = Inputs::default();
        let root = Path::new("repo");
        let unaffected = inputs.plan(root, |_| Ok(IndexMap::new()), || Ok(false), || panic!());
        assert!(!unaffected.unwrap_or_else(|_| panic!()).projection_affected);
        let affected = inputs
            .plan(
                root,
                |_| Ok(IndexMap::new()),
                || Ok(true),
                || Ok(vec!["D5.X".into()]),
            )
            .unwrap_or_else(|_| panic!());
        assert!(affected.projection_affected);
        assert_eq!(affected.targets, ["D5.X"]);

        inputs.current = snapshot(&[(INPUT_MANIFEST, None)]);
        inputs.projection = Some("never-started".into());
        let failure = |ok| {
            inputs
                .plan(
                    root,
                    |_| {
                        if ok {
                            Ok(IndexMap::new())
                        } else {
                            Err("selection".into())
                        }
                    },
                    || panic!("local fallback"),
                    || panic!("read fixtures"),
                )
                .unwrap_err()
                .stderr
        };
        assert_eq!(failure(false), "INFRASTRUCTURE_FAILURE selection\n");
        assert_eq!(
            failure(true),
            "INFRASTRUCTURE_FAILURE Missing projection snapshot contents: lean-report-inputs.json\n"
        );
    }

    #[test]
    fn chooses_only_the_requested_binding_and_runs_even_for_empty_changes() {
        for (delta, name, command) in [
            (false, "TRURETURING_SCRIBE_PROJECTION", "bin/my scribe"),
            (true, "TRURETURING_DELTA_SCRIBE_PROJECTION", " "),
        ] {
            let root = Path::new("repo with spaces");
            let answer = Inputs::default().installed_projection_with(
                root,
                binding(delta, |key| {
                    assert_eq!(key, name);
                    Some(command.into())
                })
                .as_deref(),
                |cwd, program, args, bytes, limit| {
                    assert_eq!(cwd, root);
                    assert_eq!(program, command);
                    assert_eq!(
                        args,
                        [
                            "lean-inputs",
                            "--projection-affected",
                            "--snapshot-from",
                            "-"
                        ]
                    );
                    assert_eq!(limit, 1_048_576);
                    assert_eq!(bytes, br#"{"files":{},"changes":[]}"#);
                    Ok(output(0, b"false\n", b""))
                },
            );
            assert_eq!(answer, Ok(Some(false)));
        }
    }

    #[test]
    fn absent_or_empty_binding_skips_even_an_unread_registration() {
        let inputs = Inputs {
            current: snapshot(&[("Meta/ReportProducers/unread", None)]),
            ..Inputs::default()
        };
        for delta in [false, true] {
            for binding in [None, Some(OsString::new())] {
                let answer = inputs.installed_projection_with(
                    Path::new("repo"),
                    super::binding(delta, |_| binding).as_deref(),
                    |_, _, _, _, _| panic!("unconfigured projection"),
                );
                assert_eq!(answer, Ok(None));
            }
        }
    }

    #[test]
    fn sends_current_files_and_manifest_paths_without_baseline_or_inspector_supplements() {
        let mut inputs = Inputs {
            current: snapshot(&[
                ("lean-report-inputs.json", Some(b"")),
                ("Meta/engineering-projects.json", Some(b"current")),
                (
                    "Meta/ReportProducers/scribe-content.json",
                    Some(b"original\n"),
                ),
                ("Meta/ReportProducers/nested/other", Some(b"raw")),
                ("Meta/ReportProducers/raw.bin", Some(b"\x00\xff")),
                ("Meta/ReportProducers", None),
                ("Meta/ReportProducersX/file", Some(b"ignore")),
                ("meta/ReportProducers/file", None),
                ("README.md", Some(b"ordinary")),
                ("D5/Main.lean", None),
            ]),
            baseline: Some(snapshot(&[(
                "Meta/engineering-projects.json",
                Some(b"old"),
            )])),
            prepared: Some(Prepared {
                revision: "a".repeat(40),
                changes: [("copy-source".into(), 1)].into(),
                retired: None,
                git_changes_before_release_expansion: Some(
                    [("Meta/tools-release.json".into(), 2)].into(),
                ),
                retired_archive: None,
            }),
            unchanged_inspector: [(
                "tools/lean-inspector/A.lean".into(),
                Arc::from(b"old".as_slice()),
            )]
            .into(),
            paths: vec!["z/deleted".into(), "D5/Main.lean".into(), "a".into()],
            ..Inputs::default()
        };
        inputs
            .current
            .inventory
            .insert("z/deleted".into(), Some("100644".into()));
        let answer = invoke(&inputs, |bytes| {
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(bytes).unwrap(),
                serde_json::json!({
                    "files": {
                        "lean-report-inputs.json": "",
                        "Meta/engineering-projects.json": "Y3VycmVudA==",
                        "Meta/ReportProducers/scribe-content.json": "b3JpZ2luYWwK",
                        "Meta/ReportProducers/nested/other": "cmF3",
                        "Meta/ReportProducers/raw.bin": "AP8=",
                        "Meta/ReportProducers": null,
                        "Meta/ReportProducersX/file": null,
                        "meta/ReportProducers/file": null,
                        "README.md": null,
                        "D5/Main.lean": null
                    },
                    "changes": ["z/deleted", "D5/Main.lean", "a"]
                })
            );
            Ok(output(0, b"true\r\n", b""))
        });
        assert_eq!(answer, Ok(Some(true)));
    }

    #[test]
    fn paths_use_managed_utf16_escapes_and_raw_base64_keeps_plus() {
        let inputs = Inputs {
            current: snapshot(&[("Meta/ReportProducers/é+🐚", Some(b"aa>"))]),
            paths: vec!["z/é+\u{60}\"".into(), "a".into()],
            ..Inputs::default()
        };
        let answer = invoke(&inputs, |bytes| {
            assert_eq!(
                bytes,
                br#"{"files":{"Meta/ReportProducers/\u00E9\u002B\uD83D\uDC1A":"YWE+"},"changes":["z/\u00E9\u002B\u0060\u0022","a"]}"#
            );
            Ok(output(0, b"true", b""))
        });
        assert_eq!(answer, Ok(Some(true)));
    }

    #[test]
    fn missing_registered_content_prevents_invocation() {
        for path in [
            "lean-report-inputs.json",
            "Meta/engineering-projects.json",
            "Meta/ReportProducers/nested/file",
        ] {
            let inputs = Inputs {
                current: snapshot(&[("ordinary", None), (path, None)]),
                ..Inputs::default()
            };
            assert_eq!(
                invoke(&inputs, |_| panic!("unread registration")),
                Err(format!("Missing projection snapshot contents: {path}"))
            );
        }
    }

    #[test]
    fn only_lowercase_booleans_with_optional_trailing_cr_lf_are_valid() {
        let inputs = Inputs::default();
        for (response, expected) in [
            (b"true".as_slice(), true),
            (b"true\r\n\n\r", true),
            (b"false", false),
            (b"false\r\n", false),
        ] {
            assert_eq!(
                invoke(&inputs, |_| Ok(output(0, response, b"ignored"))),
                Ok(Some(expected))
            );
        }
        let invalid: &[&[u8]] = &[
            b"",
            b" true",
            b"true \n",
            b"false\t",
            b"\ntrue",
            b"false\ntrue\n",
            b"FALSE",
            b"true\x0b",
            b"\xef\xbb\xbftrue",
            b"true\xff",
        ];
        for response in invalid {
            assert_eq!(
                invoke(&inputs, |_| Ok(output(0, response, b"ignored"))),
                Err("Invalid Scribe projection response.".into()),
                "{response:?}"
            );
        }
    }

    #[test]
    fn nonzero_exit_wins_and_only_trailing_stderr_whitespace_is_trimmed() {
        let errors: &[(&[u8], &str)] = &[
            (b" producer failed\r\n", " producer failed"),
            (b"x\xff\xe3\x80\x80", "x\u{fffd}"),
            (b"", "Scribe projection exited 7."),
            (b" \t\r\n", "Scribe projection exited 7."),
        ];
        for (error, expected) in errors {
            assert_eq!(
                invoke(&Inputs::default(), |_| Ok(output(7, b"false", error))),
                Err((*expected).into())
            );
        }
    }

    #[test]
    fn the_command_limit_is_inclusive_and_does_not_limit_the_request() {
        let body = vec![b'a'; 1_048_576];
        let inputs = Inputs {
            current: snapshot(&[("lean-report-inputs.json", Some(&body))]),
            ..Inputs::default()
        };
        let read = |length| {
            inputs.installed_projection_with(
                Path::new("repo"),
                Some(OsStr::new("scribe")),
                |_, _, _, bytes, limit| {
                    assert!(bytes.len() > limit);
                    let mut stdout = b"true".to_vec();
                    stdout.resize(length, b'\n');
                    Ok(process::Output {
                        code: 0,
                        data: process::bounded(stdout.as_slice(), limit)?,
                        error: Vec::new(),
                    })
                },
            )
        };
        assert_eq!(
            read(1_048_577),
            Err("process output exceeded 1048576 bytes".into())
        );
        assert_eq!(read(1_048_576), Ok(Some(true)));
    }

    #[test]
    fn absolute_command_does_not_add_a_separator_to_the_repository_root() {
        let repo = tempfile::tempdir().unwrap();
        let command = repo.path().join("absent-projection");
        let inputs = Inputs {
            projection: Some(command.clone().into_os_string()),
            ..Inputs::default()
        };
        let failure = inputs
            .plan(
                repo.path(),
                |_| Ok(IndexMap::new()),
                || panic!(),
                || panic!(),
            )
            .unwrap_err();
        assert!(failure.stderr.starts_with(&format!(
            "INFRASTRUCTURE_FAILURE An error occurred trying to start process '{}' with working directory '{}'. ",
            command.display(), repo.path().display()
        )));
    }

    #[test]
    fn launch_and_timeout_errors_propagate_and_next_call_recovers() {
        let inputs = Inputs::default();
        for error in [
            "could not start scribe",
            "scribe timed out after 300 seconds",
        ] {
            assert_eq!(invoke(&inputs, |_| Err(error.into())), Err(error.into()));
        }
        assert_eq!(
            invoke(&inputs, |_| Ok(output(0, b"false", b""))),
            Ok(Some(false))
        );
    }
}
