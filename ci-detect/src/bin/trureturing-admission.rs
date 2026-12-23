use std::{env, ffi::OsString, io, os::unix::process::CommandExt, path::Path, process::Command};
use trureturing_ci_detect::policy::{gate_authority_options_complete, source_options_complete};
use trureturing_ci_detect::rule_build_inputs::RuleBuildInputs;
use trureturing_ci_detect::source_entry::scoped::{self, USAGE, installed_report_workspace};
use trureturing_ci_detect::source_entry::{capacity_audit, check_source};

const SOURCE_USAGE: &str =
    "INFRASTRUCTURE_FAILURE USAGE: StrataLint check-source --current [--protected-base SHA]";

fn accepts(arguments: &[OsString]) -> bool {
    let Some((command, options)) = arguments.split_first() else {
        return false;
    };
    if command == "gate-authority" {
        return gate_authority_options_complete(
            options.len(),
            options.first().is_some_and(|arg| arg == "--check"),
        );
    }
    if command == "capacity-audit" {
        return options.is_empty();
    }
    if command == "check-source" {
        return source_options_complete(
            options.len(),
            options.first().is_some_and(|arg| arg == "--current"),
            options.get(1).is_some_and(|arg| arg == "--protected-base"),
        );
    }
    scoped::parse(arguments).is_some()
}

const REPORT_WORKSPACE: &str = "TRURETURING_ADMISSION_REPORT_WORKSPACE";

fn main() {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if arguments.len() == 1 && arguments[0] == "material-sources" {
        if let Err(error) = material_sources(io::stdin().lock(), io::stdout().lock()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "source-stages" {
        if let Err(error) =
            trureturing_ci_detect::current_capacity::stages(io::stdin().lock(), io::stdout().lock())
        {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "audit-counts" {
        if let Err(error) =
            trureturing_ci_detect::current_capacity::audit(io::stdin().lock(), io::stdout().lock())
        {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "delta-capacity" {
        if let Err(error) = trureturing_ci_detect::current_capacity::run_delta(
            io::stdin().lock(),
            io::stdout().lock(),
        ) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "current-capacity" {
        if let Err(error) =
            trureturing_ci_detect::current_capacity::run(io::stdin().lock(), io::stdout().lock())
        {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "report-agreement" {
        if let Err(error) = report_agreement() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "inspector-manifest" {
        if let Err(error) = trureturing_ci_detect::inspector::check(io::stdin().lock()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "retired-inspector" {
        if let Err(error) = retired_inspector() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "report-dependency-sources" {
        if let Err(error) = report_dependency_sources() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "topology-projects" {
        if let Err(error) = topology_projects() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "rule-build-inputs" {
        match select_rule_build_inputs() {
            Ok(()) => return,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
    }
    if arguments.len() == 1 && arguments[0] == "tower-schema" {
        if let Err(error) = tower_schema() {
            eprintln!("{error}");
            std::process::exit(2);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "published-tower" {
        if let Err(error) = published_tower() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.len() == 1 && arguments[0] == "protected-delta-inputs" {
        if let Err(error) = protected_delta_inputs() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if !accepts(&arguments) {
        let usage = match arguments.first().and_then(|arg| arg.to_str()) {
            Some("gate-authority") => "USAGE: StrataLint gate-authority --check",
            Some("check-source") => SOURCE_USAGE,
            Some("capacity-audit") => "USAGE: StrataLint capacity-audit",
            _ => USAGE,
        };
        eprintln!("{usage}");
        std::process::exit(2);
    }
    if arguments[0] == "gate-authority" {
        use trureturing_ci_detect::gate_authority::{Check, check};
        match check(Path::new(".")) {
            Ok(Check::Verified { roots, digest }) => {
                println!("GATE_AUTHORITY_CHECK roots={roots} authority_sha256={digest}");
                return;
            }
            Ok(Check::Stale(findings)) => {
                for finding in findings {
                    eprintln!("GATE_AUTHORITY_STALE {finding}");
                }
                std::process::exit(1);
            }
            Err(error) => {
                eprintln!("GATE_AUTHORITY_INVALID {error}");
                std::process::exit(2);
            }
        }
    }
    let executable = env::current_exe().unwrap_or_else(|error| {
        eprintln!("INFRASTRUCTURE_FAILURE cannot locate current admission: {error}");
        std::process::exit(2);
    });
    if arguments[0] == "capacity-audit" {
        let root = env::current_dir().unwrap_or_else(|error| {
            use io::Write;
            let _ = writeln!(
                io::stderr().lock(),
                "INFRASTRUCTURE_FAILURE capacity-audit: stage=index-enumeration {error}"
            );
            std::process::exit(2);
        });
        std::process::exit(capacity_audit(&root, &executable).write_console());
    }
    let managed = executable.with_file_name("managed");
    if arguments[0] == "check-source" {
        let root = env::current_dir().unwrap_or_else(|error| {
            use std::io::Write;
            let _ = writeln!(io::stderr().lock(), "INFRASTRUCTURE_FAILURE {error}");
            std::process::exit(2);
        });
        std::process::exit(check_source(&root, &managed, &arguments[1..]).write_console());
    }
    // The decoded manifest determines whether this check consumes a report.
    let mut command = Command::new("dotnet");
    if !env::var_os(REPORT_WORKSPACE)
        .is_some_and(|path| installed_report_workspace(Path::new(&path)))
    {
        command.env_remove(REPORT_WORKSPACE);
    }
    let error = command
        .env("TRURETURING_INSPECTOR_AGREEMENT", &executable)
        .env("TRURETURING_CURRENT_CAPACITY", &executable)
        .env("TRURETURING_NATIVE_FIRST_FREEZE", "1")
        .env("TRURETURING_NATIVE_ENGINEERING", "1")
        .env("TRURETURING_NATIVE_COORDINATES", "1")
        .env("TRURETURING_NATIVE_ADMISSION_PLANE", "1")
        .env("TRURETURING_NATIVE_FILEMAP_INDEX", "1")
        .env("TRURETURING_ISSUED_SNAPSHOT_LINKS", "1")
        .env("TRURETURING_NATIVE_GIT_RECORDS", "1")
        .env("TRURETURING_NATIVE_GIT_INVENTORY", "1")
        .env("TRURETURING_NATIVE_GIT_BATCH", "1")
        .env("TRURETURING_NATIVE_GIT_PROJECTION", "1")
        .env("TRURETURING_NATIVE_GIT_RELEASE", "1")
        .env("TRURETURING_NATIVE_REPORT_AGREEMENT", "1")
        .env("TRURETURING_NATIVE_INSPECTOR_HANDOFF", "1")
        .env("TRURETURING_NATIVE_TOWER", "1")
        .env("TRURETURING_TOWER_SCHEMA", &executable)
        .env("TRURETURING_MATERIAL_SOURCES", &executable)
        .arg(managed.join("StrataLint.dll"))
        .args(arguments)
        .exec();
    eprintln!("INFRASTRUCTURE_FAILURE cannot start current admission: {error}");
    std::process::exit(2);
}

fn material_sources(
    input: impl io::Read,
    output: impl io::Write,
) -> trureturing_ci_detect::Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Literal {
        local: bool,
        indexed: bool,
        analyzer: bool,
        issued: bool,
    }
    let rows: Vec<Literal> = serde_json::from_reader(input)?;
    let choices: Vec<_> = rows
        .into_iter()
        .map(|row| {
            trureturing_ci_detect::policy::material_source(
                row.local,
                row.indexed,
                row.analyzer,
                row.issued,
            )
        })
        .collect();
    serde_json::to_writer(output, &choices)?;
    Ok(())
}

#[test]
fn preserves_literal_order_and_refuses_incomplete_facts() {
    let rows: Vec<_> = (0..16)
        .map(|i| {
            serde_json::json!({
                "local":i & 8 != 0, "indexed":i & 4 != 0, "analyzer":i & 2 != 0, "issued":i & 1 != 0
            })
        })
        .collect();
    let mut buf = Vec::new();
    material_sources(&serde_json::to_vec(&rows).unwrap()[..], &mut buf).unwrap();
    assert_eq!(buf, b"[3,2,1,1,3,3,3,3,0,0,0,0,0,0,0,0]");
    let mut buf = Vec::new();
    assert!(material_sources(&br#"[{"issued":true}]"#[..], &mut buf).is_err());
    assert!(buf.is_empty());
}

fn report_agreement() -> trureturing_ci_detect::Result<()> {
    let request: trureturing_ci_detect::report_agreement::Request =
        serde_json::from_reader(io::stdin().lock())?;
    request.check()
}

fn retired_inspector() -> trureturing_ci_detect::Result<()> {
    let request: trureturing_ci_detect::report_sources::RetiredInspector =
        serde_json::from_reader(io::stdin().lock())?;
    let executable = env::current_exe()?;
    let installation = executable.parent().ok_or("missing admission root")?;
    let unchanged = request.unchanged(
        &env::current_dir()?,
        &installation.join("managed/tools-release-members"),
    )?;
    serde_json::to_writer(io::stdout().lock(), &unchanged)?;
    Ok(())
}

fn report_dependency_sources() -> trureturing_ci_detect::Result<()> {
    let program = env::var_os("TRURETURING_SCRIBE_CONTENT")
        .ok_or("missing installed Scribe content reader")?;
    let request: trureturing_ci_detect::report_sources::Request =
        serde_json::from_reader(io::stdin().lock())?;
    serde_json::to_writer(io::stdout().lock(), &request.read(&program)?)?;
    Ok(())
}

fn topology_projects() -> trureturing_ci_detect::Result<()> {
    let files = env::var_os("TRURETURING_ENGINEERING_PROJECT_FILES")
        .ok_or("missing installed engineering project inventory")?;
    let request: trureturing_ci_detect::topology_projects::ProjectInventoryRequest =
        serde_json::from_reader(io::stdin().lock())?;
    serde_json::to_writer(
        io::stdout().lock(),
        &request.resolve(env::split_paths(&files))?,
    )?;
    Ok(())
}

fn select_rule_build_inputs() -> trureturing_ci_detect::Result<()> {
    let executable = env::current_exe()?;
    let installation = executable
        .parent()
        .ok_or("admission installation has no directory")?;
    let request: RuleBuildInputs = serde_json::from_reader(io::stdin().lock())?;
    let inputs = request.select(installation)?;
    serde_json::to_writer(io::stdout().lock(), &inputs)?;
    Ok(())
}

fn tower_schema() -> trureturing_ci_detect::Result<()> {
    let text = io::read_to_string(io::stdin().lock())?;
    let diagnostic = trureturing_ci_detect::tower::validate(&text).err();
    serde_json::to_writer(io::stdout().lock(), &diagnostic)?;
    Ok(())
}

fn published_tower() -> trureturing_ci_detect::Result<()> {
    let executable = env::current_exe()?;
    let installation = executable
        .parent()
        .ok_or("admission installation has no directory")?;
    let request: trureturing_ci_detect::historical_delta::TowerRequest =
        serde_json::from_reader(io::stdin().lock())?;
    serde_json::to_writer(io::stdout().lock(), &request.resolve(installation)?)?;
    Ok(())
}

fn protected_delta_inputs() -> trureturing_ci_detect::Result<()> {
    let executable = env::current_exe()?;
    let installation = executable
        .parent()
        .ok_or("admission installation has no directory")?;
    let request: trureturing_ci_detect::historical_delta::Request =
        serde_json::from_reader(io::stdin().lock())?;
    let files =
        env::var_os("TRURETURING_ENGINEERING_PROJECT_FILES").filter(|files| !files.is_empty());
    serde_json::to_writer(
        io::stdout().lock(),
        &request.resolve(
            installation,
            files.iter().flat_map(|files| env::split_paths(files)),
        )?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use trureturing_ci_detect::policy::report_workspace_allowed;

    #[test]
    fn report_workspace_requires_an_absolute_executable_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("reader");
        assert!(!installed_report_workspace(directory.path()));
        assert!(!installed_report_workspace(Path::new("Cargo.toml")));
        assert!(!installed_report_workspace(&path));
        std::fs::write(&path, b"reader").unwrap();
        for (mode, allowed) in [(0o644, false), (0o700, true), (0o755, true), (0o600, false)] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(installed_report_workspace(&path), allowed);
        }
        let link = directory.path().join("installed");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(!installed_report_workspace(&link));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(installed_report_workspace(&link));
        std::fs::remove_file(&path).unwrap();
        assert!(!installed_report_workspace(&link));
        assert!(!report_workspace_allowed(false, true, 0o755));
    }

    fn check(args: &[&str]) -> bool {
        accepts(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn capacity_audit_only_accepts_the_implicit_index() {
        assert!(check(&["capacity-audit"]));
        for extra in [
            "",
            "--current",
            "--base=HEAD",
            "--branch=dev",
            "--event=push",
            "--tier=repository",
        ] {
            assert!(!check(&["capacity-audit", extra]));
        }
    }

    #[test]
    fn gate_authority_requires_only_the_check_option() {
        assert!(check(&["gate-authority", "--check"]));
        assert!(!check(&["gate-authority"]));
        assert!(!check(&["gate-authority", "--current"]));
        assert!(!check(&["gate-authority", "--check", "extra"]));
    }

    #[test]
    fn source_requires_current_then_an_optional_protected_base_pair() {
        assert!(check(&["check-source", "--current"]));
        // The repository reader validates the base after reading current inputs.
        for base in ["", "HEAD", "0123456789abcdef0123456789abcdef01234567"] {
            assert!(check(&[
                "check-source",
                "--current",
                "--protected-base",
                base
            ]));
        }
        for args in [
            &["check-source"][..],
            &["check-source", "--current", "--protected-base"],
            &["check-source", "--protected-base", "SHA", "--current"],
            &["check-source", "--current", "--scope-base", "SHA"],
            &[
                "check-source",
                "--current",
                "--protected-base",
                "SHA",
                "--current",
            ],
        ] {
            assert!(!check(args), "{args:?}");
        }
    }

    #[test]
    fn accepts_required_and_optional_pairs_in_the_original_orderings() {
        assert!(check(&["check-current", "--changed-paths-from", "changes"]));
        assert!(check(&[
            "check-current",
            "--scoped-reports-from",
            "reports",
            "--scope-base",
            "SHA",
            "--changed-paths-from",
            "changes"
        ]));
        assert!(check(&[
            "check-current",
            "--changed-paths-from",
            "--scope-base"
        ]));
    }

    #[test]
    fn delta_requires_the_changed_paths_and_a_protected_base() {
        let valid = [
            "check-delta",
            "--changed-paths-from",
            "paths",
            "--protected-base",
            "base",
        ];
        assert!(check(&valid));
        assert!(check(&[
            "check-delta",
            "--scoped-reports-from",
            "reports",
            "--protected-base",
            "base",
            "--changed-paths-from",
            "paths"
        ]));
        for tail in [
            &["--scope-base", "another"][..],
            &["--protected-base", "another"],
            &["--changed-paths-from", "again"],
            &["--scoped-reports-from"],
        ] {
            assert!(!check(&[valid.as_slice(), tail].concat()));
        }
        for invalid in [
            &["check-delta", "--protected-base", "base"][..],
            &[
                "check-delta",
                "--changed-paths-from",
                "paths",
                "--protected-base",
                "  ",
            ],
            &[
                "check-delta",
                "--changed-paths-from",
                "paths",
                "--scope-base",
                "base",
            ],
        ] {
            assert!(!check(invalid));
        }
    }

    #[test]
    fn refuses_missing_duplicate_blank_or_delta_only_arguments() {
        for args in [
            vec![],
            vec!["check-current"],
            vec!["check-current", "--scope-base", "SHA"],
            vec!["check-current", "--changed-paths-from"],
            vec!["check-current", "--changed-paths-from", "\u{2003}"],
            vec![
                "check-current",
                "--changed-paths-from",
                "one",
                "--changed-paths-from",
                "two",
            ],
            vec![
                "check-current",
                "--protected-base",
                "SHA",
                "--changed-paths-from",
                "changes",
            ],
            vec![
                "check-current",
                "--other",
                "x",
                "--changed-paths-from",
                "changes",
            ],
            vec!["check-delta", "--changed-paths-from", "changes"],
        ] {
            assert!(!check(&args), "{args:?}");
        }
    }
}
