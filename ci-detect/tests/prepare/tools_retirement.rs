use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, exit};

const REPO: &str = "the-omega-institute/trureturing";
const TOOLS: &str = "the-omega-institute/trureturing-tools";
const PIN: &str = "Meta/tools-release.json";
const FILEMAP: &str = "Meta/FILEMAP.toml";
const ASSET_DIGEST: &str = "9f875e4dc5273a854675d540369971c5d0e575d84ce2e38a73e1766e3b021cf0";
const SOURCE: &str = "84c2f44e1e4ccfe191e5107e27c0ee3364770ada";
const PREVIEW: &str = "v0.1.1-pr.215.345.g84c2f44e1e4c";
const STABLE: &str = "v0.2.0";
const BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SAME_TREE_BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const MAP_BEFORE: &str = "cccccccccccccccccccccccccccccccccccccccc";
const MAP_AFTER: &str = "dddddddddddddddddddddddddddddddddddddddd";
const LOCK: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const WRONG_TREE: &str = "ffffffffffffffffffffffffffffffffffffffff";
const WORKFLOW: &str = ".github/workflows/ci-current.yml";
const PROTECTED_RECEIPTS: &str =
    "Verify the selected jobs' receipts on a protected integration push";
const CREATED: &str = "2026-12-07T10:00:00Z";
const JOB_END: &str = "2026-12-07T11:30:00Z";
const MERGED: &str = "2026-12-07T12:00:00Z";
const FIRST_PUSH: &str = "2026-12-07T12:01:00Z";
const LATER_PUSH: &str = "2026-12-07T12:04:00Z";

struct Replay {
    head: &'static str,
    tested: &'static str,
    landing: &'static str,
    base_tree: &'static str,
    result_tree: &'static str,
    tested_base_tree: &'static str,
    tested_result_tree: &'static str,
    attempt: u64,
}

// Object IDs and attempt numbers from the two completed production required jobs.
const MATCHING: Replay = Replay {
    head: "4a0869e770706ebf53e76bdd1ddcfd8a6fa2cefb",
    tested: "2691aa2e6bbffe307f9af85e692621a540a65bab",
    landing: "e3b3bd468b5dd15d475efddf2606d867d6dcaad8",
    base_tree: "c79225f963871bc6fa124b6f93cbfbbc2b46d014",
    result_tree: "160c8312b813cb758fe75f7c09b69553c9a15ecb",
    tested_base_tree: "c79225f963871bc6fa124b6f93cbfbbc2b46d014",
    tested_result_tree: "160c8312b813cb758fe75f7c09b69553c9a15ecb",
    attempt: 1,
};

const DIFFERENT: Replay = Replay {
    head: "e8eb013a843a17911475fa4cf6aa070569a1a619",
    tested: "56ecb329accc6236a29f6208a9e11bffad59424f",
    landing: "f3eabf08932d7c304ae864c3565aa1d7a881092a",
    base_tree: "3d52f2133149ccd1be6af6fc87cb63884d1b972d",
    result_tree: "06ebe4498f7e2592832db48318a65ddc39c7e418",
    tested_base_tree: "4b9ca20594e1c162d7244a6b2888c4d5323d548c",
    tested_result_tree: "c3c6c43b79086859aa1845d4c3c3e4a07d0b3409",
    attempt: 2,
};

fn git_key(args: &[&str]) -> String {
    format!("git {}", args.join(" "))
}

fn gh_key(repo: &str, path: &str, flags: &[&str]) -> String {
    let mut args = vec!["api", "--hostname", "github.com"];
    args.extend_from_slice(flags);
    args.push(path);
    format!(
        "gh {} repos/{repo}/{}",
        args[..args.len() - 1].join(" "),
        args[args.len() - 1]
    )
}

const SLURP: &[&str] = &["--paginate", "--slurp"];
const RAW_LOG: &[&str] = &["--allow-escape-sequences"];
const RAW_BLOB: &[&str] = &[
    "--allow-escape-sequences",
    "-H",
    "Accept: application/vnd.github.raw+json",
];

fn branch_pulls_key(branch: &str) -> String {
    gh_key(
        REPO,
        "pulls",
        &[
            "--paginate",
            "--slurp",
            "-X",
            "GET",
            "-f",
            "state=all",
            "-f",
            &format!("head=the-omega-institute:{branch}"),
            "-f",
            "per_page=100",
        ],
    )
}

pub fn mock() -> ! {
    let mut args = env::args();
    let program = args.next().unwrap();
    let name = Path::new(&program).file_name().unwrap().to_str().unwrap();
    let key = format!("{name} {}", args.collect::<Vec<_>>().join(" "));
    let fixtures: BTreeMap<String, Value> =
        serde_json::from_slice(&fs::read("retirement-responses.json").unwrap()).unwrap();
    let response = fixtures
        .get(&key)
        .unwrap_or_else(|| panic!("unexpected command {key}"));
    if name == "git" {
        assert_eq!(env::var("GIT_NO_LAZY_FETCH").as_deref(), Ok("1"));
    }
    if let Some(expected) = response.get("stdin") {
        let mut sent = String::new();
        io::stdin().read_to_string(&mut sent).unwrap();
        assert_eq!(&sent, expected.as_str().unwrap(), "{key}");
    }
    if let Some(error) = response.get("error") {
        eprintln!("{}", error.as_str().unwrap());
        exit(42);
    }
    if key == "git hash-object --stdin" && response["stdout"] == "" {
        let mut sent = String::new();
        io::stdin().read_to_string(&mut sent).unwrap();
        for oid in [MAP_BEFORE, MAP_AFTER, LOCK] {
            if fixtures[&gh_key(REPO, &format!("git/blobs/{oid}"), RAW_BLOB)]["stdout"] == sent {
                println!("{oid}");
                exit(0);
            }
        }
        panic!("unexpected bytes sent to hash-object");
    }
    let value = &response["stdout"];
    let stdout = match value.as_str() {
        Some(raw) => raw.to_owned(),
        None => value.to_string(),
    };
    io::stdout().write_all(stdout.as_bytes()).unwrap();
    exit(0);
}

#[derive(Clone)]
struct Fixture {
    responses: BTreeMap<String, Value>,
    compare: String,
    raw_diff: String,
    base_commit: String,
    landing: String,
    tested: String,
    push_list: String,
    pr_list: String,
    pr_attempt: String,
    pull: String,
    branch_pulls: String,
    pr_job: String,
    log: String,
}

fn commit(sha: &str, tree: &str, parents: &[&str]) -> Value {
    let parents: Vec<_> = parents.iter().map(|sha| json!({"sha": sha})).collect();
    json!({"sha":sha,"tree":{"sha":tree},"parents":parents})
}

fn git_object(kind: &str, sha: &str) -> Value {
    json!({"object":{"type":kind,"sha":sha}})
}

fn run(id: u64, branch: &str, sha: &str, event: &str, timestamp: &str, attempt: u64) -> Value {
    json!({"id":id,"path":format!("{WORKFLOW}@refs/heads/dev"),"event":event,
        "head_branch":branch,"head_sha":sha,"head_repository":{"full_name":REPO},
        "created_at":timestamp,"pull_requests":[],"run_attempt":attempt,
        "status":"completed","conclusion":"success"})
}

fn job(id: u64, name: &str) -> Value {
    json!({"id":id,"name":name,"status":"completed","conclusion":"success","completed_at":JOB_END})
}

fn protected_receipt() -> Value {
    json!({"name":PROTECTED_RECEIPTS,"status":"completed","conclusion":"success"})
}

fn checkout(sha: &str) -> String {
    format!(
        "\x1b[36mcheckout\x1b[0m\r\n{CREATED} [command]/usr/bin/git checkout --progress --force {sha}\r\n"
    )
}

impl Fixture {
    fn with_replay(replay: &Replay) -> Self {
        let Replay {
            head,
            tested,
            landing,
            base_tree,
            result_tree,
            attempt,
            tested_base_tree,
            tested_result_tree,
        } = *replay;
        let branch = "integration-hosted-plan/batch+proof";
        let encoded_branch = "integration-hosted-plan%2Fbatch%2Bproof";
        let feature = "delivery/tools/retirement+review";
        let ordinary_feature = "delivery/ordinary";
        let compare = gh_key(
            REPO,
            &format!("compare/{BASE}...{head}?per_page=100"),
            SLURP,
        );
        let raw_diff = git_key(&[
            "diff-tree",
            "--no-commit-id",
            "--no-renames",
            "--raw",
            "--no-abbrev",
            "--ignore-submodules=none",
            "-r",
            "-z",
            base_tree,
            result_tree,
        ]);
        let base_commit = gh_key(REPO, &format!("git/commits/{SAME_TREE_BASE}"), &[]);
        let landing_key = gh_key(REPO, &format!("git/commits/{landing}"), &[]);
        let tested_key = gh_key(REPO, &format!("git/commits/{tested}"), &[]);
        let push_list = gh_key(
            REPO,
            &format!(
                "actions/workflows/ci-current.yml/runs?event=push&head_sha={landing}&per_page=100&branch={encoded_branch}"
            ),
            SLURP,
        );
        let pr_list = gh_key(
            REPO,
            &format!(
                "actions/workflows/ci-current.yml/runs?event=pull_request&head_sha={head}&per_page=100"
            ),
            SLURP,
        );
        let pr_attempt = gh_key(REPO, &format!("actions/runs/701/attempts/{attempt}"), &[]);
        let pull_key = gh_key(REPO, &format!("commits/{head}/pulls?per_page=100"), SLURP);
        let branch_pulls = branch_pulls_key(feature);
        let pr_job = gh_key(
            REPO,
            &format!("actions/runs/701/attempts/{attempt}/jobs?per_page=100"),
            SLURP,
        );
        let log = gh_key(REPO, "actions/jobs/146613654847/logs", RAW_LOG);
        let push = run(700, branch, landing, "push", FIRST_PUSH, 1);
        let mut push_job = job(601, "required");
        push_job["steps"] = json!([protected_receipt()]);
        let mut rerun = push.clone();
        rerun["run_attempt"] = json!(2);
        rerun["conclusion"] = json!("failure");
        let pr = run(701, feature, head, "pull_request", CREATED, attempt);
        let mut tested_attempt = pr.clone();
        if attempt == 2 {
            // GitHub reports the retry's creation time on the attempt endpoint.
            tested_attempt["created_at"] = json!("2026-12-07T11:00:03Z");
        }
        let alternative = run(702, ordinary_feature, head, "pull_request", CREATED, 1);
        let pull = json!([[{
            "number": 123, "created_at": CREATED, "closed_at": MERGED,
            "merged_at": MERGED, "merge_commit_sha": landing,
            "head": {"sha":head, "ref":feature, "repo":{"full_name":REPO}},
            "base": {"sha":BASE, "ref":branch, "repo":{"full_name":REPO}}
        }]]);
        let blob_before =
            "entries = [\r\n  { pattern = \"Meta/tools-release.json\", kind = \"data\" },\r\n]\r\n";
        let blob_after = "entries = [\r\n]\r\n";
        let raw_diff_bytes = format!(
            ":100644 100644 {MAP_BEFORE} {MAP_AFTER} M\0{FILEMAP}\0:100644 000000 {LOCK} {} D\0{PIN}\0",
            "0".repeat(40)
        );
        let pins = json!({"version": PREVIEW,"sha256": ASSET_DIGEST,"source_sha":SOURCE,"previous_pin":BASE});
        let responses = BTreeMap::from([
            (
                git_key(&["cat-file", "commit", "HEAD"]),
                json!({"stdout": format!(
                "tree {result_tree}\nparent {BASE}\nparent {head}\nauthor Person\n\nmerge message\n")}),
            ),
            (
                git_key(&["rev-parse", "--verify", &format!("{BASE}^{{tree}}")]),
                json!({"stdout": format!("{base_tree}\n")}),
            ),
            (
                gh_key(REPO, &format!("git/commits/{head}"), &[]),
                json!({"stdout":commit(head, result_tree, &[SAME_TREE_BASE])}),
            ),
            (
                base_commit.clone(),
                json!({"stdout": commit(SAME_TREE_BASE, base_tree, &[])}),
            ),
            (
                gh_key(REPO, &format!("git/commits/{BASE}"), &[]),
                json!({"stdout": commit(BASE, tested_base_tree, &[])}),
            ),
            (
                compare.clone(),
                json!({"stdout":[{"base_commit":{"sha":BASE},"ahead_by":1,"commits":[{"sha":head}]}]}),
            ),
            (raw_diff.clone(), json!({"stdout":raw_diff_bytes})),
            (
                gh_key(REPO, &format!("git/blobs/{MAP_BEFORE}"), RAW_BLOB),
                json!({"stdout":blob_before}),
            ),
            (
                gh_key(REPO, &format!("git/blobs/{MAP_AFTER}"), RAW_BLOB),
                json!({"stdout":blob_after}),
            ),
            (
                gh_key(REPO, &format!("git/blobs/{LOCK}"), RAW_BLOB),
                json!({"stdout":pins.to_string()}),
            ),
            (git_key(&["hash-object", "--stdin"]), json!({"stdout":""})),
            (pull_key.clone(), json!({"stdout":pull.clone()})),
            (branch_pulls.clone(), json!({"stdout":pull})),
            (branch_pulls_key(ordinary_feature), json!({"stdout":[[]]})),
            (
                landing_key.clone(),
                json!({"stdout":commit(landing, result_tree, &[SAME_TREE_BASE, head])}),
            ),
            (
                tested_key.clone(),
                json!({"stdout":commit(tested, tested_result_tree, &[BASE, head])}),
            ),
            (
                push_list.clone(),
                json!({"stdout":[{"total_count":1,"workflow_runs":[rerun]}]}),
            ),
            (
                gh_key(REPO, "actions/runs/700/attempts/1", &[]),
                json!({"stdout":push}),
            ),
            (
                gh_key(REPO, "actions/runs/700/attempts/1/jobs?per_page=100", SLURP),
                json!({"stdout":[{"total_count":1,"jobs":[push_job]}]}),
            ),
            (
                pr_list.clone(),
                json!({"stdout":[{"total_count":2,"workflow_runs":[alternative, pr]}]}),
            ),
            (pr_attempt.clone(), json!({"stdout":tested_attempt})),
            (
                pr_job.clone(),
                json!({"stdout":[{"total_count":2,"jobs":[job(604,"detect"), job(146613654847,"required")]}]}),
            ),
            (log.clone(), json!({"stdout":checkout(tested)})),
        ]);
        let mut fixture = Self {
            responses,
            compare,
            raw_diff,
            base_commit,
            landing: landing_key,
            tested: tested_key,
            push_list,
            pr_list,
            pr_attempt,
            pull: pull_key,
            branch_pulls,
            pr_job,
            log,
        };
        fixture.add_release(PREVIEW, "commit", SOURCE);
        fixture
    }

    fn add_release(&mut self, version: &str, kind: &str, source: &str) {
        self.responses.insert(gh_key(TOOLS, &format!("releases/tags/{version}"), &[]), json!({"stdout":{
            "tag_name":version,"draft":false,"prerelease":version.contains('-'),"author":{"id":41898282},
            "assets":[{"name":"trureturing-tools.tar.gz","state":"uploaded",
                "digest":format!("sha256:{ASSET_DIGEST}"),"uploader":{"id":41898282}}]
        }}));
        self.responses.insert(
            gh_key(TOOLS, &format!("git/ref/tags/{version}"), &[]),
            json!({"stdout":git_object(kind, source)}),
        );
    }

    fn command(&self, cwd: &Path) -> Command {
        fs::write(
            cwd.join("retirement-responses.json"),
            serde_json::to_vec(&self.responses).unwrap(),
        )
        .unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"));
        child
            .args(["current", "verify-tools-retirement"])
            .current_dir(cwd)
            .env("PATH", cwd)
            .env("GITHUB_REPOSITORY", REPO)
            .env("GH_TOKEN", "fixture");
        child
    }

    fn expect(&self, cwd: &Path, event: &str, code: i32, message: &str) {
        let output = self.command(cwd).args(["--event", event]).output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let text = String::from_utf8(if code == 0 {
            output.stdout
        } else {
            output.stderr
        })
        .unwrap();
        assert!(text.contains(message), "expected {message:?} in {text:?}");
        assert!(!text.contains("unexpected command"), "{text}");
    }

    fn changed(&self, key: &str, pointer: &str, value: Value) -> Self {
        let mut fixture = self.clone();
        *fixture
            .responses
            .get_mut(key)
            .unwrap()
            .pointer_mut(pointer)
            .unwrap() = value;
        fixture
    }
}

fn classify_real_checkout() {
    use std::os::unix::fs::PermissionsExt;

    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path().canonicalize().unwrap();
    let meta = root.join("Meta");
    let pin = root.join(PIN);
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    };
    let commit = || {
        git(&["add", "--all"]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "Fixture",
        ]);
        git(&["rev-parse", "HEAD"])
    };
    let classify = |sha: &str, cwd: &Path, workspace: &Path, expected: Result<bool, i32>| {
        let out = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["current", "classify-tools-pin"])
            .current_dir(cwd)
            .env("GITHUB_WORKSPACE", workspace)
            .env("GITHUB_SHA", sha)
            .output()
            .unwrap();
        if let Ok(value) = expected {
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(out.stdout, format!("retired={value}\n").as_bytes());
        } else {
            assert_eq!(out.status.code(), expected.err());
            assert!(out.stdout.is_empty());
        }
    };

    git(&["init", "-q"]);
    let empty = commit();
    classify(&empty, &root, &root, Ok(true));
    fs::create_dir(&meta).unwrap();
    fs::write(&pin, b"pin\n").unwrap();
    classify(&empty, &root, &root, Err(2));
    let tracked = commit();
    classify(&tracked, &root, &root, Ok(false));
    classify(&empty, &root, &root, Err(1));
    classify(&tracked, &root, &meta, Err(1));
    classify(&tracked, &meta, &root, Err(1));
    fs::set_permissions(&pin, fs::Permissions::from_mode(0o755)).unwrap();
    let executable = commit();
    classify(&executable, &root, &root, Ok(false));
    fs::write(&pin, b"changed\n").unwrap();
    classify(&executable, &root, &root, Err(1));
    fs::remove_file(&pin).unwrap();
    classify(&executable, &root, &root, Err(2));
    symlink("missing", &pin).unwrap();
    classify(&executable, &root, &root, Err(2));
    let link = commit();
    classify(&link, &root, &root, Err(1));
    fs::remove_file(&pin).unwrap();
    fs::create_dir(&pin).unwrap();
    fs::write(pin.join("child"), b"fixture").unwrap();
    let directory = commit();
    classify(&directory, &root, &root, Err(1));
    fs::remove_dir_all(&meta).unwrap();
    let retired = commit();
    fs::create_dir(&meta).unwrap();
    symlink("missing", &pin).unwrap();
    classify(&retired, &root, &root, Err(2));
    fs::remove_dir_all(&meta).unwrap();
    symlink("missing", &meta).unwrap();
    classify(&retired, &root, &root, Err(1));
}

pub fn exercise() {
    classify_real_checkout();
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path();
    for name in ["git", "gh"] {
        symlink(env::current_exe().unwrap(), cwd.join(name)).unwrap();
    }
    let matching = Fixture::with_replay(&MATCHING);
    for event in ["pull_request", "push"] {
        matching.expect(cwd, event, 0, MATCHING.head);
    }
    let mut with_fork = matching.clone();
    let listing = &mut with_fork.responses.get_mut(&matching.pr_list).unwrap()["stdout"][0];
    let mut fork = listing["workflow_runs"][1].clone();
    fork["head_repository"]["full_name"] = json!("fork/trureturing");
    fork["created_at"] = json!(LATER_PUSH);
    fork["id"] = json!(703);
    listing["workflow_runs"].as_array_mut().unwrap().push(fork);
    listing["total_count"] = json!(3);
    for event in ["pull_request", "push"] {
        with_fork.expect(cwd, event, 0, MATCHING.head);
    }
    let fixed = matching.responses[&matching.pull]["stdout"][0][0].clone();
    let mut ordinary = fixed.clone();
    ordinary["number"] = json!(124);
    ordinary["base"]["ref"] = json!("dev");
    ordinary["head"]["ref"] = json!("delivery/ordinary");
    matching
        .changed(
            &matching.pull,
            "/stdout",
            json!([[ordinary.clone()], [fixed.clone()]]),
        )
        .expect(cwd, "push", 0, MATCHING.head);
    let hidden = matching
        .changed(&matching.pull, "/stdout", json!([[ordinary.clone()]]))
        .changed(
            &branch_pulls_key("delivery/ordinary"),
            "/stdout",
            json!([[ordinary]]),
        );
    hidden.expect(cwd, "push", 0, MATCHING.head);
    // Rechecking a PR after retirement can use the same fixed proof even if
    // GitHub lists only the ordinary landing. The fixture has no live pin endpoint.
    hidden.expect(cwd, "pull_request", 0, MATCHING.head);
    for (pointer, value) in [
        ("/stdout", json!([[]])),
        ("/stdout/0/0/head/sha", json!(BASE)),
        ("/stdout/0/0/head/repo/full_name", json!("fork/trureturing")),
        ("/stdout/0/0/base/ref", json!("feature/unprotected")),
        ("/stdout/0/0/merged_at", json!(null)),
    ] {
        hidden.changed(&hidden.branch_pulls, pointer, value).expect(
            cwd,
            "push",
            1,
            "missing eligible merged fixed retirement PR",
        );
    }

    // A different eligible installation must not hide the attested one.
    let mut earlier = fixed.clone();
    earlier["number"] = json!(122);
    earlier["base"]["ref"] = json!("integration-earlier");
    earlier["merge_commit_sha"] = json!(MATCHING.tested);
    let mut multiple = matching.changed(&matching.pull, "/stdout", json!([[fixed, earlier]]));
    multiple.responses.insert(
        gh_key(REPO, &format!("actions/workflows/ci-current.yml/runs?event=push&head_sha={}&per_page=100&branch=integration-earlier", MATCHING.tested), SLURP),
        json!({"stdout":[{"total_count":0,"workflow_runs":[]}]}),
    );
    multiple.expect(cwd, "push", 0, MATCHING.head);

    matching.expect(cwd, "workflow_dispatch", 2, "usage:");
    let wrong_repo = matching
        .command(cwd)
        .args(["--event", "push"])
        .env("GITHUB_REPOSITORY", "other/trureturing")
        .output()
        .unwrap();
    assert_eq!(wrong_repo.status.code(), Some(1));
    assert!(
        String::from_utf8(wrong_repo.stderr)
            .unwrap()
            .contains("requires a checkout of the-omega-institute/trureturing")
    );

    let different = Fixture::with_replay(&DIFFERENT);
    different.expect(
        cwd,
        "push",
        1,
        "PR must pass required for the reviewed tree",
    );
    // A retry's own checkout can pass when its trees match, even with a different
    // run and attempt creation timestamp and an empty PR association.
    let fixed_retry = different
        .changed(
            &different.tested,
            "/stdout/tree/sha",
            json!(DIFFERENT.result_tree),
        )
        .changed(
            &gh_key(REPO, &format!("git/commits/{BASE}"), &[]),
            "/stdout/tree/sha",
            json!(DIFFERENT.base_tree),
        );
    fixed_retry.expect(cwd, "pull_request", 0, DIFFERENT.head);

    let early_attempt = gh_key(REPO, "actions/runs/701/attempts/1", &[]);
    let early_jobs = gh_key(REPO, "actions/runs/701/attempts/1/jobs?per_page=100", SLURP);
    let mut late_retry = fixed_retry.clone();
    let mut original_attempt = late_retry.responses[&late_retry.pr_attempt].clone();
    original_attempt["stdout"]["run_attempt"] = json!(1);
    original_attempt["stdout"]["created_at"] = json!(CREATED);
    late_retry
        .responses
        .insert(early_attempt.clone(), original_attempt);
    let mut original_jobs = late_retry.responses[&late_retry.pr_job].clone();
    original_jobs["stdout"][0]["jobs"][1]["conclusion"] = json!("failure");
    late_retry
        .responses
        .insert(early_jobs.clone(), original_jobs);
    // The retry starts before merge but its required job finishes after merge.
    late_retry = late_retry.changed(
        &late_retry.pr_job,
        "/stdout/0/jobs/1/completed_at",
        json!(LATER_PUSH),
    );
    late_retry.expect(
        cwd,
        "push",
        1,
        "PR must pass required for the reviewed tree",
    );
    late_retry
        .changed(&early_jobs, "/stdout/0/jobs/1/conclusion", json!("success"))
        .expect(cwd, "push", 0, DIFFERENT.head);
    late_retry
        .changed(
            &late_retry.pr_attempt,
            "/stdout/created_at",
            json!(LATER_PUSH),
        )
        .changed(
            &late_retry.pr_attempt,
            "/stdout/status",
            json!("in_progress"),
        )
        .changed(&early_jobs, "/stdout/0/jobs/1/conclusion", json!("success"))
        .expect(cwd, "push", 0, DIFFERENT.head);
    for status in ["cancelled", "in_progress"] {
        let retry = late_retry
            .changed(&late_retry.pr_attempt, "/stdout/status", json!(status))
            .changed(
                &late_retry.pr_job,
                "/stdout",
                json!([{"total_count":1,"jobs":[job(604,"detect")]}]),
            );
        retry.expect(cwd, "pull_request", 1, "reviewed tree");
        retry
            .changed(&early_jobs, "/stdout/0/jobs/1/conclusion", json!("success"))
            .expect(cwd, "pull_request", 0, DIFFERENT.head);
    }
    fixed_retry
        .changed(
            &fixed_retry.pr_job,
            "/stdout/0/jobs/1/conclusion",
            json!("failure"),
        )
        .expect(cwd, "push", 1, "reviewed tree");

    let preview_release = gh_key(TOOLS, &format!("releases/tags/{PREVIEW}"), &[]);
    let preview_tag = gh_key(TOOLS, &format!("git/ref/tags/{PREVIEW}"), &[]);
    let merge_ref = git_key(&["cat-file", "commit", "HEAD"]);
    let prior_push = gh_key(REPO, "actions/runs/700/attempts/1", &[]);
    let prior_push_jobs = gh_key(REPO, "actions/runs/700/attempts/1/jobs?per_page=100", SLURP);
    let map_before = gh_key(REPO, &format!("git/blobs/{MAP_BEFORE}"), RAW_BLOB);
    let map_after = gh_key(REPO, &format!("git/blobs/{MAP_AFTER}"), RAW_BLOB);
    let hash = git_key(&["hash-object", "--stdin"]);
    let diff = matching.responses[&matching.raw_diff]["stdout"]
        .as_str()
        .unwrap();
    let log = checkout(MATCHING.tested);
    let expected = [
        (
            &merge_ref,
            "/stdout",
            json!(format!("tree {}\nparent {BASE}\n\n", MATCHING.result_tree)),
            "two-parent",
        ),
        (
            &matching.compare,
            "/stdout/0/ahead_by",
            json!(2),
            "one candidate commit",
        ),
        (&matching.raw_diff, "/stdout", json!(""), "only delete"),
        (
            &matching.raw_diff,
            "/stdout",
            json!(diff.replace(
                &format!("000000 {LOCK} {} D", "0".repeat(40)),
                &format!("100644 {LOCK} {MAP_BEFORE} M")
            )),
            "delete the regular first-parent pin",
        ),
        (
            &matching.raw_diff,
            "/stdout",
            json!(diff.replace(":100644 100644", ":100644 100755")),
            "file mode",
        ),
        (
            &map_after,
            "/stdout",
            json!("entries = [\n]\n"),
            "remove exactly the FILEMAP pin row",
        ),
        (
            &map_before,
            "/stdout",
            json!(
                "entries = [\r\n # { pattern = \"Meta/tools-release.json\", kind = \"data\" },\r\n]\r\n"
            ),
            "missing FILEMAP pin row",
        ),
        (
            &hash,
            "/stdout",
            json!(WRONG_TREE),
            "mismatched consumer blob",
        ),
        (
            &matching.landing,
            "/stdout/tree/sha",
            json!(WRONG_TREE),
            "reviewed merge",
        ),
        (
            &matching.landing,
            "/stdout/parents/1/sha",
            json!(BASE),
            "reviewed merge",
        ),
        (
            &matching.base_commit,
            "/stdout/tree/sha",
            json!(WRONG_TREE),
            "reviewed merge",
        ),
        (
            &gh_key(REPO, &format!("git/commits/{}", MATCHING.head), &[]),
            "/stdout/parents",
            json!([{"sha":BASE},{"sha":SAME_TREE_BASE}]),
            "one candidate commit",
        ),
        (
            &matching.tested,
            "/stdout/tree/sha",
            json!(WRONG_TREE),
            "reviewed tree",
        ),
        (
            &matching.push_list,
            "/stdout/0/total_count",
            json!(2),
            "incomplete",
        ),
        (
            &matching.push_list,
            "/stdout/0/workflow_runs/0/path",
            json!(".github/workflows/other.yml"),
            "first push",
        ),
        (
            &matching.pr_list,
            "/stdout/0/workflow_runs/1/created_at",
            json!("2026-12-07T15:00:00Z"),
            "reviewed tree",
        ),
        (
            &matching.pr_list,
            "/stdout/0/workflow_runs/1/head_repository/full_name",
            json!("fork/trureturing"),
            "reviewed tree",
        ),
        (
            &matching.pr_list,
            "/stdout/0/workflow_runs/1/pull_requests",
            json!([{"number":124}]),
            "reviewed tree",
        ),
        (
            &matching.pr_attempt,
            "/stdout/pull_requests",
            json!([{"number":124},{"number":123,"base":{"ref":"dev"}}]),
            "reviewed tree",
        ),
        (
            &matching.pr_attempt,
            "/stdout/pull_requests",
            json!([{"number":123, "head":{"sha":BASE}}]),
            "reviewed tree",
        ),
        (
            &matching.pr_attempt,
            "/stdout/run_attempt",
            json!(2),
            "reviewed tree",
        ),
        (
            &matching.pr_job,
            "/stdout/0/jobs/1/conclusion",
            json!("failure"),
            "reviewed tree",
        ),
        (
            &matching.pr_job,
            "/stdout/0/jobs/1/completed_at",
            json!(null),
            "reviewed tree",
        ),
        (
            &matching.log,
            "/stdout",
            json!(format!("{log}{log}")),
            "reviewed tree",
        ),
        (
            &preview_release,
            "/stdout/assets/0/digest",
            json!("sha256:bad"),
            "checksum",
        ),
        (
            &preview_release,
            "/stdout/assets/0/uploader/id",
            json!(1),
            "Actions publication",
        ),
        (
            &preview_release,
            "/stdout/author/id",
            json!(1),
            "Actions publication",
        ),
        (
            &preview_tag,
            "/stdout/object/sha",
            json!(format!("{}{}", &SOURCE[..12], "0".repeat(28))),
            "pinned full source SHA",
        ),
        (
            &prior_push,
            "/stdout/conclusion",
            json!("failure"),
            "first push",
        ),
        (&prior_push, "/stdout/run_attempt", json!(2), "first push"),
    ];
    for (key, pointer, value, message) in expected {
        matching
            .changed(key, pointer, value)
            .expect(cwd, "push", 1, message);
    }
    let ordinary_receipt = json!({"name":"Verify the selected jobs' receipts",
        "status":"completed","conclusion":"success"});
    for steps in [
        json!([]),
        json!([ordinary_receipt]),
        json!([{"name":PROTECTED_RECEIPTS,"status":"in_progress","conclusion":null}]),
        json!([{"name":PROTECTED_RECEIPTS,"status":"completed","conclusion":"skipped"}]),
        json!([protected_receipt(), protected_receipt()]),
    ] {
        let mut retry_only = matching.changed(&prior_push_jobs, "/stdout/0/jobs/0/steps", steps);
        retry_only.responses.insert(
            gh_key(REPO, "actions/runs/700/attempts/2/jobs?per_page=100", SLURP),
            matching.responses[&prior_push_jobs].clone(),
        );
        for event in ["pull_request", "push"] {
            retry_only.expect(cwd, event, 1, "protected integration receipt on attempt 1");
        }
    }

    // The source predates the checked base. The exact checked merge still qualifies.
    let source = gh_key(REPO, &format!("git/commits/{}", DIFFERENT.head), &[]);
    let advanced = fixed_retry
        .changed(&source, "/stdout/tree/sha", json!(WRONG_TREE))
        .changed(&source, "/stdout/parents/0/sha", json!(MAP_BEFORE));
    advanced.expect(cwd, "pull_request", 0, DIFFERENT.head);

    // Keep the protected evidence and change only the ordinary checkout's tree pair.
    let mut divergent_push = advanced.clone();
    let ordinary_base = git_key(&["rev-parse", "--verify", &format!("{BASE}^{{tree}}")]);
    let new_base = MATCHING.base_tree;
    let new_result = MATCHING.result_tree;
    let new_merge = divergent_push.responses[&merge_ref]["stdout"]
        .as_str()
        .unwrap()
        .replace(DIFFERENT.result_tree, new_result);
    divergent_push
        .responses
        .insert(merge_ref, json!({"stdout":new_merge}));
    divergent_push
        .responses
        .insert(ordinary_base, json!({"stdout":format!("{new_base}\n")}));
    divergent_push.responses.insert(
        matching.raw_diff.clone(),
        matching.responses[&matching.raw_diff].clone(),
    );
    divergent_push.expect(cwd, "push", 1, "does not match the reviewed merge");
    divergent_push.expect(cwd, "pull_request", 1, "does not match the reviewed merge");

    let selected = matching.responses[&matching.branch_pulls]["stdout"][0][0].clone();
    let mut other = selected.clone();
    other["number"] = json!(124);
    other["base"]["ref"] = json!("dev");
    let ambiguous = matching.changed(
        &matching.branch_pulls,
        "/stdout",
        json!([[selected, other]]),
    );
    ambiguous.expect(
        cwd,
        "push",
        1,
        "PR must pass required for the reviewed tree",
    );
    matching
        .changed(&matching.pull, "/stdout/0/0/number", json!(124))
        .expect(
            cwd,
            "push",
            1,
            "PR must pass required for the reviewed tree",
        );
    let associations = json!([{"number":124},{"number":123,"head":{"sha":MATCHING.head}}]);
    ambiguous
        .changed(
            &matching.pr_list,
            "/stdout/0/workflow_runs/1/pull_requests",
            associations.clone(),
        )
        .changed(&matching.pr_attempt, "/stdout/pull_requests", associations)
        .expect(cwd, "push", 0, MATCHING.head);

    let old_push = &matching.responses[&matching.push_list]["stdout"][0]["workflow_runs"][0];
    let later = run(
        800,
        old_push["head_branch"].as_str().unwrap(),
        MATCHING.landing,
        "push",
        LATER_PUSH,
        1,
    );
    matching
        .changed(
            &matching.push_list,
            "/stdout/0",
            json!({"total_count":2,"workflow_runs":[later, old_push]}),
        )
        .changed(&prior_push, "/stdout/conclusion", json!("failure"))
        .expect(cwd, "push", 1, "first push");

    let predecessor = gh_key(REPO, &format!("git/blobs/{LOCK}"), RAW_BLOB);
    let mut stable = matching.changed(
        &predecessor,
        "/stdout",
        json!(json!({"version":STABLE,"sha256":ASSET_DIGEST}).to_string()),
    );
    stable.add_release(STABLE, "tag", LOCK);
    stable.responses.insert(
        gh_key(TOOLS, &format!("git/tags/{LOCK}"), &[]),
        json!({"stdout":git_object("commit", SOURCE)}),
    );
    let main = gh_key(TOOLS, &format!("compare/{SOURCE}...main?per_page=1"), &[]);
    stable.responses.insert(
        main.clone(),
        json!({"stdout":{"merge_base_commit":{"sha":SOURCE}}}),
    );
    stable.expect(cwd, "push", 0, MATCHING.head);
    stable
        .changed(&main, "/stdout/merge_base_commit/sha", json!(LOCK))
        .expect(cwd, "push", 1, "absent from");

    let mut legacy = matching.changed(
        &predecessor,
        "/stdout",
        json!(json!({"version":PREVIEW,"sha256":ASSET_DIGEST}).to_string()),
    );
    let tools_message = "tools changes\n\nconsumer-tools-base: ancestor\n";
    legacy.responses.insert(
        gh_key(TOOLS, &format!("git/commits/{SOURCE}"), &[]),
        json!({"stdout":{"message":tools_message}}),
    );
    let trailers = git_key(&["interpret-trailers", "--parse"]);
    legacy.responses.insert(
        trailers.clone(),
        json!({"stdin":tools_message,"stdout":"consumer-tools-base: ancestor\n"}),
    );
    legacy.expect(cwd, "push", 1, "requires its full source_sha");
    let tools_dev = gh_key(TOOLS, &format!("compare/{SOURCE}...dev?per_page=1"), &[]);
    legacy.responses.insert(
        tools_dev.clone(),
        json!({"stdout":{"merge_base_commit":{"sha":SOURCE}}}),
    );
    legacy
        .changed(&trailers, "/stdout", json!(""))
        .expect(cwd, "push", 0, MATCHING.head);
}
