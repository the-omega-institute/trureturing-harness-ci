//! Replay the historical request subprocess in the historical checkout.
//! The parent trial owns the local copies, cleanup and driver environment.
use super::super::{Flags, SCENARIOS, inputs::BUILD, request::Restored};
use super::{
    Archive, Command, Path, Result, Value, env, execute, file_error, fs, policy, require,
    seed::{field, make_report, read, save, sha},
};
use serde::Deserialize;
use serde_json::json;

pub(super) fn variable(key: &str) -> Result<String> {
    Ok(env::var(key).map_err(|_| format!("KeyError: '{key}'"))?)
}

fn validate_members(members: &[String]) -> Result<()> {
    require(
        policy::historical_archive(
            members.len(),
            members.iter().any(|name| name == "index.json"),
            members.iter().any(|name| name == "report.tar.gz"),
        ),
        "ValueError: unexpected artifact members",
    )
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Reply {
    Download { matches: bool },
    Done { hits: Vec<String> },
}

fn restore(area: &Path, scenario: &str, names: &Value, archive: &mut Archive) -> Result<Restored> {
    let artifact = variable("BENCH_ARTIFACT")?;
    let number: Option<String> = archive.call("decimal", &artifact)?;
    require(
        policy::historical_artifact(number.is_some(), number.as_deref() == Some("0")),
        "ValueError: missing immutable Actions artifact id",
    )?;
    let repo = variable("GITHUB_REPOSITORY")?;
    with_temporary(area, |directory| {
        download(area, scenario, names, archive, directory, &repo, &artifact)
    })
}

pub(super) fn with_temporary<T>(
    area: &Path,
    process: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
    let stage = tempfile::Builder::new()
        .prefix("tmp")
        .rand_bytes(8)
        .tempdir_in(area)?;
    let result = process(stage.path());
    let path = stage.path().to_owned();
    // TemporaryDirectory exits before restored.json is written. A cleanup
    // error takes precedence even when the download itself failed.
    if let Err(error) = stage.close()
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(file_error(&path, error).into());
    }
    result
}

fn download(
    area: &Path,
    scenario: &str,
    names: &Value,
    archive: &mut Archive,
    directory: &Path,
    repo: &str,
    artifact: &str,
) -> Result<Restored> {
    let outer = directory.join("download.zip");
    let stream = fs::File::create(&outer).map_err(|e| file_error(&outer, e))?;
    execute(
        Command::new("gh")
            .arg("api")
            .arg(format!("repos/{repo}/actions/artifacts/{artifact}/zip"))
            .stdout(stream),
        false,
    )?;
    let members: Vec<String> = archive.call("zip_open", &outer)?;
    validate_members(&members)?;
    archive.call::<()>("zip_extract", directory)?;
    let index = directory.join("index.json");
    let anchor = area.join(format!("{scenario}.sha256"));
    require(
        sha(&index)? == fs::read_to_string(&anchor).map_err(|e| file_error(&anchor, e))?,
        "ValueError: downloaded index changed",
    )?;
    let index = read(&index)?;
    archive.call::<()>("restore_targets", names)?;
    let options = if variable("STRATALINT_SCOPED_REPORT_DRIVER")? == "direct" {
        json!({"report_candidates": true})
    } else {
        json!({})
    };
    let mut reply: Reply = archive.call(
        "restore_artifacts",
        (names, index, env::current_dir()?.join(BUILD), options),
    )?;
    loop {
        match reply {
            Reply::Download { matches } => {
                let answer = if matches {
                    json!({"source": directory.join("report.tar.gz")})
                } else {
                    json!({"error": "unregistered shard request"})
                };
                reply = archive.exchange(answer)?;
            }
            Reply::Done { mut hits } => {
                hits.sort_unstable();
                let bytes = outer.metadata().map_err(|e| file_error(&outer, e))?.len();
                return Ok(Restored { hits, bytes });
            }
        }
    }
}

fn usage_error(message: String) -> Box<dyn std::error::Error> {
    eprintln!("usage: scoped_report.py request [-h] --area AREA --output OUTPUT");
    eprintln!("                                --scenario {{local,remote,partial,cold}}");
    eprintln!("scoped_report.py request: error: {message}");
    super::LibraryExit(2).into()
}

pub(in super::super) fn request(
    args: impl Iterator<Item = std::ffi::OsString>,
    archive: &mut Archive,
) -> Result<()> {
    let keys = ["--area", "--output", "--scenario"];
    let flags = Flags::parse(args, &keys, false).map_err(|error| {
        eprintln!("scoped benchmark: {error}");
        super::LibraryExit(2)
    })?;
    let scenario = if let Ok(raw) = flags.text("--scenario") {
        Some(super::super::scenario(raw).map_err(|_| {
            usage_error(format!(
                "argument --scenario: invalid choice: {} (choose from {})",
                super::quote(raw),
                SCENARIOS.join(", ")
            ))
        })?)
    } else {
        None
    };
    let missing = keys
        .into_iter()
        .filter(|name| flags.value(name).is_err())
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(usage_error(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        )));
    }
    run(
        Path::new(flags.value("--area")?),
        Path::new(flags.value("--output")?),
        scenario.ok_or("invalid scenario")?,
        archive,
    )
}

fn run(area: &Path, output: &Path, scenario: usize, archive: &mut Archive) -> Result<()> {
    let manifest = read(&area.join("reference.json"))?;
    let restored = if policy::historical_remote(scenario) {
        if manifest.is_array() {
            return Err("TypeError: list indices must be integers or slices, not str".into());
        }
        restore(
            area,
            SCENARIOS[scenario],
            field(&manifest, "names")?,
            archive,
        )?
    } else {
        Restored {
            hits: Vec::new(),
            bytes: 0,
        }
    };
    save(&output.join("restored.json"), &restored)?;
    make_report(area, output, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_failure_precedes_success_and_restore_errors() -> Result<()> {
        for successful in [true, false] {
            let area = tempfile::tempdir()?;
            let error = with_temporary(area.path(), |path| {
                fs::remove_dir(path)?;
                fs::write(path, b"cannot remove as directory")?;
                require(successful, "restore failed")
            })
            .unwrap_err();
            assert!(
                error.to_string().starts_with("NotADirectoryError:"),
                "{error}"
            );
        }
        Ok(())
    }

    #[test]
    fn only_remote_and_partial_use_artifacts() {
        assert_eq!(SCENARIOS, ["local", "remote", "partial", "cold"]);
        assert_eq!(
            [0, 1, 2, 3].map(policy::historical_remote),
            [false, true, true, false]
        );
        assert!(policy::historical_artifact(true, false));
        assert!(!policy::historical_artifact(false, false));
        assert!(!policy::historical_artifact(true, true));
    }

    #[test]
    fn zip_requires_two_exact_distinct_members_in_either_order() -> Result<()> {
        let index = String::from("index.json");
        let shard = String::from("report.tar.gz");
        validate_members(&[index.clone(), shard.clone()])?;
        validate_members(&[shard.clone(), index.clone()])?;
        for members in [
            vec![],
            vec![index.clone()],
            vec![index.clone(), index.clone()],
            vec![shard.clone(), shard.clone()],
            vec![index.clone(), shard.clone(), "extra".into()],
            vec![shard, "./index.json".into()],
        ] {
            assert_eq!(
                validate_members(&members).unwrap_err().to_string(),
                "ValueError: unexpected artifact members"
            );
        }
        Ok(())
    }
}
