use std::{env, ffi::OsString, io, os::unix::process::CommandExt, process::Command};
use trureturing_ci_detect::policy::{
    add_check_option, check_options_complete, gate_authority_options_complete,
    source_options_complete,
};
use trureturing_ci_detect::rule_build_inputs::RuleBuildInputs;

const USAGE: &str = "INFRASTRUCTURE_FAILURE USAGE: check-current [--scope-base SHA] | check-delta --protected-base SHA. Supply --changed-paths-from FILE [--scoped-reports-from FILE]";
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
    if command == "check-source" {
        return source_options_complete(
            options.len(),
            options.first().is_some_and(|arg| arg == "--current"),
            options.get(1).is_some_and(|arg| arg == "--protected-base"),
        );
    }
    let delta = command == "check-delta";
    if !delta && command != "check-current" {
        return false;
    }
    let mut seen = 0;
    for pair in options.chunks(2) {
        let flag = match pair[0].to_str() {
            Some("--changed-paths-from") => 1,
            Some("--scoped-reports-from") => 2,
            Some("--scope-base") if !delta => 4,
            Some("--protected-base") if delta => 4,
            _ => 0,
        };
        let supplied = pair
            .get(1)
            .is_some_and(|s| !s.to_string_lossy().trim().is_empty());
        seen = add_check_option(seen, flag, supplied);
    }
    check_options_complete(seen, delta)
}

fn main() {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if arguments.first().is_some_and(|arg| arg == "check-fast") {
        if arguments.len() != 1 {
            eprintln!("USAGE: trureturing-admission check-fast");
            std::process::exit(2);
        }
        let code = trureturing_ci_detect::check_fast::run().unwrap_or_else(|error| {
            eprintln!("INFRASTRUCTURE_FAILURE check-fast: {error}");
            2
        });
        std::process::exit(code);
    }
    if let Some((command, options)) = arguments.split_first() {
        if command == "route" {
            std::process::exit(trureturing_ci_detect::route::run(options));
        }
        let result = match command.to_str() {
            Some("header-check") => Some(run_header_check(options)),
            Some("project-test") => Some(trureturing_ci_detect::project_test::run(options)),
            Some("solution-project-tests") => {
                Some(trureturing_ci_detect::project_test::run_solution(options))
            }
            _ => None,
        };
        if let Some(result) = result {
            std::process::exit(result.unwrap_or_else(|error| {
                eprintln!(
                    "INFRASTRUCTURE_FAILURE {}: {error}",
                    command.to_string_lossy()
                );
                2
            }));
        }
    }
    if arguments.first().is_some_and(|arg| arg == "compile-proof") {
        let name = arguments.get(1).and_then(|arg| arg.to_str());
        if arguments.len() != 2 || !matches!(name, Some("capability-proof" | "banned-api-proof")) {
            eprintln!(
                "INFRASTRUCTURE_FAILURE compile-proof: USAGE: StrataLint compile-proof capability-proof|banned-api-proof"
            );
            std::process::exit(2);
        }
        let result =
            trureturing_ci_detect::compile_proof::run(name.unwrap()).unwrap_or_else(|error| {
                eprintln!("INFRASTRUCTURE_FAILURE compile-proof: {error}");
                2
            });
        std::process::exit(result);
    }
    if let [command, source] = arguments.as_slice()
        && command == "selftest-source-inventory"
    {
        if let Err(error) = trureturing_ci_detect::selftest_governance::write_inventory(
            std::path::Path::new(source),
            io::stdout().lock(),
        ) {
            eprintln!("{error}");
            std::process::exit(2);
        }
        return;
    }
    if arguments
        .first()
        .is_some_and(|command| command == "selftest")
    {
        if arguments.len() != 1 {
            eprintln!("USAGE: StrataLint selftest");
            std::process::exit(2);
        }
        std::process::exit(trureturing_ci_detect::selftest::run());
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
            _ => USAGE,
        };
        eprintln!("{usage}");
        std::process::exit(2);
    }
    let executable = env::current_exe().unwrap_or_else(|error| {
        eprintln!("INFRASTRUCTURE_FAILURE cannot locate current admission: {error}");
        std::process::exit(2);
    });
    let managed = executable.with_file_name("managed").join("StrataLint.dll");
    let error = Command::new("dotnet").arg(managed).args(arguments).exec();
    eprintln!("INFRASTRUCTURE_FAILURE cannot start current admission: {error}");
    std::process::exit(2);
}

fn run_header_check(options: &[OsString]) -> trureturing_ci_detect::Result<i32> {
    let checker = env::current_exe()?
        .with_file_name("header-check")
        .join("tools/scripts/agent/header-check.sh");
    Err(Command::new("/bin/bash")
        .arg(checker)
        .args(options)
        .exec()
        .into())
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

    fn check(args: &[&str]) -> bool {
        accepts(&args.iter().map(OsString::from).collect::<Vec<_>>())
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
        // The managed repository reader validates the base after reading current inputs.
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
