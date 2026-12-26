//! Only the external boundary is simulated. The runner owns the files,
//! decoding, assertions, subtests, cleanup and final exit code.
use super::*;
use crate::subject::{Fields, Platform};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::{
        fs::{PermissionsExt, symlink},
        process::ExitStatusExt,
    },
    path::Path,
    process::{Command, ExitStatus, Output},
};

const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
const ALT: &str = "ffffffffffffffffffffffffffffffffffffffff";
const ELAN: &str = "302cd63c54178885b89e669f33b38f12f4dd7ae7e5cac537b3203e3768d8fb2b";
const REG: &str = "fixture registration\n";

impl Fields for Value {
    fn text(&self, path: &[&str]) -> io::Result<Option<String>> {
        let mut item = self;
        for name in path {
            item = item
                .get(name)
                .ok_or_else(|| io::Error::other(format!("KeyError: '{name}'")))?;
        }
        Ok(item.as_str().map(str::to_owned))
    }

    fn truth(&self, name: &str) -> io::Result<bool> {
        self.get(name)
            .and_then(Value::as_bool)
            .ok_or_else(|| io::Error::other(format!("KeyError: '{name}'")))
    }
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Meta")).unwrap();
    fs::write(
        dir.path().join("Meta/ci-cache-paths.json"),
        "fixture registration\r\n",
    )
    .unwrap();
    dir
}

#[derive(Default)]
struct Double {
    loads: Vec<bool>,
    roots: Vec<PathBuf>,
    events: Vec<String>,
    commands: Vec<(String, BTreeMap<String, String>)>,
    direct: Vec<(Option<Platform>, BTreeMap<String, String>)>,
    alter: Option<fn(&str, &mut Output)>,
    change: Option<fn(usize, &mut Value)>,
    replies: BTreeMap<usize, io::Result<Value>>,
    fail_load: bool,
    fail_command: bool,
    restricted: bool,
}

fn flat(run: &str) -> String {
    let (rev, attempt) = match run {
        "12" => (PIN, "1"),
        "13" => (PIN, "2"),
        "15" => (ALT, "1"),
        _ => (PIN, "1"),
    };
    let elan = if run == "12" { ELAN } else { "different" };
    let project = format!("project-{rev}-{run}-{attempt}");
    format!(
        "LEAN_ACTIONS_CACHE receipt\nos=linux\narch=x64\nproject_key={project}\nproject_restore_key={project}\n\
        save_allowed={}\nelan_key=elan-pinned-linux-x64-{elan}\nrelease_prefix=rel-{rev}-\n\
        dependency_restore_prefix=dep-{rev}-\ndependency_key=dep-{rev}-{run}-{attempt}\ndependency_path=d\n\
        project_restore_prefix=proj-{rev}-\nproject_path=p\n",
        matches!(run, "12" | "15")
    )
}

fn fake_output(code: i32, out: &str) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: out.as_bytes().to_vec(),
        stderr: b"subject diagnostics".to_vec(),
    }
}

impl Double {
    fn observe(&mut self, root: &Path, label: &str) {
        if self.roots.last().is_none_or(|previous| previous != root) {
            assert!(self.roots.iter().all(|r| !r.exists()));
            assert!(root.is_absolute());
            assert_eq!(
                fs::metadata(root).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::read_to_string(root.join("Meta/ci-cache-paths.json")).unwrap(),
                REG
            );
            assert_eq!(
                fs::read_to_string(root.join("Meta/FILEMAP.toml")).unwrap(),
                "files = [{pattern = \"Meta/ci-cache-paths.json\"}]\n"
            );
            assert_eq!(
                fs::read_to_string(root.join("Trureturing.lean")).unwrap(),
                "import D5.A\n"
            );
            self.roots.push(root.to_owned());
        }
        self.events.push(label.to_owned());
    }
}

impl Subject for Double {
    type Keys = Value;
    fn command(&mut self, cmd: &mut Command) -> io::Result<Output> {
        let args: Vec<_> = cmd.get_args().map(Path::new).collect();
        assert_eq!(args.len(), 4);
        assert_eq!(args[2], Path::new("--repository"));
        let repo = cmd.get_current_dir().unwrap();
        let root = args[3];
        let worktree = repo.join("tools/scripts/worktree");
        let vars: BTreeMap<_, _> = cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_str().unwrap().to_owned(),
                    v.unwrap().to_str().unwrap().to_owned(),
                )
            })
            .collect();
        let manifest: Value = serde_json::from_slice(&fs::read(root.join("lake-manifest.json"))?)?;
        let packages = manifest["packages"].as_array().unwrap();
        let (label, mut result) = if cmd.get_program() == "python3" {
            assert_eq!(args[0], worktree.join("lean_actions.py"));
            assert_eq!(args[1], Path::new("keys"));
            assert_eq!(vars["GH_TOKEN"], "");
            assert_eq!(vars["GITHUB_REF_PROTECTED"], "true");
            assert_eq!(vars["STRATALINT_CACHE_WRITES"], "true");
            assert_eq!(vars["GITHUB_SHA"], "a".repeat(40));
            assert_eq!(vars["CANDIDATE_SHA"], vars["GITHUB_SHA"]);
            let run = &vars["GITHUB_RUN_ID"];
            assert_eq!(packages[0]["rev"], if run == "15" { ALT } else { PIN });
            assert_eq!(packages.len(), if run == "12" { 1 } else { 2 });
            if run == "12" {
                assert_eq!(
                    fs::read_to_string(root.join("lean-toolchain"))?,
                    "leanprover/lean4:v4.33.0\n"
                );
            } else {
                assert_eq!(packages[1], json!({"name":"other","rev":ALT}));
                assert_eq!(packages[0]["inputRev"], "another-tag");
                assert_eq!(
                    fs::read_to_string(root.join("lean-toolchain"))?,
                    "changed\n"
                );
                assert_eq!(fs::read_to_string(root.join("D5/A.lean"))?, "def a := 2\n");
                assert_eq!(
                    fs::read_to_string(root.join("lakefile.toml"))?,
                    "[leanOptions]\nmaxRecDepth = 2000\n"
                );
            }
            (run.clone(), fake_output(0, &flat(run)))
        } else {
            assert_eq!(cmd.get_program(), "bash");
            assert_eq!(args[0], worktree.join("lean-cache-input.sh"));
            assert_eq!(args[1], Path::new("partition"));
            assert!(vars.is_empty());
            let label = match packages.len() {
                0 => "absent",
                2 => {
                    assert_eq!(packages[0], packages[1]);
                    "duplicate"
                }
                _ if packages[0].get("rev").is_none() => "unresolved",
                _ if packages[0]["rev"] == "v4.33.0" => "tag",
                _ if packages[0]["rev"] == ALT => "upgraded",
                _ if manifest.get("version").is_some() => "metadata",
                _ => "initial",
            };
            let answer = match label {
                "initial" => fake_output(0, &format!("\t{PIN}\r\n")),
                "upgraded" | "metadata" => {
                    assert_eq!(manifest["version"], "metadata");
                    assert_eq!(packages[0]["inputRev"], "another-tag");
                    assert_eq!(
                        fs::read_to_string(root.join("lean-toolchain"))?,
                        "different spelling\n"
                    );
                    assert_eq!(fs::read_to_string(root.join("D5/A.lean"))?, "def a := 2\n");
                    assert_eq!(
                        fs::read_to_string(root.join("lakefile.toml"))?,
                        "keywords = [\"different\"]\n"
                    );
                    fake_output(0, if label == "metadata" { PIN } else { ALT })
                }
                _ => fake_output(2, ""),
            };
            (label.to_owned(), answer)
        };
        self.observe(root, &label);
        self.commands.push((label.clone(), vars));
        if self.fail_command {
            return Err(io::Error::other("launch failed"));
        }
        if self.restricted && label == "12" {
            let sub = root.join("child");
            fs::create_dir(&sub)?;
            fs::write(sub.join("inside"), "orphan")?;
            symlink(repo.join("Meta"), sub.join("outside"))?;
            fs::set_permissions(sub, fs::Permissions::from_mode(0o555))?;
        }
        if let Some(change) = self.alter {
            change(&label, &mut result);
        }
        Ok(result)
    }

    fn load(&mut self, repo: &Path, platform: bool) -> io::Result<()> {
        assert!(repo.is_absolute());
        self.loads.push(platform);
        if self.fail_load {
            return Err(io::Error::other("cannot import module"));
        }
        Ok(())
    }

    fn keys(
        &mut self,
        root: &Path,
        env: &[(&str, &str)],
        platform: Option<Platform>,
    ) -> io::Result<Value> {
        let vars: BTreeMap<_, _> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert_eq!(vars.len(), env.len());
        let mut reply = if let Some(pair) = platform {
            assert_eq!(self.loads.last(), Some(&true));
            assert_eq!(vars["GITHUB_RUN_ID"], "12");
            assert_eq!(vars["GITHUB_RUN_ATTEMPT"], "1");
            let name = match pair {
                ("Linux", "x86_64") => "linux-x64",
                ("Linux", "aarch64") => "linux-arm64",
                ("Darwin", "arm64") => "darwin-arm64",
                _ => panic!("unexpected platform"),
            };
            self.observe(root, name);
            let layer = |s: &str| json!({"restore_prefix":format!("lean-{s}-{PIN}-{name}-"), "key":format!("lean-{s}-{PIN}-{name}-12-1")});
            json!({"partition":format!("{PIN}/{name}"), "release_prefix":format!("lean-cache-v2-{PIN}-{name}-"),"dependency":layer("dependency-v4"),"project":layer("project-push")})
        } else {
            assert_eq!(self.loads.last(), Some(&false));
            self.observe(root, "manual");
            assert_eq!(vars["GITHUB_RUN_ID"], "17");
            assert_eq!(vars["GITHUB_RUN_ATTEMPT"], "2");
            assert_eq!(vars["GITHUB_EVENT_NAME"], "workflow_dispatch");
            assert_eq!(vars["GITHUB_REF"], "refs/heads/dev");
            assert_eq!(vars["GITHUB_SHA"], "b".repeat(40));
            for key in [
                "STRATALINT_CACHE_WRITES",
                "STRATALINT_CHECK_SUCCEEDED",
                "STRATALINT_REPORT_SUCCEEDED",
            ] {
                assert_eq!(vars[key], "true");
            }
            let allowed = vars["STRATALINT_CACHE_SOURCE_REF"] == "refs/heads/dev"
                && vars["STRATALINT_CACHE_SOURCE_VALIDATED"] == "true"
                && vars["STRATALINT_CACHE_SOURCE_COMMIT"] == "a".repeat(40)
                && vars["STRATALINT_CACHE_CHECKED_OUT_SHA"] == "a".repeat(40);
            json!({"save_allowed":allowed,"project_save_allowed":allowed})
        };
        self.direct.push((platform, vars));
        if let Some(change) = self.change {
            change(self.direct.len(), &mut reply);
        }
        self.replies.remove(&self.direct.len()).unwrap_or(Ok(reply))
    }
}

fn invoke(repo: &Path, subject: &mut Double, log: &mut impl Write) -> u8 {
    run(
        [
            "partition".into(),
            "--repository".into(),
            repo.as_os_str().into(),
        ],
        subject,
        log,
    )
}

fn execute(subject: &mut Double, expected: u8) -> String {
    let dir = repo();
    let mut log = Vec::new();
    let code = invoke(dir.path(), subject, &mut log);
    let text = String::from_utf8(log).unwrap();
    assert_eq!(code, expected, "{text}");
    assert!(subject.roots.iter().all(|p| !p.exists()));
    assert_eq!(
        fs::read(dir.path().join("Meta/ci-cache-paths.json")).unwrap(),
        b"fixture registration\r\n"
    );
    text
}

#[test]
fn five_method_order_and_all_external_observations() {
    let mut mock = Double::default();
    let output = execute(&mut mock, 0);
    assert_eq!(mock.loads, [true, false]);
    assert_eq!(mock.roots.len(), 5);
    assert_eq!(
        mock.events,
        [
            "12",
            "13",
            "14",
            "16",
            "17",
            "18",
            "15",
            "linux-x64",
            "linux-arm64",
            "darwin-arm64",
            "manual",
            "manual",
            "manual",
            "manual",
            "manual",
            "manual",
            "manual",
            "absent",
            "unresolved",
            "tag",
            "duplicate",
            "initial",
            "metadata",
            "upgraded"
        ]
    );
    let observed: Vec<_> = output
        .lines()
        .take(5)
        .map(|line| line.split(' ').next().unwrap())
        .collect();
    assert_eq!(
        observed,
        [
            "test_actions_snapshots_share_partition_and_only_protected_pushes_write",
            "test_binary_platform_isolates_all_seed_layers",
            "test_manual_producer_requires_a_validated_protected_source_pin",
            "test_missing_duplicate_and_unresolved_mathlib_are_invalid",
            "test_partition_uses_exactly_resolved_mathlib"
        ]
    );
    assert_eq!(output.matches(" ... ok\n").count(), 5);
    assert!(output.ends_with("OK\n"));
}

#[test]
fn snapshot_events_use_the_original_run_and_ref_order() {
    let mut mock = Double::default();
    execute(&mut mock, 0);
    let events = mock
        .commands
        .iter()
        .take(7)
        .map(|(run, e)| {
            (
                run.as_str(),
                e["GITHUB_RUN_ATTEMPT"].as_str(),
                e["GITHUB_EVENT_NAME"].as_str(),
                e["GITHUB_REF"].as_str(),
                e["STRATALINT_CHECK_SUCCEEDED"].as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        events,
        [
            ("12", "1", "push", "refs/heads/dev", "true"),
            ("13", "2", "pull_request", "refs/pull/42/merge", "true"),
            ("14", "1", "push", "refs/heads/dev", "false"),
            ("16", "1", "pull_request", "refs/pull/42/head", "true"),
            ("17", "1", "pull_request", "refs/pull/0/merge", "true"),
            ("18", "1", "pull_request", "refs/heads/dev", "true"),
            ("15", "1", "push", "refs/heads/dev", "true")
        ]
    );
}

#[test]
fn manual_source_pin_changes_one_input_per_defect() {
    let mut mock = Double::default();
    execute(&mut mock, 0);
    let valid = &mock.direct[3].1;
    for ((_, bad), (key, value)) in mock.direct[4..].iter().zip([
        ("STRATALINT_CACHE_SOURCE_VALIDATED", "false"),
        ("STRATALINT_CACHE_SOURCE_REF", "refs/heads/integration-seed"),
        ("STRATALINT_CACHE_SOURCE_REF", "refs/heads/topic"),
        (
            "STRATALINT_CACHE_SOURCE_COMMIT",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        ),
        (
            "STRATALINT_CACHE_CHECKED_OUT_SHA",
            "cccccccccccccccccccccccccccccccccccccccc",
        ),
        (
            "STRATALINT_CACHE_SOURCE_COMMIT",
            "0000000000000000000000000000000000000000",
        ),
    ]) {
        let mut expected = valid.clone();
        expected.insert(key.to_owned(), value.to_owned());
        assert_eq!(bad, &expected);
    }
}

fn changed(alter: fn(&str, &mut Output)) -> String {
    let mut mock = Double {
        alter: Some(alter),
        ..Default::default()
    };
    let log = execute(&mut mock, 1);
    assert_eq!(mock.roots.len(), 5);
    assert!(log.contains("Ran 5 tests"));
    log
}

fn replace(output: &mut Output, from: &str, to: &str) {
    let text = std::str::from_utf8(&output.stdout).unwrap();
    assert!(text.contains(from));
    output.stdout = text.replace(from, to).into_bytes();
}

#[test]
fn every_invalid_manifest_needs_both_status_two_and_no_stdout() {
    let log = changed(|name, result| {
        if name == "tag" {
            result.stdout = vec![b'\n'];
        }
    });
    assert!(log.ends_with("FAILED (failures=1)\n"));
    let log = changed(|name, result| {
        if name == "duplicate" {
            result.status = ExitStatus::from_raw(0);
        }
    });
    assert!(log.contains("expected status 2"));
    assert!(log.ends_with("FAILED (failures=1)\n"));
}

#[test]
fn metadata_changes_must_preserve_the_pin_and_upgrading_must_change_it() {
    let first = changed(|name, out| {
        if name == "metadata" {
            out.stdout = ALT.as_bytes().to_vec();
        }
    });
    assert!(first.contains("unexpected partition"));
    let last = changed(|name, out| {
        if name == "upgraded" {
            out.stdout = PIN.as_bytes().to_vec();
        }
    });
    assert!(last.contains("unexpected partition"));
}

#[test]
fn failed_key_command_takes_precedence_over_malformed_rows() {
    let log = changed(|name, out| {
        if name == "12" {
            *out = fake_output(8, "malformed");
        }
    });
    assert!(log.contains("0 != 8: subject diagnostics"));
    assert!(!log.contains("ValueError"));
}

#[test]
fn illegal_text_is_an_error_before_a_status_check() {
    let log = changed(|name, out| {
        if name == "absent" {
            out.stderr = vec![0xff];
            out.status = ExitStatus::from_raw(0);
        }
    });
    assert!(log.contains("UnicodeDecodeError"));
    assert!(log.ends_with("FAILED (errors=1)\n"));
}

#[test]
fn missing_and_malformed_fields_are_errors() {
    let log = changed(|name, out| {
        if name == "14" {
            replace(out, "project_path=p\n", "");
        }
    });
    assert!(log.contains("KeyError: 'project_path'"));
    let log = changed(|name, out| {
        if name == "13" {
            out.stdout.extend(b"\n");
        }
    });
    assert!(log.contains("ValueError"));
    let log = changed(|name, out| {
        if name == "15" {
            replace(out, "dependency_key=", "other_key=");
        }
    });
    assert!(log.contains("KeyError: 'dependency_key'"));
}

#[test]
fn duplicate_fields_use_last_value_and_only_the_receipt_prefix_is_skipped() {
    let mut mock = Double {
        alter: Some(|name, out| {
            if name == "12" {
                out.stdout.extend(b"save_allowed=false\r\nsave_allowed=true\nignored=1=2\nLEAN_ACTIONS_CACHE text\n");
            }
        }),
        ..Default::default()
    };
    execute(&mut mock, 0);
    let log = changed(|name, out| {
        if name == "12" {
            out.stdout.extend(b"LEAN_ACTIONS_CACHE\n");
        }
    });
    assert!(log.contains("ValueError"));
}

#[test]
fn report_keys_restore_keys_and_elan_identity_are_distinct_checks() {
    let log = changed(|name, out| {
        if name == "18" {
            out.stdout.extend(b"report_key=legacy\n");
        }
    });
    assert!(log.contains("unexpected field report_key"));
    let log = changed(|name, out| {
        if name == "12" {
            out.stdout.extend(b"elan_restore_suffix=wildcard\n");
        }
    });
    assert!(log.contains("unexpected field elan_restore"));
    let log = changed(|name, out| {
        if name == "12" {
            replace(out, ELAN, "wrong");
        }
    });
    assert!(log.contains("incorrect pinned Elan key"));
    let log = changed(|name, out| {
        if name == "13" {
            out.stdout
                .extend(b"project_restore_key=wrong\nreport_extra=1\n");
        }
    });
    assert!(log.contains("project restore key mismatch") && !log.contains("report_extra"));
}

#[test]
fn layer_revision_suffix_and_upgrade_are_checked() {
    let log = changed(|name, out| {
        if name == "13" {
            replace(
                out,
                "dependency_restore_prefix=dep-",
                "dependency_restore_prefix=wrong-",
            );
        }
    });
    assert!(log.contains("unexpected dependency restore prefix"));
    let log = changed(|name, out| {
        if name == "13" {
            replace(out, "-13-2", "-13-3");
        }
    });
    assert!(log.contains("unexpected dependency run keys"));
    let log = changed(|name, out| {
        if name == "15" {
            replace(out, ALT, PIN);
        }
    });
    assert!(log.contains("release prefix did not change"));
    let log = changed(|name, out| {
        if name == "15" {
            replace(out, &format!("proj-{ALT}"), &format!("proj-{PIN}"));
        }
    });
    assert!(log.contains("project prefix did not change"));
}

#[test]
fn unexpected_write_permission_stops_only_the_snapshot_method() {
    let mut mock = Double {
        alter: Some(|name, out| {
            if name == "16" {
                out.stdout.extend(b"save_allowed=true\n");
            }
        }),
        ..Default::default()
    };
    let log = execute(&mut mock, 1);
    assert!(log.contains("unexpected save_allowed for run 16"));
    assert_eq!(mock.events[4], "linux-x64");
    assert_eq!(mock.events.last().unwrap(), "upgraded");
}

#[test]
fn snapshot_negative_controls_preserve_original_assertion_strength() {
    let mut mock = Double {
        alter: Some(|name, out| match name {
            "15" => out.stdout.extend(b"save_allowed=false\n"),
            "13" => out
                .stdout
                .extend(b"save_allowed=TRUE\nelan_restore=unused\n"),
            "16" => out
                .stdout
                .extend(b"project_path=anything\ndependency_path=\n"),
            _ => {}
        }),
        ..Default::default()
    };
    execute(&mut mock, 0);
}

#[test]
fn mixed_platform_subtests_continue_in_order_and_errors_print_first() {
    let mut mock = Double {
        change: Some(|i, row| match i {
            1 => *row = json!({"partition":0}),
            2 => *row = json!({}),
            3 => row["project"]["key"] = json!("wrong"),
            _ => {}
        }),
        ..Default::default()
    };
    let log = execute(&mut mock, 1);
    assert_eq!(mock.direct.len(), 10);
    assert!(log.contains("(platform='linux-x64') ... FAIL"));
    assert!(log.contains("(platform='linux-arm64') ... ERROR"));
    assert!(log.contains("(platform='darwin-arm64') ... FAIL"));
    assert!(log.find("ERROR:").unwrap() < log.find("FAIL:").unwrap());
    assert!(log.ends_with("FAILED (failures=2, errors=1)\n"));
}

#[test]
fn valid_pin_failure_short_circuits_defects_but_not_next_method() {
    let mut mock = Double {
        change: Some(|i, row| {
            if i == 4 {
                *row = json!({"save_allowed":false});
            }
        }),
        ..Default::default()
    };
    let log = execute(&mut mock, 1);
    assert_eq!(mock.direct.len(), 4);
    assert!(log.contains("unexpected save_allowed: false"));
    assert_eq!(mock.commands.len(), 14);
    assert!(log.ends_with("FAILED (failures=1)\n"));
}

fn assert_manual_stop(mock: &Double, calls: usize) {
    assert_eq!(mock.direct.len(), 3 + calls);
    assert_eq!(mock.events.iter().filter(|s| *s == "manual").count(), calls);
    assert_eq!(mock.commands.len(), 14);
    assert_eq!(mock.events.last().unwrap(), "upgraded");
}

#[test]
fn each_defect_stops_the_method_at_the_first_grant_or_missing_permission() {
    for defect in 1..=6 {
        for name in ["save_allowed", "project_save_allowed"] {
            for missing in [false, true] {
                let mut mock = Double::default();
                let mut row = json!({});
                if name == "project_save_allowed" {
                    row["save_allowed"] = json!(false);
                }
                if !missing {
                    row[name] = json!(true);
                }
                mock.replies.insert(4 + defect, Ok(row));
                let log = execute(&mut mock, 1);
                assert_manual_stop(&mock, 1 + defect);
                assert!(!log.contains("(defect="), "{log}");
                if missing {
                    assert!(log.contains(&format!("KeyError: '{name}'")));
                    assert!(log.ends_with("FAILED (errors=1)\n"));
                } else {
                    assert!(log.contains(&format!("unexpected {name}: true")));
                    assert!(log.ends_with("FAILED (failures=1)\n"));
                }
            }
        }
    }
}

#[test]
fn load_and_launch_failures_are_errors_with_independent_cleanup() {
    let mut mock = Double {
        fail_load: true,
        fail_command: true,
        ..Default::default()
    };
    let log = execute(&mut mock, 1);
    assert_eq!(mock.loads, [true, false]);
    assert_eq!(mock.commands.len(), 3);
    assert!(mock.direct.is_empty());
    assert!(log.ends_with("FAILED (errors=5)\n"));
}

#[test]
fn missing_registration_prevents_dispatch_and_can_recover() {
    let dir = repo();
    let path = dir.path().join("Meta/ci-cache-paths.json");
    let mut mock = Double::default();
    for broken in [false, true] {
        if broken {
            fs::write(&path, [0xff]).unwrap();
        } else {
            fs::remove_file(&path).unwrap();
        }
        let mut text = Vec::new();
        assert_eq!(invoke(dir.path(), &mut mock, &mut text), 1);
        assert!(
            String::from_utf8(text)
                .unwrap()
                .ends_with("FAILED (errors=5)\n")
        );
        assert!(mock.commands.is_empty() && mock.loads.is_empty());
    }
    fs::write(path, REG).unwrap();
    assert_eq!(invoke(dir.path(), &mut mock, &mut Vec::new()), 0);
}

#[test]
fn readonly_cleanup_does_not_follow_external_links() {
    execute(
        &mut Double {
            restricted: true,
            ..Default::default()
        },
        0,
    );
}

#[test]
fn invalid_options_do_not_start_the_fixture() {
    for args in [
        vec!["partition", "--case", "other", "--repository", "."],
        vec!["partition", "--repository", "--case", "--repository", "."],
        vec!["partition", "--repository", "-h=x y", "--repository", "."],
        vec!["partition", "--fixture", "x", "--repository", "."],
        vec!["partition", "--repository", ".", "extra"],
        vec!["pr", "--repository", "."],
    ] {
        let mut mock = Double::default();
        let mut result = Vec::new();
        assert_eq!(
            run(args.into_iter().map(Into::into), &mut mock, &mut result),
            2
        );
        assert!(mock.events.is_empty() && mock.loads.is_empty());
        assert!(String::from_utf8(result).unwrap().contains(": error:"));
    }
}

struct Pipe(usize);
impl Write for Pipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0 == 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.0 == 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.0 -= 1;
        Ok(())
    }
}

#[test]
fn broken_report_prevents_dispatch_and_still_releases_the_active_root() {
    let repo = repo();
    for limit in [0, 1, 3, 10] {
        let mut mock = Double::default();
        assert_eq!(invoke(repo.path(), &mut mock, &mut Pipe(limit)), 120);
        assert_eq!(
            mock.events.len(),
            match limit {
                0 => 0,
                1 => 7,
                3 => 10,
                _ => 24,
            }
        );
        assert!(mock.roots.iter().all(|p| !p.exists()));
    }
}

#[test]
fn only_literal_true_on_a_successful_push_enables_a_snapshot_write() {
    let failure = changed(|name, out| {
        if name == "12" {
            out.stdout.extend(b"save_allowed=True\n");
        }
    });
    assert!(failure.contains("protected push must permit saving"));
    let failure = changed(|name, out| {
        if name == "14" {
            out.stdout.extend(b"save_allowed=true\n");
        }
    });
    assert!(failure.contains("unexpected save_allowed for run 14"));
}

#[test]
fn all_six_platform_fields_are_asserted_for_each_target() {
    for change in [
        (|_: usize, v: &mut Value| v["partition"] = json!("wrong")) as fn(usize, &mut Value),
        |_, v| v["release_prefix"] = json!("wrong"),
        |_, v| v["dependency"]["key"] = json!("wrong"),
        |_, v| v["dependency"]["restore_prefix"] = json!("wrong"),
        |_, v| v["project"]["key"] = json!("wrong"),
        |_, v| v["project"]["restore_prefix"] = json!("wrong"),
    ] {
        let mut mock = Double {
            change: Some(change),
            ..Default::default()
        };
        let log = execute(&mut mock, 1);
        assert!(log.ends_with("FAILED (failures=3)\n"), "{log}");
    }
}

#[test]
fn manual_assertion_prevents_a_later_field_error() {
    let mut mock = Double::default();
    mock.replies.insert(5, Ok(json!({"save_allowed":true})));
    mock.replies.insert(7, Ok(json!({"save_allowed":false})));
    let log = execute(&mut mock, 1);
    assert_manual_stop(&mock, 2);
    assert!(mock.replies.contains_key(&7));
    assert!(!log.contains("KeyError"));
    assert!(log.ends_with("FAILED (failures=1)\n"));
}

#[test]
fn manual_initial_call_error_stops_before_defects() {
    let mut mock = Double::default();
    mock.replies
        .insert(4, Err(io::Error::other("initial call")));
    let log = execute(&mut mock, 1);
    assert_manual_stop(&mock, 1);
    assert!(log.contains("initial call"));
    assert!(!log.contains("(defect="));
    assert!(log.ends_with("FAILED (errors=1)\n"));
}

#[test]
fn first_defect_call_error_leaves_the_valid_grant_for_the_method_assertion() {
    let mut mock = Double::default();
    mock.replies
        .insert(5, Err(io::Error::other("first defect")));
    let log = execute(&mut mock, 1);
    assert_manual_stop(&mock, 2);
    assert!(log.contains("(defect={'STRATALINT_CACHE_SOURCE_VALIDATED': 'false'}) ... ERROR"));
    assert!(log.contains("first defect"));
    assert!(log.contains("unexpected save_allowed: true"));
    assert!(
        log.lines()
            .any(|line| line.starts_with("FAIL: test_manual_") && !line.contains("defect="))
    );
    assert!(log.ends_with("FAILED (failures=1, errors=1)\n"));
}

#[test]
fn later_defect_call_errors_reuse_the_last_denial_and_continue() {
    let mut mock = Double::default();
    for i in [6, 7, 9] {
        mock.replies
            .insert(i, Err(io::Error::other("later defect")));
    }
    let log = execute(&mut mock, 1);
    assert_manual_stop(&mock, 7);
    assert!(mock.replies.is_empty());
    assert_eq!(log.matches(") ... ERROR\n").count(), 3);
    assert!(log.ends_with("FAILED (errors=3)\n"));
}
