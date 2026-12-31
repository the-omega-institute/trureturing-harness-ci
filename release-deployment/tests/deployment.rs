//! Run the packaged deployment tracker in a private directory with only this test as gh.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, symlink},
    path::{Path, PathBuf},
    process::{self, Command, Output},
    time::{Duration, Instant},
};

const REPO: &str = "the-omega-institute/trureturing";
const PREFIX: &str = "repos/the-omega-institute/trureturing/";
const BOT: &str = "github-actions[bot]";
const CURRENT: u64 = 42345;
const SOURCE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const WRITER: &str = "Cache Release Publish (writer v2)";
const LEGACY: &str = "Lean 编译缓存发布";
const DIAGNOSTIC: &str = "private-gh-diagnostic";

#[derive(Clone, Copy)]
struct Workflow {
    name: &'static str,
    file: &'static str,
    environment: &'static str,
    event: &'static str,
}

const CACHE: Workflow = Workflow {
    name: "Cache Release Publish",
    file: ".github/workflows/cache-release-publish.yml",
    environment: "cache-release",
    event: "push",
};
const TRUTH: Workflow = Workflow {
    name: "DAG and truth release",
    file: ".github/workflows/truth-release-publish.yml",
    environment: "truth-release",
    event: "workflow_run",
};

fn save(file: &str, value: Value) {
    fs::write(file, value.to_string()).unwrap();
}

fn read(file: &str) -> Value {
    serde_json::from_slice(&fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"))).unwrap()
}

fn rows(file: &str) -> Vec<Value> {
    if !Path::new(file).exists() {
        return Vec::new();
    }
    serde_json::from_value(read(file)).unwrap()
}

fn append(file: &str, value: Value) {
    let mut list = rows(file);
    list.push(value);
    save(file, Value::Array(list));
}

fn fault(name: &str) -> bool {
    if !Path::new(name).exists() {
        return false;
    }
    fs::remove_file(name).unwrap();
    true
}

fn reply(code: u16, header: &str, body: Value) {
    print!("HTTP/2.0 {code} Status\r\nContent-Type: application/json\r\n{header}\r\n{body}\n");
    if code >= 400 {
        eprintln!("gh: {DIAGNOSTIC} (HTTP {code})");
        process::exit(1);
    }
}

fn truncated(status: &str, diagnostic: Option<&str>) -> ! {
    let prefix = if status == "200 OK" { "[{" } else { "{\"id\":" };
    print!("HTTP/2.0 {status}\r\nContent-Type: application/json\r\n\r\n{prefix}");
    io::stdout().flush().unwrap();
    if let Some(message) = diagnostic {
        eprintln!("gh: {message} ({DIAGNOSTIC})");
        process::exit(1);
    }
    process::exit(0);
}

fn page(path: &str, items: Vec<Value>, jobs: bool) {
    let offset = if path.ends_with("&page=2") { 100 } else { 0 };
    let header = if offset == 100 {
        let first = path.strip_suffix("&page=2").unwrap();
        format!("Link: <https://api.github.com/{PREFIX}{first}>; rel=\"prev\"\r\n")
    } else if items.len() > 100 {
        let next = format!("https://api.github.com/{PREFIX}{path}&page=2");
        format!("Link: <{next}>; rel=\"next\", <{next}>; rel=\"last\"\r\n")
    } else {
        String::new()
    };
    let chunk = &items[offset..items.len().min(offset + 100)];
    let body = if jobs {
        json!({"total_count":items.len(),"jobs":chunk})
    } else {
        json!(chunk)
    };
    reply(200, &header, body);
}

fn get(path: &str) {
    let environment = if env::var("GITHUB_WORKFLOW").unwrap() == CACHE.name {
        CACHE.environment
    } else {
        TRUTH.environment
    };
    let list = format!("deployments?environment={environment}&task=deploy&per_page=100");
    let base = path.strip_suffix("&page=2").unwrap_or(path);
    if base == list {
        if fault("partial-list") {
            truncated("200 OK", Some("connection reset by peer"));
        }
        if fault("invalid-list") {
            truncated("200 OK", None);
        }
        if fault("failed-list") {
            truncated("200 OK", Some("invalid data"));
        }
        if fault("forbidden-reset") {
            truncated("403 Forbidden", Some("connection reset by peer"));
        }
        if Path::new("deployments").exists() && fault("visibility-lag") {
            let visible = rows("deployments").into_iter().skip(1).collect();
            return page(path, visible, false);
        }
        if fault("limited") {
            return reply(429, "Retry-After: 1\r\n", json!({"message":"rate limit"}));
        }
        if fault("forbidden") {
            return reply(403, "", json!({"message":"private-response-body"}));
        }
        if fault("beyond-deadline") {
            return reply(
                403,
                "Retry-After: 4000\r\n",
                json!({"message":"rate limit"}),
            );
        }
        return page(path, rows("deployments"), false);
    }
    match base.split('/').collect::<Vec<_>>().as_slice() {
        ["deployments", id, "statuses?per_page=1"] => {
            assert_eq!(base, path);
            reply(200, "", json!(rows(&format!("status-{id}"))));
        }
        ["actions", "runs", run, "attempts", attempt] => {
            assert_eq!(base, path);
            if (*run, *attempt) == ("100", "2") && fault("attempt-404") {
                return reply(404, "", json!({"message":"Not Found"}));
            }
            reply(200, "", read(&format!("attempt-{run}-{attempt}")));
        }
        [
            "actions",
            "runs",
            run,
            "attempts",
            attempt,
            "jobs?per_page=100",
        ] => {
            if (*run, *attempt) == ("100", "2") && fault("jobs-503") {
                return reply(503, "", json!({"message":"Service Unavailable"}));
            }
            page(
                path,
                serde_json::from_value(read(&format!("jobs-{run}-{attempt}"))).unwrap(),
                true,
            );
        }
        _ => panic!("unexpected GET {path}"),
    }
}

fn graphql(body: Value) {
    if fault("defer") {
        return reply(502, "", json!({"message":"Bad Gateway"}));
    }
    let query: String = body["query"].as_str().unwrap().split_whitespace().collect();
    let mut data = json!({});
    let mut runs = 0;
    let mut nodes = 0;
    for row in rows("deployments") {
        let (run, id) = (&row["payload"]["workflow_run_id"], &row["id"]);
        let key = format!("r{run}");
        let url = format!("https://github.com/{REPO}/actions/runs/{run}");
        if query.contains(&format!("{key}:resource(url:\"{url}\")")) {
            if data[&key].is_null() {
                runs += 1;
                data[&key] = if Path::new(&key).exists() {
                    read(&key)
                } else {
                    json!({"databaseId":run,"runAttempt":row["payload"]["run_attempt"]})
                };
            }
            let node = format!("d{id}");
            if query.contains(&format!("{node}:node(id:{})", row["node_id"])) {
                let latest = rows(&format!("status-{id}"))
                    .pop()
                    .map(|s| json!({"state":s["state"].as_str().unwrap().to_ascii_uppercase()}));
                data[node] = json!({"latestStatus":latest});
                nodes += 1;
            }
        }
    }
    assert!((1..=50).contains(&runs), "batch of {runs} runs");
    assert_eq!(query.matches(":resource(").count(), runs, "{query}");
    assert_eq!(query.matches(":node(").count(), nodes, "{query}");
    assert!(
        query.contains("databaseId")
            && query.contains("runAttempt")
            && query.contains("latestStatus{state}")
    );
    append("batches", data.clone());
    reply(200, "", json!({"data":data}));
}

fn post(path: &str, body: Value) {
    append("writes", json!([path, body]));
    match path.split('/').collect::<Vec<_>>().as_slice() {
        ["deployments"] => {
            if body["payload"]["workflow_run_id"] == 100 && fault("create-422") {
                return reply(422, "", json!({"message":"Validation Failed"}));
            }
            let mut all = rows("deployments");
            let id = 1000 + all.len();
            let mut row = body;
            row["id"] = json!(id);
            row["node_id"] = json!(format!("D{id}"));
            row["creator"] = json!({"login":BOT});
            row["sha"] = row["ref"].clone();
            if fault("wrong-sha") {
                row["sha"] = json!(OLD);
            }
            all.insert(0, row.clone());
            save("deployments", Value::Array(all));
            if fault("partial-create") {
                truncated("201 Created", Some("connection reset by peer"));
            }
            if fault("invalid-create") {
                truncated("201 Created", None);
            }
            if fault("lost-response") {
                return reply(502, "", json!({"message":"Bad Gateway"}));
            }
            reply(201, "", row);
        }
        ["deployments", id, "statuses"] => {
            save(&format!("status-{id}"), json!([body]));
            if fault("partial-status") {
                truncated("201 Created", Some("connection reset by peer"));
            }
            if fault("lost-status") {
                fs::File::create("visibility-lag").unwrap();
                eprintln!("gh: connection reset by peer ({DIAGNOSTIC})");
                process::exit(1);
            }
            reply(201, "", body);
        }
        _ => panic!("unexpected POST {path}"),
    }
}

fn gh(args: &[&str]) {
    // Recovery errors can be deferred by the caller. Never hide a bad mock invocation.
    std::panic::set_hook(Box::new(|info| {
        fs::write("unexpected", info.to_string()).unwrap()
    }));
    assert!(env::var_os("GH_TOKEN").is_none() && env::var_os("GITHUB_TOKEN").is_none());
    assert_eq!(
        env::var_os("PATH").unwrap(),
        env::current_dir().unwrap().join("bin")
    );
    let mut log = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("calls")
        .unwrap();
    writeln!(log, "{}", args.join(" ")).unwrap();
    let mut stdin = String::new();
    io::stdin().read_to_string(&mut stdin).unwrap();
    if Path::new(CLEANUP_REQUESTS).exists() {
        assert_eq!(env::var("GH_HOST").unwrap(), "github.com");
        assert!(stdin.is_empty());
        return cleanup_gh(args);
    }
    match args {
        ["api", "--include", "--method", "GET", path] => {
            assert!(stdin.is_empty());
            get(path.strip_prefix(PREFIX).unwrap());
        }
        ["api", "--include", "--method", "POST", path, "--input", "-"] => {
            let body: Value = serde_json::from_str(&stdin).unwrap();
            if *path == "graphql" {
                graphql(body)
            } else {
                post(path.strip_prefix(PREFIX).unwrap(), body)
            }
        }
        _ => panic!("unexpected gh arguments: {args:?}"),
    }
}

struct Sandbox {
    parent: PathBuf,
    directory: PathBuf,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        env::set_current_dir(&self.parent).unwrap();
        fs::remove_dir_all(&self.directory).unwrap();
    }
}

fn scenario(name: &str, test: impl FnOnce()) {
    let dir = env::temp_dir().join(format!("deployment-{}-{name}", process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let _sandbox = Sandbox {
        parent: env::current_dir().unwrap(),
        directory: dir.canonicalize().unwrap(),
    };
    env::set_current_dir(dir).unwrap();
    fs::create_dir("bin").unwrap();
    symlink(env::current_exe().unwrap(), "bin/gh").unwrap();
    test();
    eprintln!("passed {name}");
}

struct Tracker {
    exe: PathBuf,
    workflow: Workflow,
}

impl Tracker {
    fn run(
        &self,
        attempt: u64,
        needs: Option<&Value>,
        overrides: &[(&str, &str)],
        code: i32,
    ) -> String {
        let wf = self.workflow;
        let dir = env::current_dir().unwrap();
        let mut cmd = Command::new(&self.exe);
        cmd.env_clear()
            .env("PATH", dir.join("bin"))
            .env("HOME", &dir)
            .env("TMPDIR", &dir)
            .env("GITHUB_REPOSITORY", REPO)
            .env("GITHUB_WORKFLOW", wf.name)
            .env(
                "GITHUB_WORKFLOW_REF",
                format!("{REPO}/{}@refs/heads/dev", wf.file),
            )
            .env("GITHUB_REF_PROTECTED", "true")
            .env("GITHUB_REF", "refs/heads/dev")
            .env("GITHUB_EVENT_NAME", wf.event)
            .env("GITHUB_RUN_ID", CURRENT.to_string())
            .env("GITHUB_RUN_ATTEMPT", attempt.to_string())
            .env("GITHUB_SERVER_URL", "https://github.com")
            .env("RELEASE_SOURCE", SOURCE);
        if let Some(jobs) = needs {
            cmd.arg("finish").env("RELEASE_JOBS", jobs.to_string());
        } else {
            cmd.arg("start");
        }
        fs::write("calls", "").unwrap();
        save("writes", json!([]));
        save("batches", json!([]));
        let deferred = ["defer", "attempt-404", "jobs-503", "create-422"]
            .into_iter()
            .find(|name| Path::new(name).exists());
        let output = cmd.envs(overrides.iter().copied()).output().unwrap();
        let calls = fs::read_to_string("calls").unwrap();
        if let Ok(error) = fs::read_to_string("unexpected") {
            panic!("{cmd:?}: {error}\n{calls}");
        }
        assert_eq!(
            output.status.code(),
            Some(code),
            "{cmd:?} {output:?}\n{calls}"
        );
        if code != 0 {
            assert!(!output.stderr.is_empty(), "{cmd:?}");
        }
        for text in [&output.stdout, &output.stderr] {
            let text = String::from_utf8_lossy(text);
            assert!(!text.contains(DIAGNOSTIC) && !text.contains("private-response-body"));
        }
        if let Some(fault) = deferred {
            assert!(!Path::new(fault).exists(), "missed {fault}");
            assert!(String::from_utf8_lossy(&output.stderr).contains("deferred"));
        }
        if needs.is_some() {
            assert!(!calls.contains("POST graphql"), "finish started recovery");
        }
        calls
    }

    fn start(&self, attempt: u64) -> String {
        self.run(attempt, None, &[], 0)
    }

    fn create(&self, run: u64, attempt: u64, source: &str, description: &str) -> Value {
        json!(["deployments",{
            "ref":source,"environment":self.workflow.environment,"description":description,
            "auto_merge":false,"required_contexts":[],
            "payload":{"workflow_run_id":run,"run_attempt":attempt}
        }])
    }

    fn status(&self, id: u64, run: u64, attempt: u64, conclusion: &str) -> Value {
        let name = self.workflow.name;
        let state = if conclusion == "cancelled" {
            "error"
        } else {
            conclusion
        };
        let description = if state == "in_progress" {
            format!("{name} in progress")
        } else {
            format!("{name} finished ({conclusion})")
        };
        json!([format!("deployments/{id}/statuses"),{
            "state":state,"description":description,"auto_inactive":false,
            "log_url":format!("https://github.com/{REPO}/actions/runs/{run}/attempts/{attempt}")
        }])
    }

    fn finish(&self, attempt: u64, jobs: Value, expected: &str) {
        // Finish can be the first observation on a failed-jobs-only rerun.
        save("deployments", json!([]));
        save("status-1000", json!([]));
        self.run(attempt, Some(&jobs), &[], 0);
        let description = if self.workflow.name == CACHE.name {
            WRITER
        } else {
            TRUTH.name
        };
        assert_eq!(
            rows("writes"),
            [
                self.create(CURRENT, attempt, SOURCE, description),
                self.status(1000, CURRENT, attempt, expected)
            ],
            "{jobs}"
        );
    }

    fn reject(&self, jobs: Option<&Value>, overrides: &[(&str, &str)]) {
        assert!(
            self.run(1, jobs, overrides, 1).is_empty(),
            "unexpected request for {jobs:?} {overrides:?}"
        );
    }
}

fn cache_jobs() -> Value {
    json!({
        "pin":{"result":"success","outputs":{"source":SOURCE}},
        "plan":{"result":"success","outputs":{"has_work":"true"}},
        "prepare":{"result":"success"},"coordinate":{"result":"success"},
        "finish":{"result":"success"}
    })
}

fn truth_jobs() -> Value {
    json!({
        "pin":{"result":"success","outputs":{"source":SOURCE,"older":""}},
        "older-build":{"result":"skipped"},"older-publish":{"result":"skipped"},
        "build":{"result":"success"},"publish":{"result":"success"}
    })
}

fn publisher_identity(cache: &Tracker, truth: &Tracker) {
    for pair in [
        ("GITHUB_REPOSITORY", "other/trureturing"),
        ("GITHUB_SERVER_URL", "https://other.invalid"),
        ("GITHUB_WORKFLOW", "Report Release Publish"),
        (
            "GITHUB_WORKFLOW_REF",
            "the-omega-institute/trureturing/.github/workflows/ci-compiler-release-writer.yml@refs/heads/dev",
        ),
        ("GITHUB_REF_PROTECTED", "false"),
        ("GITHUB_REF", "refs/heads/feature"),
        ("GITHUB_EVENT_NAME", "pull_request"),
        ("GITHUB_RUN_ID", "0"),
        ("GITHUB_RUN_ATTEMPT", "9007199254740992"),
        ("RELEASE_SOURCE", ""),
        ("RELEASE_SOURCE", "ABCDEF0123456789abcdef0123456789abcdef01"),
    ] {
        cache.reject(None, &[pair]);
    }
    for event in ["schedule", "workflow_dispatch"] {
        truth.reject(None, &[("GITHUB_EVENT_NAME", event)]);
    }
    cache.reject(Some(&cache_jobs()), &[("GITHUB_REF_PROTECTED", "false")]);
    truth.reject(Some(&truth_jobs()), &[("RELEASE_JOBS", "{")]);
    for (tracker, jobs) in [(cache, cache_jobs()), (truth, truth_jobs())] {
        for missing in jobs.as_object().unwrap().keys() {
            let mut incomplete = jobs.clone();
            incomplete.as_object_mut().unwrap().remove(missing);
            tracker.reject(Some(&incomplete), &[]);
        }
        let mut invalid = jobs;
        invalid["pin"]["result"] = json!("pending");
        tracker.reject(Some(&invalid), &[]);
    }
    cache.reject(Some(&truth_jobs()), &[]);
    truth.reject(Some(&cache_jobs()), &[]);
}

fn cache_conclusions(cache: &Tracker) {
    cache.finish(1, cache_jobs(), "success");
    let mut retry = cache_jobs();
    retry["prepare"]["result"] = json!("skipped");
    cache.finish(2, retry.clone(), "success");
    retry["plan"]["outputs"]["has_work"] = json!("false");
    retry["coordinate"]["result"] = json!("skipped");
    cache.finish(1, retry.clone(), "success");
    retry["pin"]["outputs"]["already_published"] = json!("true");
    retry["plan"]["result"] = json!("skipped");
    cache.finish(1, retry, "success");
    let mut failed = cache_jobs();
    failed["coordinate"]["result"] = json!("failure");
    failed["finish"]["result"] = json!("skipped");
    cache.finish(1, failed, "failure");
    let mut cancelled = cache_jobs();
    cancelled["prepare"]["result"] = json!("cancelled");
    cancelled["coordinate"]["result"] = json!("skipped");
    cancelled["finish"]["result"] = json!("skipped");
    cache.finish(1, cancelled, "cancelled");
    let mut skipped = cache_jobs();
    skipped["finish"]["result"] = json!("skipped");
    cache.finish(1, skipped, "failure");
}

fn truth_conclusions(truth: &Tracker) {
    let mut jobs = truth_jobs();
    jobs["build"]["outputs"] = json!({"existing":"release"});
    truth.finish(1, jobs.clone(), "success");
    jobs["publish"]["result"] = json!("skipped");
    truth.finish(2, jobs, "failure");
    let mut paired = truth_jobs();
    paired["pin"]["outputs"]["older"] = json!(OLD);
    paired["older-build"]["result"] = json!("success");
    paired["older-publish"]["result"] = json!("success");
    truth.finish(3, paired.clone(), "success");
    paired["build"]["result"] = json!("skipped");
    paired["publish"]["result"] = json!("skipped");
    for (attempt, result) in [(4, "cancelled"), (5, "failure")] {
        paired["older-publish"]["result"] = json!(result);
        truth.finish(attempt, paired.clone(), result);
    }
}

fn deployment(id: u64, run: u64, source: &str, creator: &str, description: &str) -> Value {
    json!({"id":id,"node_id":format!("D{id}"),"sha":source,"creator":{"login":creator},
           "description":description,"payload":{"workflow_run_id":run,"run_attempt":1}})
}

fn actual(wf: Workflow, run: u64, attempt: u64, conclusion: &str) -> Value {
    json!({"id":run,"run_attempt":attempt,"name":wf.name,"path":wf.file,
           "head_branch":"dev","head_repository":{"full_name":REPO},"head_sha":SOURCE,
           "event":wf.event,"status":"completed","conclusion":conclusion})
}

fn pin_handoff(tracker: &Tracker, mut jobs: Value, description: &str) {
    let old = deployment(9, 99, OLD, BOT, description);
    save("deployments", json!([old]));
    save("status-9", json!([{"state":"success"}]));
    tracker.start(1);
    assert_eq!(
        rows("writes"),
        [
            tracker.create(CURRENT, 1, SOURCE, description),
            tracker.status(1001, CURRENT, 1, "in_progress")
        ]
    );

    // Finish initially sees only the previous run. It must find the deployment
    // created by start before it may record the outcome.
    jobs["pin"]["outputs"]["deployment_attempt"] = json!("1");
    fs::File::create("visibility-lag").unwrap();
    let calls = tracker.run(1, Some(&jobs), &[], 0);
    assert_eq!(
        rows("writes"),
        [tracker.status(1001, CURRENT, 1, "success")]
    );
    assert_eq!(calls.matches("deployments?environment=").count(), 2);

    // A failed-jobs-only rerun inherits attempt one's pin but owns a new deployment.
    tracker.run(2, Some(&jobs), &[], 0);
    assert_eq!(
        rows("writes"),
        [
            tracker.create(CURRENT, 2, SOURCE, description),
            tracker.status(1002, CURRENT, 2, "success")
        ]
    );
    jobs["pin"]["outputs"]["deployment_attempt"] = json!("");
    tracker.run(3, Some(&jobs), &[], 0);
    assert_eq!(
        rows("writes"),
        [
            tracker.create(CURRENT, 3, SOURCE, description),
            tracker.status(1003, CURRENT, 3, "success")
        ]
    );

    // A current marker can also mean start failed before returning an ID.
    // Exhaust the read budget without inferring that a new allocation is safe.
    jobs["pin"]["outputs"]["deployment_attempt"] = json!("4");
    let calls = tracker.run(4, Some(&jobs), &[], 1);
    assert_eq!(calls.matches("deployments?environment=").count(), 4);
    assert_eq!(calls.lines().count(), 4);
    assert!(rows("writes").is_empty());

    for invalid in [
        json!("0"),
        json!("01"),
        json!("+1"),
        json!("1 "),
        json!("１"),
        json!("2"),
        json!("9007199254740992"),
        json!(1),
        Value::Null,
    ] {
        jobs["pin"]["outputs"]["deployment_attempt"] = invalid;
        tracker.reject(Some(&jobs), &[]);
    }
}

fn lifecycle(cache: &Tracker) {
    // The mock server commits the allocation, loses its reply and returns a stale first read.
    fs::File::create("lost-response").unwrap();
    fs::File::create("visibility-lag").unwrap();
    let calls = cache.start(1);
    assert_eq!(calls.matches("deployments?environment=").count(), 3);
    assert_eq!(
        rows("writes"),
        [
            cache.create(CURRENT, 1, SOURCE, WRITER),
            cache.status(1000, CURRENT, 1, "in_progress")
        ]
    );
    for event in ["schedule", "workflow_dispatch"] {
        cache.run(1, None, &[("GITHUB_EVENT_NAME", event)], 0);
        assert!(rows("writes").is_empty());
    }

    // A cancelled run can lose its finalizer. Only the older attempt is reconciled.
    save(
        &format!("attempt-{CURRENT}-1"),
        actual(CACHE, CURRENT, 1, "cancelled"),
    );
    save(
        &format!("r{CURRENT}"),
        json!({"databaseId":CURRENT,"runAttempt":2}),
    );
    cache.start(2);
    assert_eq!(
        rows("writes"),
        [
            cache.create(CURRENT, 2, SOURCE, WRITER),
            cache.status(1001, CURRENT, 2, "in_progress"),
            cache.status(1000, CURRENT, 1, "cancelled")
        ]
    );
    // A status write can also commit before the connection is reset. A stale
    // listing cannot authorize a replacement for a previously observed deployment.
    fs::File::create("lost-status").unwrap();
    let calls = cache.run(2, Some(&cache_jobs()), &[], 0);
    assert_eq!(calls.matches("deployments?environment=").count(), 3);
    assert_eq!(rows("writes"), [cache.status(1001, CURRENT, 2, "success")]);
    cache.run(2, Some(&cache_jobs()), &[], 0);
    assert!(rows("writes").is_empty());
    cache.start(2);
    assert!(rows("writes").is_empty());
    cache.run(2, Some(&cache_jobs()), &[("RELEASE_SOURCE", OLD)], 1);
    assert!(rows("writes").is_empty());
}

fn conflicting_history(cache: &Tracker) {
    let row = deployment(1, CURRENT, SOURCE, BOT, WRITER);
    for (attempt, source, description) in [
        (1, SOURCE, WRITER),
        (2, OLD, WRITER),
        (2, SOURCE, CACHE.name),
    ] {
        let mut other = deployment(2, CURRENT, source, BOT, description);
        other["payload"]["run_attempt"] = json!(attempt);
        let mut history = vec![row.clone()];
        history.resize(100, deployment(500, 101, OLD, "unrelated", WRITER));
        history.push(other);
        save("deployments", Value::Array(history));
        cache.run(1, None, &[], 1);
        assert!(rows("writes").is_empty());
    }
    for fault in ["wrong-sha", "invalid-create"] {
        save("deployments", json!([]));
        fs::File::create(fault).unwrap();
        let calls = cache.run(1, None, &[], 1);
        assert_eq!(calls.lines().count(), 2);
        assert_eq!(rows("writes"), [cache.create(CURRENT, 1, SOURCE, WRITER)]);
    }
}

fn interrupted_body(cache: &Tracker, failure: &str, finish: bool) {
    let mut jobs = cache_jobs();
    if finish {
        cache.start(1);
        jobs["pin"]["outputs"]["deployment_attempt"] = json!("1");
    }
    fs::File::create(failure).unwrap();
    let now = Instant::now();
    let calls = cache.run(1, finish.then_some(&jobs), &[], 0);
    assert!(
        now.elapsed() >= Duration::from_secs(1),
        "no backoff on {failure}"
    );
    assert_eq!(
        calls.matches("deployments?environment=").count(),
        2,
        "{calls}"
    );
    assert_eq!(rows("deployments").len(), 1);
    if finish {
        assert_eq!(rows("writes"), [cache.status(1000, CURRENT, 1, "success")]);
    } else {
        assert_eq!(
            rows("writes"),
            [
                cache.create(CURRENT, 1, SOURCE, WRITER),
                cache.status(1000, CURRENT, 1, "in_progress")
            ]
        );
    }
}

fn rate_limits(truth: &Tracker) {
    for fault in [
        "forbidden",
        "beyond-deadline",
        "forbidden-reset",
        "invalid-list",
        "failed-list",
    ] {
        fs::File::create(fault).unwrap();
        assert_eq!(truth.run(1, None, &[], 1).lines().count(), 1);
        assert!(rows("writes").is_empty());
    }
    fs::File::create("limited").unwrap();
    assert_eq!(
        truth.start(1).matches("deployments?environment=").count(),
        2
    );
    assert_eq!(
        rows("writes"),
        [
            truth.create(CURRENT, 1, SOURCE, TRUTH.name),
            truth.status(1000, CURRENT, 1, "in_progress")
        ]
    );
}

fn paged_history(cache: &Tracker) {
    let mut list = Vec::new();
    for n in 1..=50 {
        list.push(deployment(n, 200 + n, OLD, BOT, WRITER));
        save(&format!("status-{n}"), json!([{"state":"inactive"}]));
        // A familiar creator with another observer's description is not an owner.
        list.push(deployment(100 + n, 300 + n, OLD, "loning", WRITER));
    }
    list.push(deployment(501, 17, OLD, BOT, WRITER));
    list.push(deployment(502, CURRENT, SOURCE, BOT, WRITER));
    save("deployments", Value::Array(list));
    save("attempt-17-1", actual(CACHE, 17, 1, "failure"));
    fs::File::create("defer").unwrap();
    cache.start(1);
    assert_eq!(
        rows("writes"),
        [cache.status(502, CURRENT, 1, "in_progress")]
    );
    let calls = cache.start(1);
    assert!(calls.contains("per_page=100&page=2"));
    assert_eq!(rows("writes"), [cache.status(501, 17, 1, "failure")]);
    let batches = rows("batches");
    assert_eq!(batches.len(), 2);
    assert_eq!(calls.matches("/actions/runs/").count(), 1);
    assert_eq!(calls.matches("/statuses?per_page=1").count(), 1);
    assert_eq!(
        batches
            .iter()
            .map(|batch| batch.as_object().unwrap().len())
            .sum::<usize>(),
        104
    );
    for n in 1..=50 {
        assert_eq!(
            batches
                .iter()
                .filter(|batch| batch.get(format!("r{}", 200 + n)).is_some()
                    && batch.get(format!("d{n}")).is_some())
                .count(),
            1
        );
        assert!(
            batches
                .iter()
                .all(|batch| batch.get(format!("r{}", 300 + n)).is_none())
        );
    }
}

fn independent_runs(cache: &Tracker, failure: &str) {
    // The older run needs a deployment. The newer one only needs its
    // cancelled attempt closed, even if the older run cannot be repaired.
    save(
        "deployments",
        json!([
            deployment(30, CURRENT, SOURCE, BOT, WRITER),
            deployment(10, 100, OLD, BOT, WRITER)
        ]),
    );
    save("status-30", json!([{"state":"in_progress"}]));
    save("status-10", json!([{"state":"success"}]));
    for run in [100, CURRENT] {
        save(&format!("r{run}"), json!({"databaseId":run,"runAttempt":2}));
    }
    save(
        &format!("attempt-{CURRENT}-1"),
        actual(CACHE, CURRENT, 1, "cancelled"),
    );
    save("attempt-100-2", actual(CACHE, 100, 2, "success"));
    save(
        "jobs-100-2",
        json!([{"name":"publish / coordinate","run_id":100,
                             "run_attempt":2,"runner_id":87}]),
    );

    fs::File::create(failure).unwrap();
    let calls = cache.start(2);
    let writes = rows("writes");
    let current = cache.create(CURRENT, 2, SOURCE, WRITER);
    let opened = cache.status(1002, CURRENT, 2, "in_progress");
    let closed = cache.status(30, CURRENT, 1, "cancelled");
    let retry = cache.create(100, 2, OLD, WRITER);
    assert!(writes.starts_with(&[current, opened]));
    assert!(
        writes.contains(&closed),
        "{failure} blocked recovery: {calls} {writes:?}"
    );
    let rejected = failure == "create-422";
    assert_eq!(writes.contains(&retry), rejected);
    assert_eq!(writes.len(), 3 + usize::from(rejected));

    cache.start(2);
    assert_eq!(
        rows("writes"),
        [retry, cache.status(1003, 100, 2, "success")]
    );
    cache.start(2);
    assert!(rows("writes").is_empty());
}

fn job(name: &str) -> Value {
    json!({"name":name,"run_id":61,"run_attempt":2,"runner_id":87})
}

fn recover_missing(
    tracker: &Tracker,
    creator: &str,
    description: &str,
    expected: &str,
    work: &str,
) {
    let wf = tracker.workflow;
    let current = if wf.name == CACHE.name {
        WRITER
    } else {
        TRUTH.name
    };
    save(
        "deployments",
        json!([
            deployment(10, 61, OLD, creator, description),
            deployment(20, CURRENT, SOURCE, BOT, current)
        ]),
    );
    save("status-10", json!([{"state":"success"}]));
    save("status-20", json!([{"state":"in_progress"}]));
    save("r61", json!({"databaseId":61,"runAttempt":2}));
    let mut run = actual(wf, 61, 2, "success");
    run["event"] = json!("workflow_dispatch");
    save("attempt-61-2", run);

    let mut jobs = vec![
        job("publish / pin"),
        job("publish / deployment / status"),
        job("writer / publish / coordinate"),
        job("unrelated"),
    ];
    jobs.push(job(if wf.name == CACHE.name {
        "publish"
    } else {
        "publish / coordinate"
    }));
    jobs.push(json!({"name":work,"run_attempt":1,"runner_id":87}));
    jobs.push(json!({"name":work,"run_attempt":2,"runner_id":0}));
    jobs.push(json!({"name":work,"run_id":62,"run_attempt":2,"runner_id":87}));
    save("jobs-61-2", json!(jobs));
    let calls = tracker.start(1);
    assert!(calls.contains("/attempts/2/jobs?per_page=100"));
    assert!(rows("writes").is_empty());

    jobs.resize(100, job("publish / pin"));
    jobs.push(job(work));
    save("jobs-61-2", json!(jobs));
    // A historical create can also commit before its response is lost.
    let lost = description == WRITER;
    if lost {
        fs::File::create("lost-response").unwrap();
    }
    let calls = tracker.start(1);
    assert!(calls.contains("/attempts/2/jobs?per_page=100&page=2"));
    let create = tracker.create(61, 2, OLD, expected);
    let status = tracker.status(1002, 61, 2, "success");
    if lost {
        assert_eq!(rows("writes"), [create]);
        tracker.start(1);
        assert_eq!(rows("writes"), [status]);
    } else {
        assert_eq!(rows("writes"), [create, status]);
    }
    tracker.start(1);
    assert!(rows("writes").is_empty());
}

fn reject_untrusted_attempts(truth: &Tracker) {
    let mut list = vec![
        deployment(10, CURRENT, SOURCE, BOT, TRUTH.name),
        deployment(11, 11, OLD, BOT, TRUTH.name),
    ];
    save("r11", json!({"databaseId":12,"runAttempt":1}));
    save("status-10", json!([{"state":"success"}]));
    for (n, (field, value)) in [
        ("head_repository", json!({"full_name":"fork/trureturing"})),
        ("path", json!(CACHE.file)),
        ("event", json!("push")),
        ("name", json!(CACHE.name)),
        ("head_branch", json!("feature")),
        ("status", json!("in_progress")),
        ("conclusion", Value::Null),
        ("id", json!(99)),
        ("run_attempt", json!(3)),
    ]
    .into_iter()
    .enumerate()
    {
        let run = 100 + n as u64;
        list.push(deployment(run, run, OLD, BOT, TRUTH.name));
        let mut observation = actual(TRUTH, run, 1, "success");
        observation[field] = value;
        save(&format!("attempt-{run}-1"), observation);
    }
    save("deployments", Value::Array(list));
    let calls = truth.start(1);
    assert_eq!(calls.matches("/attempts/1").count(), 9);
    assert!(rows("writes").is_empty());
}

const CLEANUP_REPOSITORY: &str = "example/library";
const CLEANUP_REF: &str = "refs/heads/trunk";
const CLEANUP_WORKFLOW: &str = "release.yml";
const CLEANUP_JOB: &str = "cleanup";
const CLEANUP_CONFIG: [(&str, &str); 4] = [
    ("RELEASE_UPLOAD_REPOSITORY", CLEANUP_REPOSITORY),
    ("RELEASE_UPLOAD_REF", CLEANUP_REF),
    ("RELEASE_UPLOAD_WORKFLOW", CLEANUP_WORKFLOW),
    ("RELEASE_UPLOAD_JOB", CLEANUP_JOB),
];
const CLEANUP_REQUESTS: &str = "cleanup-requests";
const CLEANUP_ASSET: &str = "cleanup-asset";
const PAGINATE: &[&str] = &["--paginate", "--slurp"];
const RELEASE_QUERY: &str = "query=
query($owner:String!, $repo:String!, $endCursor:String) {
  repository(owner:$owner, name:$repo) {
    releases(first:100, after:$endCursor, orderBy:{field:CREATED_AT,direction:ASC}) {
      nodes { databaseId updatedAt }
      pageInfo { hasNextPage endCursor }
    }
  }
}
";

fn cleanup_gh_error(code: u16, message: &str) -> ! {
    eprintln!("gh: {message} (HTTP {code})");
    process::exit(1);
}

fn cleanup_gh(args: &[&str]) {
    let mut requests = rows(CLEANUP_REQUESTS);
    assert!(!requests.is_empty(), "unexpected cleanup request: {args:?}");
    let request = requests.remove(0);
    assert_eq!(json!(args), request["args"], "out of order cleanup request");
    save(CLEANUP_REQUESTS, Value::Array(requests));

    let reply = &request["reply"];
    match reply.as_str() {
        Some("missing") => cleanup_gh_error(404, "Not Found"),
        Some("denied") => cleanup_gh_error(403, DIAGNOSTIC),
        Some("asset") => match args {
            ["api", _] if Path::new(CLEANUP_ASSET).exists() => {
                println!("{}", read(CLEANUP_ASSET));
            }
            ["api", _] => cleanup_gh_error(404, "Not Found"),
            ["api", _, "--method", "DELETE"] => {
                fs::remove_file(CLEANUP_ASSET).unwrap();
                // Without --include, gh prints nothing for HTTP 204 and exits successfully.
            }
            _ => panic!("unexpected asset request: {args:?}"),
        },
        Some(other) => panic!("unknown cleanup mock reply: {other}"),
        None => println!("{reply}"),
    }
}

fn cleanup_releases(ids: &[u64]) -> Value {
    let nodes: Vec<_> = ids
        .iter()
        .map(|id| json!({"databaseId":id,"updatedAt":"2099-01-01T00:00:00Z"}))
        .collect();
    json!({
        "args":["api","graphql","-f",RELEASE_QUERY,"-f","owner=example","-f","repo=library",
            "--paginate","--slurp"],
        "reply":[{"data":{"repository":{"releases":{"nodes":nodes,
            "pageInfo":{"hasNextPage":false,"endCursor":null}}}}}]
    })
}

fn cleanup_request(path: &str, flags: &[&str], reply: Value) -> Value {
    let path = format!("repos/{CLEANUP_REPOSITORY}/{path}");
    let args: Vec<_> = ["api", path.as_str()]
        .into_iter()
        .chain(flags.iter().copied())
        .collect();
    json!({"args":args,"reply":reply})
}

fn cleanup_asset() -> Value {
    json!({
        "id":23,"name":"compiler.tar.gz","state":"starter","digest":null,"size":243488604,
        "uploader":{"login":BOT,"id":41898282},"created_at":"2020-01-01T01:00:00Z",
        "updated_at":"2020-01-01T01:05:00Z"
    })
}

fn cleanup_output(command: &mut Command, code: i32) -> Output {
    let output = command.output().unwrap();
    if let Ok(error) = fs::read_to_string("unexpected") {
        panic!("{command:?}: {error}");
    }
    assert_eq!(output.status.code(), Some(code), "{command:?} {output:?}");
    let remaining = rows(CLEANUP_REQUESTS);
    assert!(
        remaining.is_empty(),
        "unissued cleanup requests: {remaining:?}"
    );
    output
}

fn reject_cleanup(command: &mut Command) {
    let result = cleanup_output(command, 1);
    assert!(
        result.stdout.is_empty() && !result.stderr.is_empty(),
        "{command:?} {result:?}"
    );
    assert!(!Path::new("calls").exists(), "rejected command called gh");
}

fn cleanup_command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.env_clear()
        .env("PATH", env::current_dir().unwrap().join("bin"))
        .envs(CLEANUP_CONFIG)
        .env("GITHUB_REPOSITORY", CLEANUP_REPOSITORY)
        .env("GITHUB_SERVER_URL", "https://github.com")
        .env("GITHUB_REF", CLEANUP_REF)
        .env("GITHUB_REF_PROTECTED", "true")
        .env("GITHUB_JOB", CLEANUP_JOB)
        .env("GITHUB_EVENT_NAME", "schedule")
        .env(
            "GITHUB_WORKFLOW_REF",
            format!("{CLEANUP_REPOSITORY}/.github/workflows/{CLEANUP_WORKFLOW}@{CLEANUP_REF}"),
        )
        .arg("clear-stalled-uploads");
    cmd
}

fn protected_cleanup(exe: &Path) {
    save(CLEANUP_REQUESTS, json!([]));
    reject_cleanup(&mut cleanup_command(exe));
    for (key, _) in CLEANUP_CONFIG {
        reject_cleanup(cleanup_command(exe).arg("--apply").env_remove(key));
        reject_cleanup(cleanup_command(exe).arg("--apply").env(key, ""));
    }
    for (key, value) in [
        ("RELEASE_UPLOAD_REPOSITORY", "other/library"),
        ("RELEASE_UPLOAD_REF", "refs/heads/main"),
        ("RELEASE_UPLOAD_WORKFLOW", "other.yml"),
        ("RELEASE_UPLOAD_WORKFLOW", ".github/workflows/release.yml"),
        ("RELEASE_UPLOAD_JOB", "observe"),
        ("GITHUB_REPOSITORY", "other/library"),
        ("GITHUB_SERVER_URL", "https://example.com"),
        ("GITHUB_REF_PROTECTED", "false"),
        ("GITHUB_REF", "refs/heads/main"),
        (
            "GITHUB_WORKFLOW_REF",
            "other/library/.github/workflows/release.yml@refs/heads/trunk",
        ),
        (
            "GITHUB_WORKFLOW_REF",
            "example/library/.github/workflows/release.yml@refs/heads/main",
        ),
        (
            "GITHUB_WORKFLOW_REF",
            "example/library/.github/workflows/other.yml@refs/heads/trunk",
        ),
        (
            "GITHUB_WORKFLOW_REF",
            "example/library/workflows/release.yml@refs/heads/trunk",
        ),
        ("GITHUB_EVENT_NAME", "workflow_run"),
        ("GITHUB_JOB", "observe"),
    ] {
        reject_cleanup(cleanup_command(exe).arg("--apply").env(key, value));
    }
    reject_cleanup(
        cleanup_command(exe)
            .arg("--apply")
            .env("RELEASE_UPLOAD_WORKFLOW", "nested/release.yml")
            .env(
                "GITHUB_WORKFLOW_REF",
                "example/library/.github/workflows/nested/release.yml@refs/heads/trunk",
            ),
    );

    let mut cmd = cleanup_command(exe);
    cmd.arg("--apply");
    save(
        CLEANUP_REQUESTS,
        json!([
            cleanup_releases(&[7, 8]),
            cleanup_request("releases/7/assets?per_page=100", PAGINATE, json!("missing")),
            cleanup_request("releases/8/assets?per_page=100", PAGINATE, json!("denied")),
        ]),
    );
    let denied = cleanup_output(&mut cmd, 1);
    let diagnostic = String::from_utf8_lossy(&denied.stderr);
    assert!(!diagnostic.contains(DIAGNOSTIC));
    assert!(diagnostic.contains("HTTP 403"));
    assert!(diagnostic.contains(&format!("GET repos/{CLEANUP_REPOSITORY}/releases/8/assets")));
    assert!(denied.stdout.is_empty());

    save(
        CLEANUP_REQUESTS,
        json!([
            cleanup_releases(&[7, 8]),
            cleanup_request("releases/7/assets?per_page=100", PAGINATE, json!("missing")),
            cleanup_request(
                "releases/8/assets?per_page=100",
                PAGINATE,
                json!([[], [cleanup_asset()]])
            ),
            cleanup_request(
                "actions/runs?status=in_progress&per_page=100",
                PAGINATE,
                json!([
                    {"total_count":1,"workflow_runs":[{"id":12,"run_attempt":2,
                        "run_started_at":"2020-01-01T00:00:00Z"}]}
                ])
            ),
            cleanup_request(
                "actions/runs/12/attempts/2/jobs?per_page=100",
                PAGINATE,
                json!([
                    {"total_count":1,"jobs":[{"id":88,"status":"in_progress",
                        "started_at":"2020-01-01T00:01:00Z"}]}
                ])
            ),
        ]),
    );
    let result = cleanup_output(&mut cmd, 0);
    assert!(result.stderr.is_empty(), "{result:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap(),
        json!({"releases":2,"reservations":0,"apply":true})
    );
}

fn packaged_cleanup(exe: &Path) {
    let asset = cleanup_asset();
    save(CLEANUP_ASSET, asset.clone());
    save(
        CLEANUP_REQUESTS,
        json!([
            cleanup_releases(&[8]),
            cleanup_request(
                "releases/8/assets?per_page=100",
                PAGINATE,
                json!([[], [asset]])
            ),
            cleanup_request(
                "actions/runs?status=in_progress&per_page=100",
                PAGINATE,
                json!([{"total_count":0,"workflow_runs":[]}])
            ),
            cleanup_request(
                "releases/8",
                &[],
                json!({"id":8,"immutable":false,"tag_name":"v1"})
            ),
            cleanup_request("releases/assets/23", &[], json!("asset")),
            cleanup_request(
                "releases/assets/23",
                &["--method", "DELETE"],
                json!("asset")
            ),
            cleanup_request("releases/assets/23", &[], json!("asset")),
        ]),
    );
    let result = cleanup_output(cleanup_command(exe).arg("--apply"), 0);
    assert!(result.stderr.is_empty(), "{result:?}");
    assert!(!Path::new(CLEANUP_ASSET).exists());
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout.ends_with('\n'));
    let lines: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines,
        [
            json!({"result":"cleared","release":8,"tag":"v1","asset":23,
                "name":"compiler.tar.gz","size":243488604,"updated":"2020-01-01T01:05:00Z"}),
            json!({"releases":1,"reservations":1,"apply":true}),
        ]
    );
}

fn exercise(package: &Path) {
    assert!(package.is_absolute());
    let exe = package.to_path_buf();
    assert!(exe.is_file(), "missing {}", exe.display());
    scenario("protected-cleanup", || protected_cleanup(package));
    let cache = Tracker {
        exe: exe.clone(),
        workflow: CACHE,
    };
    let truth = Tracker {
        exe,
        workflow: TRUTH,
    };
    scenario("cache-pin-handoff", || {
        pin_handoff(&cache, cache_jobs(), WRITER)
    });
    scenario("truth-pin-handoff", || {
        pin_handoff(&truth, truth_jobs(), TRUTH.name)
    });
    for (name, failure, finish) in [
        ("partial-status", "partial-status", true),
        ("partial-create", "partial-create", false),
        ("partial-list-start", "partial-list", false),
        ("partial-list-finish", "partial-list", true),
    ] {
        scenario(name, || interrupted_body(&cache, failure, finish));
    }
    for failure in ["create-422", "attempt-404", "jobs-503"] {
        scenario(failure, || independent_runs(&cache, failure));
    }
    scenario("protected-publisher", || publisher_identity(&cache, &truth));
    scenario("cache-finish", || cache_conclusions(&cache));
    scenario("truth-finish", || truth_conclusions(&truth));
    scenario("lost-create-and-rerun", || lifecycle(&cache));
    scenario("conflicting-source-or-observer", || {
        conflicting_history(&cache)
    });
    scenario("rate-limits", || rate_limits(&truth));
    scenario("deferred-paged-history", || paged_history(&cache));
    scenario("untrusted-attempts", || reject_untrusted_attempts(&truth));
    scenario("cache-legacy", || {
        recover_missing(&cache, "loning", LEGACY, CACHE.name, "publish / coordinate")
    });
    scenario("cache-original", || {
        recover_missing(&cache, BOT, CACHE.name, CACHE.name, "publish / plan")
    });
    scenario("cache-writer-v2", || {
        recover_missing(
            &cache,
            BOT,
            WRITER,
            WRITER,
            "publish / finish / verify / recover",
        )
    });
    scenario("truth-dispatch", || {
        recover_missing(&truth, BOT, TRUTH.name, TRUTH.name, "older-publish")
    });
}

fn main() {
    let argv: Vec<_> = env::args().collect();
    let args: Vec<_> = argv[1..].iter().map(String::as_str).collect();
    if Path::new(&argv[0]).file_name().unwrap() == "gh" {
        return gh(&args);
    }
    match args.as_slice() {
        [] => exercise(Path::new(env!(
            "CARGO_BIN_EXE_trureturing-release-deployment"
        ))),
        ["--package", package] => {
            let package = Path::new(package);
            exercise(package);
            scenario("packaged-cleanup", || packaged_cleanup(package));
        }
        _ => panic!("expected --package ABSOLUTE_PATH"),
    }
}
