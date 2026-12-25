use super::{RUN_IN_DIRECTORY, Result, admission::Observation, conform::Candidate, facts};
use crate::policy;
use std::{
    env, io,
    path::Path,
    process::{Command, ExitStatus, Output},
};

pub(super) const DECLARATION: &str = "Meta/headroom-input.json";
const PROFILE: &str = "Meta/tool-source-headroom/mise.toml";
pub(super) const READER: &str = "trureturing-tool-headroom";

pub(super) fn observe(candidate: &Candidate<'_>) -> Result<(Option<&'static str>, Observation)> {
    observe_with(
        candidate,
        |path| facts::read_text(path),
        Command::status,
        Command::output,
    )
}

pub(super) fn observe_with(
    candidate: &Candidate<'_>,
    mut read: impl FnMut(&str) -> Result<String>,
    status: impl FnOnce(&mut Command) -> io::Result<ExitStatus>,
    output: impl FnOnce(&mut Command) -> io::Result<Output>,
) -> Result<(Option<&'static str>, Observation)> {
    let registered = |path| {
        candidate.registered_judge_data(path).is_some_and(|entry| {
            policy::filemap_headroom_data(
                &entry.row.runtime_disposition,
                entry.link.is_none(),
                entry.verifies(READER),
            )
        })
    };
    if !policy::filemap_headroom_declared(
        registered(DECLARATION),
        candidate.tracked_judge_program(PROFILE),
    ) {
        return Ok((None, Observation::Absent));
    }
    let declaration: serde_json::Value = match serde_json::from_str(&read(DECLARATION)?) {
        Ok(value) => value,
        Err(error) => {
            return Ok((
                None,
                Observation::Rejected(format!("{DECLARATION}: {error}")),
            ));
        }
    };
    let path = declaration
        .get("path")
        .and_then(|path| path.as_str())
        .unwrap_or_default();
    let Some(counts) = policy::filemap_headroom_census(path) else {
        return Ok((
            None,
            Observation::Rejected("capacity declaration must select a registered census".into()),
        ));
    };
    if !registered(counts) {
        return Ok((None, Observation::Absent));
    }
    let profile: toml::Table =
        toml::from_str(&read(PROFILE)?).map_err(|error| format!("{PROFILE}: {error}"))?;
    let version = profile
        .get("tools")
        .and_then(|tools| tools.get("http:trureturing-tool-headroom"))
        .and_then(|tool| tool.get("version"))
        .and_then(toml::Value::as_str);
    if !policy::filemap_headroom_pinned(version) {
        return Ok((None, Observation::Absent));
    }
    let root = env::current_dir().map_err(|error| error.to_string())?;
    Ok((
        Some(counts),
        verify_revision(&root, counts, status, output)?,
    ))
}

fn verify_revision(
    repository: &Path,
    counts: &str,
    status: impl FnOnce(&mut Command) -> io::Result<ExitStatus>,
    output: impl FnOnce(&mut Command) -> io::Result<Output>,
) -> Result<Observation> {
    let clean = status(Command::new("git").current_dir(repository).args([
        "diff",
        "--quiet",
        "--no-ext-diff",
        "HEAD",
        "--",
        DECLARATION,
        counts,
        PROFILE,
        "Meta/tools-release.json",
    ]))
    .map_err(|error| error.to_string())?;
    if !policy::filemap_headroom_success(clean.code()) {
        return Ok(Observation::Rejected(
            "capacity inputs and tool profile must match the selected revision".into(),
        ));
    }
    let output = output(
        Command::new("mise")
            .current_dir(repository)
            .args([
                "-C",
                "Meta/tool-source-headroom",
                "exec",
                "http:trureturing-tool-headroom",
                "--",
            ])
            .args(RUN_IN_DIRECTORY)
            .arg(repository)
            .args([READER, "HEAD", "0"])
            .env("MISE_ACTIVATE_AGGRESSIVE", "1"),
    )
    .map_err(|error| error.to_string())?;
    if !policy::filemap_headroom_success(output.status.code()) {
        return Ok(Observation::Rejected(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let report = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
    if !policy::filemap_headroom_report(&report) {
        return Ok(Observation::Rejected(
            "capacity reader returned an invalid survey".into(),
        ));
    }
    Ok(Observation::Verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    const COUNTS: &str = "Meta/headroom-input.rows.json";
    const GZIP_COUNTS: &str = "Meta/headroom-input.json.gz";

    #[test]
    fn only_verified_capacity_material_has_the_reader_role() {
        for path in [DECLARATION, COUNTS, GZIP_COUNTS, "Meta/unrelated.json"] {
            for name in [READER, "reader"] {
                for census in [
                    None,
                    Some(COUNTS),
                    Some(GZIP_COUNTS),
                    Some("Meta/unrelated.json"),
                ] {
                    for verified in [false, true] {
                        let selected = policy::filemap_verified_headroom(census, verified);
                        let result =
                            policy::filemap_headroom_roles(selected.unwrap_or(""), path, name);
                        let wanted = verified
                            && matches!(census, Some(COUNTS | GZIP_COUNTS))
                            && (path == DECLARATION || Some(path) == census)
                            && name == READER;
                        assert_eq!(result.consumer, wanted);
                        assert_eq!(result.data_verifier, wanted);
                    }
                }
            }
        }
    }

    const ROOT: &str = "/a work tree";
    const REPORT: &str = "rev=HEAD  行数硬线=1000  目录上限=96  报告阈值=余量<0\n--- 文件(按余量升序) ---\n--- 目录(按余量升序) ---\n";

    fn status(code: i32) -> ExitStatus {
        ExitStatus::from_raw(code << 8)
    }

    fn output(code: i32, stdout: &[u8], stderr: &[u8]) -> Output {
        Output {
            status: status(code),
            stdout: stdout.into(),
            stderr: stderr.into(),
        }
    }

    fn check(
        counts: &str,
        git: io::Result<ExitStatus>,
        reply: Option<io::Result<Output>>,
    ) -> Result<Observation> {
        let root = Path::new(ROOT);
        let mut reply = reply;
        let git_called = std::cell::Cell::new(false);
        let result = verify_revision(
            root,
            counts,
            |cmd| {
                git_called.set(true);
                assert_eq!(cmd.get_program(), "git");
                assert_eq!(cmd.get_current_dir(), Some(root));
                assert_eq!(
                    cmd.get_args().collect::<Vec<_>>(),
                    [
                        "diff",
                        "--quiet",
                        "--no-ext-diff",
                        "HEAD",
                        "--",
                        "Meta/headroom-input.json",
                        counts,
                        "Meta/tool-source-headroom/mise.toml",
                        "Meta/tools-release.json"
                    ]
                );
                assert_eq!(cmd.get_envs().count(), 0);
                git
            },
            |cmd| {
                assert!(git_called.get(), "reader ran before git diff");
                assert_eq!(cmd.get_program(), "mise");
                assert_eq!(cmd.get_current_dir(), Some(root));
                assert_eq!(
                    cmd.get_args().collect::<Vec<_>>(),
                    [
                        "-C",
                        "Meta/tool-source-headroom",
                        "exec",
                        "http:trureturing-tool-headroom",
                        "--",
                        "/bin/sh",
                        "-c",
                        r#"CDPATH= cd "$1" && shift && exec "$@""#,
                        "filemap",
                        ROOT,
                        "trureturing-tool-headroom",
                        "HEAD",
                        "0",
                    ]
                );
                assert_eq!(
                    cmd.get_envs().collect::<Vec<_>>(),
                    [(
                        std::ffi::OsStr::new("MISE_ACTIVATE_AGGRESSIVE"),
                        Some(std::ffi::OsStr::new("1"))
                    )]
                );
                reply.take().expect("reader must not run")
            },
        );
        assert!(git_called.get() && reply.is_none());
        result
    }

    #[test]
    fn dirty_or_failed_git_stops_before_the_reader() {
        for failed in [status(1), status(128), ExitStatus::from_raw(9)] {
            assert!(matches!(check(COUNTS, Ok(failed), None).unwrap(),
                Observation::Rejected(reason) if reason == "capacity inputs and tool profile must match the selected revision"));
        }
        assert!(
            matches!(check(COUNTS, Err(io::Error::other("git unavailable")), None),
            Err(reason) if reason == "git unavailable")
        );
        assert!(
            matches!(check(COUNTS, Ok(status(0)), Some(Err(io::Error::other("mise unavailable")))),
            Err(reason) if reason == "mise unavailable")
        );
    }

    #[test]
    fn clean_censuses_reject_digest_errors_before_decoding_and_recover() {
        for counts in [COUNTS, GZIP_COUNTS] {
            let read = |out| check(counts, Ok(status(0)), Some(Ok(out))).unwrap();
            assert!(matches!(
                read(output(0, REPORT.as_bytes(), b"")),
                Observation::Verified
            ));
            for stdout in [REPORT.as_bytes(), &[0xff]] {
                assert!(
                    matches!(read(output(2, stdout, b" HEADROOM_LIMITS_UNREADABLE survey input digest mismatch\n")),
                    Observation::Rejected(reason) if reason == "HEADROOM_LIMITS_UNREADABLE survey input digest mismatch")
                );
            }
            assert!(matches!(
                read(output(0, REPORT.as_bytes(), b"warning")),
                Observation::Verified
            ));
        }
    }

    #[test]
    fn signalled_reader_rejects_even_a_valid_report_and_decodes_stderr_lossily() {
        let mut reply = output(0, REPORT.as_bytes(), b"\xff\n");
        reply.status = ExitStatus::from_raw(9);
        assert!(
            matches!(check(COUNTS, Ok(status(0)), Some(Ok(reply))).unwrap(),
            Observation::Rejected(reason) if reason == "\u{fffd}")
        );
    }

    #[test]
    fn success_requires_utf8_head_prefix_and_an_exact_directory_line() {
        let read = |bytes: &[u8]| check(COUNTS, Ok(status(0)), Some(Ok(output(0, bytes, b""))));
        assert!(matches!(read(&[0xff]), Err(reason) if reason.contains("invalid utf-8")));
        for bad in [
            String::new(),
            REPORT.replace("HEAD", "dev"),
            REPORT.replace("目录", "目录 "),
            REPORT.replace("\n--- 目录", "\nx--- 目录"),
            REPORT.trim_end().to_owned() + "\r",
            REPORT.trim_end().to_owned() + "x\n",
        ] {
            assert!(
                matches!(read(bad.as_bytes()).unwrap(),
                Observation::Rejected(reason) if reason == "capacity reader returned an invalid survey"),
                "{bad:?}"
            );
        }
        for good in [
            REPORT.replace('\n', "\r\n"),
            REPORT.trim_end().to_owned(),
            format!("{REPORT}row\n"),
        ] {
            assert!(matches!(
                read(good.as_bytes()).unwrap(),
                Observation::Verified
            ));
        }
    }
}
