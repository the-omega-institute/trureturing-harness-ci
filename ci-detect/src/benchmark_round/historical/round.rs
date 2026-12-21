//! Historical checkout only. Current and reviewed candidate rounds keep
//! their own issuer identity, workspace preparation and admission path.
use super::super::{
    Flags, HISTORICAL_SHA, REPORT, SCENARIOS,
    inputs::{STATE, SUFFIXES},
};
use super::{
    Archive, LOCK, Result, Scope, attribution,
    consumers::consumers,
    decode, file_error, json, meter, pinned, policy,
    request::{variable, with_temporary},
    require,
    seed::{MODULE_PARTS, clear_state, field, members, read, save, sha, truthy},
};
use serde_json::{Value, json, value::to_raw_value};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

struct Round<'a> {
    root: &'a Path,
    area: &'a Path,
    evidence: &'a Path,
    scope: &'a Scope,
    repeat: usize,
    early: bool,
    parent: Option<&'a Path>,
}

fn existing_directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(_) if path.is_dir() => Ok(()),
        Err(error) => Err(file_error(path, error).into()),
    }
}

fn historical(root: &Path) -> Result<bool> {
    Ok(field(&read(&root.join(LOCK))?, "source_sha")? == HISTORICAL_SHA)
}

fn early_protocol(revision: &str) -> Result<bool> {
    match revision {
        "early" | "b7062135467cc337e57338f468bcf0e21922de7f" => Ok(true),
        "late" | "3373e894cdaeb3e07213614ffdd695dcd764bb02" => Ok(false),
        _ => Err("expected early or late historical protocol".into()),
    }
}

pub(in super::super) fn round(flags: &Flags, archive: &mut Archive) -> Result<()> {
    let scope = Scope::select(flags.text("--scope")?.parse()?)?;
    let repeat: usize = flags.text("--repeat")?.parse()?;
    require(repeat < 5, "unknown repetition")?;
    let early = early_protocol(flags.text("--protocol")?)?;
    let parent = flags.values.get("--cgroup-parent").map(Path::new);
    let slots = policy::historical_slots(
        scope.size,
        repeat,
        early,
        parent.is_some(),
        flags.local_only,
    )
    .ok_or("invalid historical cgroup or smoke arguments")?;
    let root = env::current_dir()?;
    let round = Round {
        root: &root,
        area: Path::new(flags.value("--area")?),
        evidence: Path::new(flags.value("--evidence")?),
        scope: &scope,
        repeat,
        early,
        parent,
    };
    pinned(&scope)?;
    require(
        cfg!(all(target_os = "linux", target_arch = "aarch64"))
            && variable("RUNNER_ARCH")? == "ARM64",
        "ValueError: hosted ARM runner required",
    )?;
    existing_directory(round.evidence)?;
    // Only the three a2d75f29 checkouts run through this command.
    require(historical(&root)?, "expected historical tools checkout")?;
    for slot in 0..slots {
        let scenario = policy::historical_slot(repeat, slot).ok_or("invalid historical trial")?;
        round.trial(scenario, archive)?;
    }
    if flags.local_only {
        let mut rows = Vec::new();
        for file in fs::read_dir(round.evidence)? {
            let path = file?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                rows.push(read(&path)?);
            }
        }
        attribution::validate_set(&rows)?;
        let original = Path::new(&variable("RUNNER_TEMP")?).join("original-results");
        super::super::smoke::check(round.evidence, round.evidence == original)?;
        if round.evidence != original {
            println!("Four local requests validated under the same delegated service");
        }
    }
    Ok(())
}

fn restore_local(area: &Path, state: &Path, names: &[String], archive: &mut Archive) -> Result<()> {
    let source = area.join("local");
    let destination = state.join("modules");
    if !names.is_empty() {
        fs::create_dir_all(&destination).map_err(|e| file_error(&destination, e))?;
    }
    let mut copies = Vec::new();
    for name in names {
        for suffix in MODULE_PARTS {
            let file = format!("{name}{suffix}");
            copies.push((source.join(&file), destination.join(file)));
        }
    }
    archive.call::<()>("copy2", copies)?;
    for name in ["judge-inputs", "report-candidates"] {
        let from = source.join(name);
        if from.is_dir() {
            archive.call::<String>("copytree", (from, state.join(name)))?;
        }
    }
    Ok(())
}

fn text(path: &Path) -> Result<String> {
    Ok(fs::read_to_string(path).map_err(|e| file_error(path, e))?)
}

fn number(path: &Path) -> Result<f64> {
    let data = text(path)?;
    Ok(data.trim().parse().map_err(|_| {
        format!(
            "ValueError: could not convert string to float: {}",
            super::quote(&data)
        )
    })?)
}

fn check_actions(work: &Value, actions: &[Value], expected: &[String]) -> Result<Vec<String>> {
    let mut extracted = Vec::new();
    for row in actions {
        if field(row, "operation")? == "extract" {
            extracted.push(field(row, "module")?.as_str().ok_or("expected module")?);
        }
    }
    let mut classified = Vec::new();
    for row in actions {
        if field(row, "operation")? == "discover" {
            classified.push(
                field(row, "module")?
                    .as_str()
                    .ok_or("expected module")?
                    .to_owned(),
            );
        }
    }
    // The action counter is unordered, but the work log is ordered.
    let mut sorted = expected.iter().map(String::as_str).collect::<Vec<_>>();
    sorted.sort_unstable();
    extracted.sort_unstable();
    let counts_match = extracted == sorted;
    let listed_match = counts_match && field(work, "extracted_module_names")? == &json!(expected);
    require(
        policy::historical_extraction(counts_match, listed_match),
        "ValueError: unexpected extraction",
    )?;
    require(
        field(work, "compiled_modules")? == 0 && !truthy(field(work, "compiled_module_names")?),
        "ValueError: unexpected compiler work",
    )?;
    Ok(classified)
}

fn check_restore(
    scenario: usize,
    names: &[String],
    expected: &[String],
    restored: &Value,
) -> Result<usize> {
    let hits = if policy::historical_remote(scenario) {
        let mut hits: BTreeSet<_> = names.iter().collect();
        for name in expected {
            hits.remove(name);
        }
        hits
    } else {
        BTreeSet::new()
    };
    let matches = field(restored, "hits")? == &json!(hits);
    let transferred = matches && truthy(field(restored, "bytes")?);
    require(
        policy::historical_restoration(matches, !hits.is_empty(), transferred),
        "ValueError: incorrect remote restoration",
    )?;
    Ok(hits.len())
}

fn check_compiler(root: &Path, area: &Path) -> Result<()> {
    let compiler = read(&area.join("compiled.json"))?;
    for (path, expected) in compiler.as_object().ok_or("expected compiler manifest")? {
        require(
            expected.as_str() == Some(sha(&root.join(path))?.as_str()),
            "ValueError: compiler inputs changed",
        )?;
    }
    Ok(())
}

fn summary(row: &Value) -> Result<String> {
    let keys = [
        "scope",
        "round",
        "driver",
        "workers",
        "scenario",
        "seconds",
        "peak_tree_rss_bytes",
    ];
    let mut fields = Vec::new();
    for key in keys {
        let bytes = json::historical_line(&to_raw_value(field(row, key)?)?)?;
        fields.push(format!(
            "\"{key}\": {}",
            std::str::from_utf8(&bytes)?.trim_end()
        ));
    }
    Ok(format!("{{{}}}", fields.join(", ")))
}

impl Round<'_> {
    fn trial(&self, index: usize, archive: &mut Archive) -> Result<()> {
        let manifest = read(&self.area.join("reference.json"))?;
        let names = field(&manifest, "names")?;
        let state = self.root.join(STATE);
        clear_state(&state, archive)?;
        let names: Vec<String> = serde_json::from_value(names.clone())?;
        if index == 0 {
            restore_local(self.area, &state, &names, archive)?;
        }
        with_temporary(self.area, |output| {
            let scenario = SCENARIOS[index];
            let id =
                env::var(format!("BENCH_{}_ID", scenario.to_ascii_uppercase())).unwrap_or_default();
            let mut command = Command::new(env::current_exe()?);
            command
                .args(["historical-request", "--area"])
                .arg(self.area)
                .arg("--output")
                .arg(output)
                .args(["--scenario", scenario])
                .env("STRATALINT_SCOPED_REPORT_DRIVER", "lake")
                .env("STRATALINT_NATIVE_REPORT_WORKERS", "1")
                .env("BENCH_ARTIFACT", &id);
            let measured = meter::observe(&mut command, self.early, self.parent)?;
            self.finish(output, &manifest, &names, index, &id, measured)
        })
    }

    fn finish(
        &self,
        output: &Path,
        manifest: &Value,
        names: &[String],
        index: usize,
        artifact: &str,
        measured: meter::Measurement,
    ) -> Result<()> {
        let logs = output.join("logs");
        let work = read(&logs.join("work.json"))?;
        members(self.scope, &read(&logs.join("selected-modules.json"))?)?;
        let actions: Vec<Value> = text(&logs.join("module-work.jsonl"))?
            .lines()
            .map(|line| decode(line.as_bytes()))
            .collect::<Result<_>>()?;
        let omitted = field(manifest, "omitted")?;
        let expected = match index {
            2 => serde_json::from_value(omitted.clone())?,
            3 => names.to_vec(),
            _ => Vec::new(),
        };
        let classified = check_actions(&work, &actions, &expected)?;
        let restored = read(&output.join("restored.json"))?;
        let hits = check_restore(index, names, &expected, &restored)?;
        let mut checks = json!({});
        for suffix in SUFFIXES {
            checks[suffix] = json!(sha(&output.join(format!("{REPORT}{suffix}")))?);
        }
        require(
            &checks == field(manifest, "outputs")?,
            "ValueError: reference report, materials, attestation or provenance differs",
        )?;
        let (codes, verdicts) = consumers(self.area, &output.join(REPORT))?;
        let through = meter::monotonic()? - measured.start;
        let prep =
            number(&self.area.join("build-finish"))? - number(&self.area.join("build-start"))?;
        check_compiler(self.root, self.area)?;
        require(
            measured.peak > 0,
            "ValueError: process tree sampled no resident memory",
        )?;
        let extra = if historical(self.root)? {
            Value::Null
        } else {
            read(&self.area.join("report-prepare.json"))?
        };
        let scope = self.scope.size;
        let repeat = self.repeat;
        let scenario = SCENARIOS[index];
        let mut row = json!({
            "scope":scope, "snapshot":self.scope.head, "round":repeat,
            "scenario":scenario, "driver":"historical", "workers":1,
            "seconds":measured.elapsed, "through_consumers_seconds":through,
            "added_report_preparation":extra, "charged_seconds":measured.elapsed,
            "compiler_preparation_seconds":prep,
            "preparation_and_request_through_consumers_seconds":prep + through,
            "peak_tree_rss_bytes":measured.peak, "memory_limit_bytes":meter::memory_limit()?,
            "rss_sampling_seconds":0.2, "swap_pages":meter::delta(&measured.before, measured.after)?, "restored":hits,
            "download_bytes":field(&restored,"bytes")?, "artifact_id":artifact,
            "semantic_origins_sha256":field(manifest, "semantic_origins_sha256")?,
            "source_inputs_sha256":field(manifest, "source_inputs_sha256")?,
            "production_origin":field(manifest,"production_origin")?,
            "extracted":expected, "classified":classified, "compiled_modules":work["compiled_modules"],
            "outputs":checks, "consumers":codes, "verdicts":verdicts, "input_scope_hash":self.scope.members,
            "pin":read(&self.root.join(LOCK))?, "compiled_sha256":sha(&self.area.join("compiled.json"))?,
            "image":env::var("ImageVersion").ok(), "run":variable("GITHUB_RUN_ID")?,
            "integration":variable("GITHUB_SHA")?,
        });
        if let Some(sample) = measured.group {
            row["request_cgroup"] = sample;
            // The original trial validates attribution but only the summary
            // applies the boolean swap verdict.
            attribution::attributed(&row)?;
        }
        save(
            &self
                .evidence
                .join(format!("{scope}-{repeat}-{scenario}-historical-1.json")),
            &row,
        )?;
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "{}", summary(&row)?)?;
        stdout.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_historical_driver_objects_preserve_ordering() -> Result<()> {
        assert!(early_protocol("b7062135467cc337e57338f468bcf0e21922de7f")?);
        assert!(!early_protocol("3373e894cdaeb3e07213614ffdd695dcd764bb02")?);
        Ok(())
    }

    #[test]
    fn a_prefix_or_unknown_driver_has_no_default_protocol() {
        for id in ["", "3373e894", "b7062135467cc337e57338f468bcf0e21922de70"] {
            assert!(early_protocol(id).is_err());
        }
    }

    #[test]
    fn only_late_delegated_runs_have_a_local_smoke_trial() {
        for scope in [218, 219, 373] {
            for repeat in 0..5 {
                for early in [true, false] {
                    assert_eq!(
                        policy::historical_slots(scope, repeat, early, false, false),
                        Some(4)
                    );
                    assert_eq!(
                        policy::historical_slots(scope, repeat, early, false, true),
                        None
                    );
                    assert_eq!(
                        policy::historical_slots(scope, repeat, early, true, false),
                        (!early).then_some(4)
                    );
                    assert_eq!(
                        policy::historical_slots(scope, repeat, early, true, true),
                        (!early && scope == 218 && repeat == 0).then_some(1)
                    );
                }
            }
        }
    }

    #[test]
    fn each_repeat_rotates_four_historical_requests() {
        for repeat in 0..5 {
            let mut expected = [0, 1, 2, 3];
            expected.rotate_left(repeat % 4);
            let slots = [0, 1, 2, 3].map(|slot| policy::historical_slot(repeat, slot));
            assert_eq!(slots, expected.map(Some));
            assert_eq!(policy::historical_slot(repeat, 4), None);
        }
        assert_eq!(policy::historical_slot(5, 0), None);
    }

    #[test]
    fn preserve_action_counts_and_discovery_order_without_current_totals() -> Result<()> {
        let mut work = json!({"extracted_module_names":["a","b"],"compiled_modules":0,"compiled_module_names":[]});
        let expected = ["a".into(), "b".into()];
        let mut actions = vec![
            json!({"operation":"extract","module":"b"}),
            json!({"operation":"discover","module":"b"}),
            json!({"operation":"extract","module":"a"}),
            json!({"operation":"discover","module":"a"}),
            json!({"operation":"discover","module":"b"}),
        ];
        assert_eq!(check_actions(&work, &actions, &expected)?, ["b", "a", "b"]);
        work["extracted_module_names"] = json!(["b", "a"]);
        assert_eq!(
            check_actions(&work, &actions, &expected)
                .unwrap_err()
                .to_string(),
            "ValueError: unexpected extraction"
        );
        work["extracted_module_names"] = json!(expected);
        work["compiled_modules"] = json!(1);
        assert_eq!(
            check_actions(&work, &actions, &expected)
                .unwrap_err()
                .to_string(),
            "ValueError: unexpected compiler work"
        );
        actions.push(actions[0].clone());
        assert_eq!(
            check_actions(&work, &actions, &expected)
                .unwrap_err()
                .to_string(),
            "ValueError: unexpected extraction"
        );
        Ok(())
    }

    #[test]
    fn remote_hits_are_sorted_and_partial_excludes_omissions() -> Result<()> {
        let names = ["b".into(), "a".into()];
        let all = json!({"hits":["a","b"],"bytes":42});
        let some = json!({"hits":["a"],"bytes":42});
        let none = json!({"hits":[],"bytes":0});
        assert_eq!(check_restore(1, &names, &[], &all)?, 2);
        assert_eq!(check_restore(2, &names, &names[..1], &some)?, 1);
        assert_eq!(check_restore(0, &names, &[], &none)?, 0);
        assert_eq!(check_restore(3, &names, &names, &none)?, 0);
        assert!(check_restore(1, &names, &[], &json!({"hits":["b","a"],"bytes":42})).is_err());
        assert!(check_restore(2, &names, &names[..1], &json!({"hits":["a"],"bytes":0})).is_err());
        assert_eq!(
            check_restore(1, &names, &[], &json!({"hits":[]}))
                .unwrap_err()
                .to_string(),
            "ValueError: incorrect remote restoration"
        );
        Ok(())
    }

    #[test]
    fn progress_line_preserves_field_order_and_elapsed_float() -> Result<()> {
        let row = json!({"scope":218,"round":2,"driver":"historical","workers":1,
            "scenario":"partial","seconds":10.4_f64-10.1_f64,"peak_tree_rss_bytes":16384,"restored":207});
        assert_eq!(
            summary(&row)?,
            r#"{"scope": 218, "round": 2, "driver": "historical", "workers": 1, "scenario": "partial", "seconds": 0.3000000000000007, "peak_tree_rss_bytes": 16384}"#
        );
        Ok(())
    }
}
