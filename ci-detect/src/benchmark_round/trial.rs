use super::{
    CONFIGS, Flags, Issuer, REPORT, Result, SCENARIOS, checked, env, hex, inputs, json, policy,
    program, read, request, require, write_new,
};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};
use trureturing_ci_detect::policy::benchmark_consumer_statuses;

#[derive(Deserialize)]
struct Consumers {
    codes: [i32; 3],
    scribe_sha256: String,
    current: Box<RawValue>,
    delta: Box<RawValue>,
}

fn verdicts(evidence: Consumers) -> Result<([i32; 3], [String; 3])> {
    let [scribe, current, delta] = evidence.codes;
    require(
        benchmark_consumer_statuses(scribe, current, delta),
        format!("consumer verdicts: {:?}", evidence.codes),
    )?;
    require(hex(&evidence.scribe_sha256, 64), "invalid Scribe digest")?;
    for verdict in [&evidence.current, &evidence.delta] {
        #[derive(Deserialize)]
        struct Verdict {
            executed: Vec<String>,
        }
        let value: Verdict = json::object(verdict.get().as_bytes())?;
        require(
            value.executed.iter().all(|rule| !rule.is_empty()),
            "invalid admission verdict",
        )?;
    }
    Ok((
        evidence.codes,
        [
            evidence.scribe_sha256,
            json::semantic_digest(&evidence.current)?,
            json::semantic_digest(&evidence.delta)?,
        ],
    ))
}

fn consumers(run: &Round, dir: &Path) -> Result<([i32; 3], [String; 3])> {
    let checkout = run
        .checkout
        .as_ref()
        .map(ConsumerCheckout::path)
        .unwrap_or(&run.root);
    let result = dir.join("consumer-verdicts.json");
    let admission = program("BENCH_ROUND_ADMISSION")?;
    let scribe = PathBuf::from(
        env::var_os("BENCH_ROUND_SCRIBE_DLL").ok_or("missing BENCH_ROUND_SCRIBE_DLL")?,
    );
    require(
        scribe.is_absolute() && scribe.is_file(),
        "missing installed Scribe",
    )?;
    checked(
        Command::new(program("BENCH_ROUND_CONSUMERS")?)
            .current_dir(checkout)
            .env("GITHUB_WORKSPACE", checkout)
            .arg(program("BENCH_ROUND_DOTNET")?)
            .arg(scribe)
            .arg(&admission)
            .arg(&admission)
            .arg(dir.join(REPORT))
            .arg(run.area.join("roots"))
            .arg(run.area.join("documents"))
            .arg(run.area.join("changed"))
            .arg(&run.pair.base)
            .arg(&result),
    )?;
    verdicts(read(&result)?)
}

#[derive(Deserialize)]
struct Selection {
    modules: Vec<Module>,
}

#[derive(Deserialize)]
struct Module {
    module: String,
}

#[derive(Deserialize)]
struct Work {
    selected_modules: usize,
    extracted_modules: usize,
    compiled_modules: usize,
    extracted_module_names: Vec<String>,
    compiled_module_names: Vec<String>,
}

#[derive(Deserialize)]
struct Action {
    module: Option<String>,
    operation: String,
}

struct Observation {
    extracted: Vec<String>,
    classified: Vec<String>,
    restored: request::Restored,
    compiled_modules: usize,
}

fn observations(
    directory: &Path,
    reference: &inputs::Reference,
    scenario: usize,
    direct: bool,
    exit_ok: bool,
    peak: u64,
) -> Result<Observation> {
    let logs = directory.join("logs");
    let work: Work = read(&logs.join("work.json"))?;
    let restored: request::Restored = read(&directory.join("restored.json"))?;
    let selection: Selection = read(&logs.join("selected-modules.json"))?;
    let mut selected: Vec<_> = selection
        .modules
        .into_iter()
        .map(|row| row.module)
        .collect();
    selected.sort_unstable();
    require(
        selected == reference.names
            && work.selected_modules == selected.len()
            && work.extracted_modules == work.extracted_module_names.len(),
        "unexpected selected coverage or work totals",
    )?;
    let mut rows = Vec::with_capacity(selected.len());
    for _ in &selected {
        rows.push(policy::ModuleWork {
            omitted: false,
            extracted: 0,
            recorded: false,
            restored: false,
        });
    }
    for index in inputs::positions(&selected, &reference.omitted)? {
        rows[index].omitted = true;
    }
    for index in inputs::positions(&selected, &work.extracted_module_names)? {
        rows[index].recorded = true;
    }
    for index in inputs::positions(&selected, &restored.hits)? {
        rows[index].restored = true;
    }
    let mut classified = Vec::new();
    for line in fs::read_to_string(logs.join("module-work.jsonl"))?.lines() {
        let action: Action = json::object(line.as_bytes())?;
        match action.operation.as_str() {
            "extract" | "discover" => {
                let module = action.module.ok_or("missing work module")?;
                let index = selected
                    .binary_search(&module)
                    .map_err(|_| format!("work outside selected scope: {module}"))?;
                if action.operation == "extract" {
                    rows[index].extracted += 1;
                } else {
                    classified.push(module);
                }
            }
            "compile" | "compiled" => return Err("compiler action in module work log".into()),
            _ => {}
        }
    }
    require(
        policy::check_work(scenario, &rows),
        "unexpected extraction or remote restoration membership",
    )?;
    require(
        policy::request_complete(
            scenario,
            direct,
            exit_ok,
            work.compiled_modules,
            work.compiled_module_names.len(),
            classified.len(),
            restored.bytes > 0,
            peak,
        ),
        "request exit, compiler work, classification, transfer or RSS differs from contract",
    )?;
    Ok(Observation {
        extracted: work.extracted_module_names,
        classified,
        restored,
        compiled_modules: work.compiled_modules,
    })
}

#[derive(Deserialize)]
struct Preparation {
    extra_build_seconds: f64,
    program_verification_seconds: f64,
}

fn prepare_consumer_lock(
    checkout: &Path,
    selected_hash: Option<&str>,
    install: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let lock = checkout.join(super::LOCK);
    let file = match fs::symlink_metadata(&lock) {
        Ok(meta) => Some(meta),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let verified = match (selected_hash, &file) {
        (Some(expected), Some(meta)) if meta.is_file() => super::digest(&lock)? == expected,
        _ => false,
    };
    match policy::consumer_release(selected_hash.is_some(), file.is_some(), verified) {
        Some(true) => install()?,
        Some(false) => (),
        None => {
            return Err("consumer tools release differs from the selected candidate lock".into());
        }
    }
    Ok(())
}

/// Consumers inspect the exact paired candidate, including its Git index and
/// untracked files. Request-only installation files belong to the measurement checkout.
struct ConsumerCheckout {
    root: PathBuf,
    dir: tempfile::TempDir,
}

impl ConsumerCheckout {
    fn open(root: &Path, area: &Path, snapshot: &str, pair: &inputs::Pair) -> Result<Self> {
        let delta = |before: &str, after: &str| {
            super::output(Command::new("git").current_dir(root).args([
                "diff-tree",
                "--no-commit-id",
                "--no-renames",
                "--no-abbrev",
                "--raw",
                "-r",
                "-z",
                before,
                after,
            ]))
        };
        let submitted = delta(&format!("{snapshot}^1"), snapshot)?;
        require(
            !submitted.is_empty() && submitted == delta(&pair.base, &pair.tree)?,
            "paired consumer tree differs from the historical change",
        )?;
        let dir = tempfile::Builder::new()
            .prefix("benchmark-consumers-")
            .tempdir_in(area)?;
        checked(
            Command::new("git")
                .current_dir(root)
                .args(["worktree", "add", "--detach", "--no-checkout"])
                .arg(dir.path())
                .arg(snapshot),
        )?;
        let checkout = Self {
            root: root.to_owned(),
            dir,
        };
        checked(Command::new("git").current_dir(checkout.path()).args([
            "read-tree",
            "--reset",
            "-u",
            &pair.tree,
        ]))?;
        prepare_consumer_lock(checkout.path(), pair.lock_sha256.as_deref(), || {
            checked(
                Command::new("python3")
                    .current_dir(checkout.path())
                    .env("GITHUB_WORKSPACE", checkout.path())
                    .args([
                        "-I",
                        "-B",
                        ".github/scripts/install-tools.py",
                        "--cache-from",
                    ])
                    .arg(root),
            )?;
            checked(
                Command::new("make")
                    .current_dir(checkout.path())
                    .env("GITHUB_WORKSPACE", checkout.path())
                    .args([
                        "-C",
                        "tools",
                        "dotnet",
                        "DOTNET_PROJECT=tools/StrataLint.Lean/StrataLint.Lean.csproj",
                    ]),
            )
        })?;
        Ok(checkout)
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for ConsumerCheckout {
    fn drop(&mut self) {
        if let Err(error) = checked(
            Command::new("git")
                .current_dir(&self.root)
                .args(["worktree", "remove", "--force"])
                .arg(self.path()),
        ) {
            eprintln!("removing benchmark consumer checkout: {error}");
        }
    }
}

/// The report verifier needs its own physical Lake checkout, including Git
/// dependencies, compiled inputs and the prepared Inspector configuration.
fn prepare_admission_cache(root: &Path, checkout: &Path, area: &Path) -> Result<()> {
    let matches_pin = |name: &str| -> Result<bool> {
        Ok(fs::read(root.join(name))? == fs::read(checkout.join(name))?)
    };
    require(
        policy::admit_prepared_cache(
            matches_pin("lake-manifest.json")?,
            matches_pin("lean-toolchain")?,
        ),
        "paired admission manifest or toolchain differs from the prepared checkout",
    )?;
    let cache = Path::new(".lake");
    let config = Path::new("tools/lean-inspector-reg/.lake/config");
    for (source, destination) in [
        (root.join(cache), checkout.join(cache)),
        (area.join("prepared-lake-config"), checkout.join(config)),
    ] {
        require(
            fs::symlink_metadata(&source)?.is_dir() && super::absent(&destination)?,
            format!(
                "invalid prepared cache handoff to {}",
                destination.display()
            ),
        )?;
        fs::create_dir_all(destination.parent().ok_or("missing cache parent")?)?;
        let mut copy = Command::new("cp");
        // GNU cp uses copy-on-write when the runner filesystem supports it.
        #[cfg(target_os = "linux")]
        copy.arg("--reflink=auto");
        checked(copy.arg("-a").arg(&source).arg(&destination))?;
    }
    Ok(())
}

struct Round {
    root: PathBuf,
    area: PathBuf,
    evidence: PathBuf,
    scope: inputs::Scope,
    repeat: usize,
    pair: inputs::Pair,
    checkout: Option<ConsumerCheckout>,
    pin: Value,
    reference: inputs::Reference,
    compiler: String,
    preparation: Value,
    preparation_seconds: f64,
    preparation_charge: f64,
    run: String,
    integration: String,
    image: Option<String>,
}

impl Round {
    fn new(flags: &Flags, issuer: Issuer, reviewed: bool) -> Result<Self> {
        let root = env::current_dir()?;
        let area = flags.directory("--area")?;
        let scope = inputs::Scope::select(flags.text("--scope")?.parse()?)?;
        let repeat = flags.text("--repeat")?.parse()?;
        require(
            policy::trial_slot(repeat, 0, flags.local_only).is_some()
                && (!flags.local_only || scope.size == 218),
            "invalid benchmark round or qualification selection",
        )?;
        let pair = inputs::comparison(&root, &area, &scope, reviewed)?;
        let (checkout, pin) = if reviewed {
            require(
                !flags.local_only
                    || policy::reviewed_local(
                        flags.local_only,
                        flags.values.contains_key("--cgroup-parent"),
                        scope.size,
                        repeat,
                    ),
                "reviewed smoke requires the delegated 218 local round",
            )?;
            (None, inputs::reviewed_pin(&root)?)
        } else {
            let checkout = ConsumerCheckout::open(&root, &area, scope.head, &pair)?;
            prepare_admission_cache(&root, checkout.path(), &area)?;
            (Some(checkout), serde_json::to_value(issuer)?)
        };
        let reference = inputs::load_reference(&area, &scope)?;
        let compiler = inputs::compiler_hash(&root, &area)?;
        let preparation_bytes = fs::read(area.join("report-prepare.json"))?;
        let prep: Preparation = json::object(&preparation_bytes)?;
        let preparation: Value = json::object(&preparation_bytes)?;
        let time =
            |name| -> Result<f64> { Ok(fs::read_to_string(area.join(name))?.trim().parse()?) };
        let preparation_seconds = time("build-finish")? - time("build-start")?;
        require(
            [
                preparation_seconds,
                prep.extra_build_seconds,
                prep.program_verification_seconds,
            ]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.0),
            "invalid report preparation timing",
        )?;
        let preparation_charge = prep.extra_build_seconds + prep.program_verification_seconds;
        require(
            preparation_charge.is_finite(),
            "invalid report preparation charge",
        )?;
        let evidence = PathBuf::from(flags.value("--evidence")?);
        fs::create_dir_all(&evidence)?;
        let run = env::var("GITHUB_RUN_ID")?;
        require(request::artifact_id(&run), "invalid Actions run identity")?;
        Ok(Self {
            root,
            area,
            evidence,
            scope,
            repeat,
            pair,
            checkout,
            pin,
            reference,
            compiler,
            preparation,
            preparation_seconds,
            preparation_charge,
            run,
            integration: env::var("GITHUB_SHA")?,
            image: env::var("ImageVersion").ok(),
        })
    }
}

pub(super) fn round(flags: Flags, pin: Issuer, reviewed: bool) -> Result<()> {
    require(
        cfg!(all(target_os = "linux", target_arch = "aarch64"))
            && env::var("RUNNER_ARCH").as_deref() == Ok("ARM64"),
        "hosted Linux ARM64 runner required",
    )?;
    if reviewed {
        return measured_round(flags, pin, true);
    }
    if let Some(profile) = env::var_os("BENCH_ROUND_SLOT_PROFILE") {
        return super::workspace::with_request_workspace(
            &env::current_dir()?,
            &flags.directory("--area")?,
            Path::new(&profile),
            || measured_round(flags, pin, false),
        );
    }
    measured_round(flags, pin, false)
}

fn measured_round(flags: Flags, pin: Issuer, reviewed: bool) -> Result<()> {
    let run = Round::new(&flags, pin, reviewed)?;
    let parent = flags.values.get("--cgroup-parent").map(PathBuf::from);
    require(
        !flags.local_only || parent.is_some(),
        "local-only qualification requires delegation",
    )?;
    for (scenario, config) in
        (0..12).filter_map(|slot| policy::trial_slot(run.repeat, slot, flags.local_only))
    {
        #[cfg(target_os = "linux")]
        trial(&run, scenario, config, parent.as_deref())?;
        #[cfg(not(target_os = "linux"))]
        let _ = (scenario, config);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn trial(run: &Round, scenario: usize, config: usize, parent: Option<&Path>) -> Result<()> {
    use super::{absent, linux};
    let scenario_name = SCENARIOS[scenario];
    let (driver, workers) = CONFIGS[config];
    let direct = driver == "direct";
    let artifact = match scenario_name {
        "remote" => env::var("BENCH_REMOTE_ID")?,
        "partial" => env::var("BENCH_PARTIAL_ID")?,
        _ => String::new(),
    };
    require(
        policy::request_mode(scenario, direct, workers, !artifact.is_empty())
            && (artifact.is_empty() || request::artifact_id(&artifact)),
        "invalid scenario artifact",
    )?;
    let filename = format!(
        "{}-{}-{scenario_name}-{driver}-{workers}.json",
        run.scope.size, run.repeat
    );
    let target = run.evidence.join(filename);
    require(absent(&target)?, "sample already exists")?;
    request::prepare_state(&run.root, &run.area, &run.reference.names, scenario == 0)?;
    let directory = tempfile::tempdir_in(&run.area)?;
    let reviewed = run.checkout.is_none();
    let mut command = Command::new(env::current_exe()?);
    command
        .arg(if reviewed {
            "reviewed-request"
        } else {
            "request"
        })
        .arg("--area")
        .arg(&run.area)
        .arg("--output")
        .arg(directory.path())
        .args(["--scenario", scenario_name])
        .env("STRATALINT_SCOPED_REPORT_DRIVER", driver)
        .env("STRATALINT_NATIVE_REPORT_WORKERS", workers.to_string())
        .env("BENCH_ARTIFACT", &artifact);
    let guard = if direct {
        let guard = request::LakeGuard::install(&run.area)?;
        guard.apply(&mut command)?;
        Some(guard)
    } else {
        None
    };
    let leaf = parent.map(linux::Leaf::open).transpose()?;
    let before = linux::swap_pages()?;
    let start_monotonic = linux::monotonic()?;
    let start = Instant::now();
    let (status, pid, peak) = linux::observe(&mut command, leaf.as_ref())?;
    let elapsed = start.elapsed().as_secs_f64();
    let after = linux::swap_pages()?;
    let swap = linux::swap_delta(&before, &after)?;
    let cgroup = leaf
        .map(|leaf| {
            leaf.finish(
                pid,
                status,
                start_monotonic,
                start,
                elapsed,
                &before,
                &after,
            )
        })
        .transpose()?;
    if let Some(guard) = guard {
        guard.finish()?;
    }
    require(status == 0, format!("scoped request failed: {status}"))?;
    let observed = observations(
        directory.path(),
        &run.reference,
        scenario,
        direct,
        status == 0,
        peak,
    )?;
    let hashes = inputs::report_hashes(directory.path(), &run.reference)?;
    let (codes, verdicts) = consumers(run, directory.path())?;
    let through_consumers = start.elapsed().as_secs_f64();
    require(
        inputs::report_hashes(directory.path(), &run.reference)? == hashes,
        "consumers changed report inputs",
    )?;
    require(
        inputs::compiler_hash(&run.root, &run.area)? == run.compiler,
        "compiler manifest changed",
    )?;
    require(
        inputs::comparison(&run.root, &run.area, &run.scope, reviewed)? == run.pair,
        "comparison changed during request",
    )?;
    let mut row = json!({
        "scope": run.scope.size, "snapshot": run.scope.head, "round": run.repeat, "scenario": scenario_name,
        "driver": driver, "workers": workers, "seconds": elapsed, "through_consumers_seconds": through_consumers,
        "added_report_preparation": run.preparation,
        "charged_seconds": elapsed + if direct { run.preparation_charge } else { 0.0 },
        "compiler_preparation_seconds": run.preparation_seconds,
        "preparation_and_request_through_consumers_seconds": run.preparation_seconds + through_consumers,
        "peak_tree_rss_bytes": peak, "memory_limit_bytes": linux::memory_limit()?, "rss_sampling_seconds": 0.2,
        "swap_pages": swap, "restored": observed.restored.hits.len(), "download_bytes": observed.restored.bytes,
        "artifact_id": artifact, "semantic_origins_sha256": run.reference.semantic_origins_sha256,
        "source_inputs_sha256": run.reference.source_inputs_sha256, "production_origin": run.reference.production_origin,
        "extracted": observed.extracted, "classified": observed.classified, "compiled_modules": observed.compiled_modules,
        "outputs": hashes, "consumers": codes, "verdicts": verdicts, "input_scope_hash": run.scope.members,
        "pin": run.pin, "compiled_sha256": run.compiler, "image": run.image, "run": run.run,
        "integration": run.integration,
    });
    if let Some(cgroup) = cgroup {
        row["request_cgroup"] = cgroup;
    }
    write_new(&target, &row)?;
    println!(
        "{}",
        json!({"scope": run.scope.size, "round": run.repeat, "scenario": scenario_name,
        "driver": driver, "workers": workers, "seconds": elapsed, "peak_tree_rss_bytes": peak})
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_cache_uses_matching_pins_and_preserves_the_prepared_inputs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paired = tempfile::tempdir()?;
        let area = tempfile::tempdir()?;
        for checkout in [root.path(), paired.path()] {
            fs::write(checkout.join("lake-manifest.json"), b"manifest")?;
            fs::write(checkout.join("lean-toolchain"), b"lean")?;
        }
        fs::create_dir_all(root.path().join(".lake/packages/omegamath"))?;
        fs::create_dir_all(root.path().join(".lake/build/lean-inspector/producer/bin"))?;
        let helper = ".lake/build/lean-inspector/producer/bin/reportWorkspace";
        fs::write(root.path().join(helper), b"prepared")?;
        fs::create_dir(area.path().join("prepared-lake-config"))?;
        fs::write(area.path().join("prepared-lake-config/trace"), b"config")?;
        fs::write(paired.path().join("lean-toolchain"), b"wrong")?;
        assert!(prepare_admission_cache(root.path(), paired.path(), area.path()).is_err());
        assert!(!paired.path().join(".lake").exists());
        fs::write(paired.path().join("lean-toolchain"), b"lean")?;
        prepare_admission_cache(root.path(), paired.path(), area.path())?;
        assert!(paired.path().join(".lake/packages/omegamath").is_dir());
        assert_eq!(fs::read(paired.path().join(helper))?, b"prepared");
        assert_eq!(
            fs::read(
                paired
                    .path()
                    .join("tools/lean-inspector-reg/.lake/config/trace")
            )?,
            b"config"
        );
        fs::write(paired.path().join(helper), b"consumer")?;
        assert_eq!(fs::read(root.path().join(helper))?, b"prepared");
        assert!(prepare_admission_cache(root.path(), paired.path(), area.path()).is_err());
        Ok(())
    }

    #[test]
    fn admission_sees_the_paired_git_files_without_the_request_profile() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let area = tempfile::tempdir()?;
        let root = repo.path();
        let git = |args: &[&str]| -> Result<String> {
            let bytes = super::super::output(Command::new("git").current_dir(root).args(args))?;
            Ok(String::from_utf8(bytes)?.trim().to_owned())
        };
        git(&["init", "-q"])?;
        git(&["config", "user.email", "test@example.invalid"])?;
        git(&["config", "user.name", "Benchmark fixture"])?;
        fs::write(root.join("content"), "before")?;
        git(&["add", "content"])?;
        git(&["commit", "-qm", "parent"])?;
        let parent = git(&["rev-parse", "HEAD"])?;
        fs::write(root.join("content"), "after")?;
        git(&["commit", "-qam", "historical change"])?;
        let snapshot = git(&["rev-parse", "HEAD"])?;
        fs::write(root.join("component"), "same on both sides")?;
        git(&["add", "component"])?;
        let tree = git(&["write-tree"])?;
        fs::write(root.join("content"), "before")?;
        git(&["add", "content"])?;
        let base_tree = git(&["write-tree"])?;
        let base = git(&[
            "commit-tree",
            &base_tree,
            "-p",
            &parent,
            "-m",
            "paired parent",
        ])?;
        let pair = inputs::Pair {
            tree,
            base,
            lock_sha256: None,
        };
        fs::create_dir_all(root.join("Meta/lean-report-slot"))?;
        fs::write(root.join("Meta/lean-report-slot/mise.toml"), "runtime-only")?;
        let checkout = ConsumerCheckout::open(root, area.path(), &snapshot, &pair)?;
        assert_eq!(fs::read(checkout.path().join("content"))?, b"after");
        assert_eq!(
            fs::read(checkout.path().join("component"))?,
            b"same on both sides"
        );
        assert!(
            !checkout
                .path()
                .join("Meta/lean-report-slot/mise.toml")
                .exists()
        );
        let wrong = inputs::Pair {
            base: pair.base,
            tree: base_tree,
            lock_sha256: None,
        };
        assert!(ConsumerCheckout::open(root, area.path(), &snapshot, &wrong).is_err());
        drop(checkout);
        assert_eq!(
            git(&["worktree", "list", "--porcelain"])?
                .lines()
                .filter(|s| s.starts_with("worktree "))
                .count(),
            1
        );
        Ok(())
    }

    #[test]
    fn only_the_bound_tools_lock_runs_the_historical_installer() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let lock = repo.path().join(super::super::LOCK);
        let unexpected = || -> Result<()> { panic!("unexpected installer invocation") };
        let expected = super::super::digest_bytes(b"selected release");
        prepare_consumer_lock(repo.path(), None, unexpected)?;
        assert!(prepare_consumer_lock(repo.path(), Some(&expected), unexpected).is_err());
        fs::create_dir(repo.path().join("Meta"))?;
        fs::write(&lock, b"selected release")?;
        assert!(prepare_consumer_lock(repo.path(), None, unexpected).is_err());
        assert!(prepare_consumer_lock(repo.path(), Some("wrong"), unexpected).is_err());
        let mut installs = 0;
        prepare_consumer_lock(repo.path(), Some(&expected), || {
            installs += 1;
            Ok(())
        })?;
        assert_eq!(installs, 1);
        let failure = prepare_consumer_lock(repo.path(), Some(&expected), || {
            Err("archive unavailable".into())
        });
        assert_eq!(failure.unwrap_err().to_string(), "archive unavailable");
        Ok(())
    }

    #[test]
    fn every_round_has_exactly_one_trial_per_configuration() {
        for repeat in 0..5 {
            let slots: Vec<_> = (0..12)
                .map(|slot| policy::trial_slot(repeat, slot, false).unwrap())
                .collect();
            assert_eq!(slots[0], (repeat % 4, repeat % 3));
            assert_eq!(
                slots
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len(),
                12
            );
        }
        assert_eq!(
            (0..12)
                .filter_map(|slot| policy::trial_slot(0, slot, true))
                .collect::<Vec<_>>(),
            vec![(0, 0), (0, 1), (0, 2)]
        );
        assert_eq!(policy::trial_slot(1, 0, true), None);
        assert_eq!(policy::trial_slot(5, 0, false), None);
    }

    #[test]
    fn both_ordinary_lock_states_require_matching_binder_receipt() {
        assert!(policy::comparison_mode(true, true, false, true));
        assert!(policy::comparison_mode(true, false, true, false));
        assert!(!policy::comparison_mode(true, true, false, false));
        assert!(!policy::comparison_mode(true, false, true, true));
        assert!(!policy::comparison_mode(false, true, false, true));
        assert!(!policy::comparison_mode(true, false, false, false));
    }

    #[test]
    fn checks_physical_logs_and_restoration_for_each_scenario() {
        let area = tempfile::tempdir().unwrap();
        let dir = area.path();
        fs::create_dir(dir.join("logs")).unwrap();
        let reference: inputs::Reference = serde_json::from_value(json!({
            "names": ["D5.One", "D5.Two"], "omitted": ["D5.Two"], "outputs": {},
            "semantic_origins_sha256": "", "source_inputs_sha256": "", "production_origin": {},
        }))
        .unwrap();
        let filenames = ["D5.One", "D5.Two"];
        let set = |name: &str, value: Value| fs::write(dir.join(name), value.to_string()).unwrap();
        set(
            "logs/selected-modules.json",
            json!({"modules": [{"module": "D5.Two"}, {"module": "D5.One"}]}),
        );
        let work = |extracted: &[&str], compiled: usize| {
            json!({
                "selected_modules": 2, "extracted_modules": extracted.len(), "extracted_module_names": extracted,
                "compiled_modules": compiled, "compiled_module_names": [],
            })
        };
        for (scenario, extracted, restored) in [
            (0, &filenames[..0], &filenames[..0]),
            (1, &filenames[..0], &filenames[..]),
            (2, &filenames[1..], &filenames[..1]),
            (3, &filenames[..], &filenames[..0]),
        ] {
            set("logs/work.json", work(extracted, 0));
            set(
                "restored.json",
                json!({"hits": restored, "bytes": if restored.is_empty() { 0 } else { 64 }}),
            );
            let lines = extracted
                .iter()
                .map(|module| json!({"operation": "extract", "module": module}).to_string())
                .collect::<Vec<_>>()
                .join("\n");
            fs::write(dir.join("logs/module-work.jsonl"), &lines).unwrap();
            assert!(observations(dir, &reference, scenario, true, true, 1).is_ok());
            assert!(observations(dir, &reference, scenario, true, false, 1).is_err());
            set("logs/work.json", work(extracted, 1));
            assert!(observations(dir, &reference, scenario, true, true, 1).is_err());
            set("logs/work.json", work(extracted, 0));
            fs::write(
                dir.join("logs/module-work.jsonl"),
                format!(
                    "{lines}\n{}",
                    json!({"operation": "extract", "module": "D5.Two"})
                ),
            )
            .unwrap();
            assert!(observations(dir, &reference, scenario, true, true, 1).is_err());
        }
    }

    #[test]
    fn later_ordinary_current_failure_does_not_produce_verdicts() {
        let evidence = |codes| Consumers {
            codes,
            scribe_sha256: "a".repeat(64),
            current: RawValue::from_string(r#"{"executed":["SL-001"]}"#.into()).unwrap(),
            delta: RawValue::from_string(r#"{"executed":["SL-022"]}"#.into()).unwrap(),
        };
        assert!(verdicts(evidence([0, 0, 3])).is_ok());
        assert!(verdicts(evidence([0, 1, 3])).is_err());
    }
}
