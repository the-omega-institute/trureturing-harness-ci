//! Run only the built Rust command in a private checkout without tools or Git.
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const PROJECT: &str = "tools/tests/StrataLint.RepositoryConfiguration.Tests/StrataLint.RepositoryConfiguration.Tests.csproj";
const POLICY: &str = "FullyQualifiedName~RealRepositoryPolicyHasCanonicalSnapshotFixedPoint";
const ROUTE: &str = "FullyQualifiedName=StrataLint.RepositoryConfiguration.Tests.RepositoryRouteTests.RealRepositoryRoutesPreserveChronicleAndPaperContracts";
const ROOT: &str = r#"schema_version=6
include=["FILEMAP.a.toml"]
residence_policy={case_id="X",desired="x",known_violation_count=0,status="x"}
evidence.artifact_kinds.txt={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#;
const DOMAINS: &str = "domains:\n  A:\n    stratum: S2\n    definition: text\n";
const FRAGMENT: &str = "Meta/FILEMAP.a.toml";
const FULL_HASH: &str = "bb5de87c8920d33c2bd9d85d62eb7173c46a842c3753662be34ee86cace59135";
const POLICY_HASH: &str = "967e35f76cd02736ba0921d364086816a0a477b8c8022e2b5256ec745faa0cfb";

fn fragment(pattern: &str) -> String {
    format!(
        r#"schema_version=6
files=[{{pattern="{pattern}",kind="truth",admission_plane="content",produced_by="none",consumed_by=["Lean"],verified_by=["lean-build"],artifact_id="none",runtime_disposition="committed-source"}}]
"#
    )
}

fn call(dir: &Path, filter: &str, code: i32, total: usize, failures: usize) -> String {
    let results = dir.join("retained results");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_trureturing-admission"));
    cmd.current_dir(dir)
        .env_clear()
        .env("TEST_RESULTS_DIRECTORY", &results)
        .args(["project-test", PROJECT])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if !filter.is_empty() {
        cmd.args(["--filter", filter]);
    }
    let before = fs::read_dir(&results)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    let mut child = cmd.spawn().unwrap();
    if child
        .wait_timeout(Duration::from_secs(15))
        .unwrap()
        .is_none()
    {
        let _ = child.kill();
        child.wait().unwrap();
        panic!("test command stalled for {filter}");
    }
    let out = child.wait_with_output().unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(code), "{filter} {error}");
    let next = fs::read_dir(&results)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| !before.contains(p))
        .collect::<Vec<_>>();
    assert_eq!(next.len(), 1);
    let xml = fs::read_to_string(next[0].join("canonical.trx")).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let mut rows = Vec::new();
    let mut methods = std::collections::BTreeSet::new();
    for r in doc
        .descendants()
        .filter(|n| n.tag_name().name() == "UnitTestResult")
    {
        let d = doc
            .descendants()
            .find(|n| {
                n.tag_name().name() == "UnitTest" && n.attribute("id") == r.attribute("testId")
            })
            .unwrap();
        let m = d
            .children()
            .find(|n| n.tag_name().name() == "TestMethod")
            .unwrap();
        methods.insert((
            m.attribute("className").unwrap(),
            m.attribute("name").unwrap(),
        ));
        let file = Path::new(m.attribute("codeBase").unwrap())
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        assert!(file.eq_ignore_ascii_case(d.attribute("storage").unwrap()));
        rows.push([
            file,
            r.attribute("testName").unwrap(),
            r.attribute("outcome").unwrap(),
        ]);
    }
    assert_eq!(rows.len(), total);
    assert_eq!(rows.iter().filter(|r| r[2] == "Failed").count(), failures);
    assert_eq!(
        rows.iter().filter(|r| r[2] == "Passed").count(),
        total - failures
    );
    if code == 0 {
        assert!(error.is_empty());
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!(
                "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly=StrataLint.RepositoryConfiguration.Tests evidence=trx executed={}\n",
                methods.len()
            )
        );
        rows.sort();
        let digest: String = Sha256::digest(serde_json::to_vec(&rows).unwrap())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if filter.is_empty() {
            assert_eq!(digest, FULL_HASH);
        }
        if filter == POLICY {
            assert_eq!(digest, POLICY_HASH);
        }
    } else {
        assert!(out.stdout.is_empty());
        assert!(!error.is_empty());
    }
    error
}

fn main() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("Meta")).unwrap();
    fs::create_dir(dir.join("retained results")).unwrap();
    let write = |path: &str, text: &str| fs::write(dir.join(path), text).unwrap();
    let domains = "Meta/domains.yaml";
    let root = "Meta/FILEMAP.toml";
    write(root, ROOT);
    write(FRAGMENT, &fragment("A"));
    write("Meta/FILEMAP.unused.toml", "invalid");
    write(domains, DOMAINS);
    call(dir, "", 0, 4, 0);
    call(dir, POLICY, 0, 1, 0);
    call(dir, ROUTE, 0, 3, 0);
    call(dir, "DisplayName~manifest.sha256", 0, 1, 0);
    call(
        dir,
        "FullyQualifiedName~Snapshot|DisplayName~frozen",
        0,
        2,
        0,
    );
    assert!(
        call(dir, "FullyQualifiedName~manifest.sha256", 2, 0, 0).contains("executed zero tests")
    );
    write(domains, "[invalid YAML");
    call(dir, POLICY, 1, 1, 1);
    call(dir, "", 1, 4, 4);
    call(dir, "missing", 2, 0, 0);
    write(domains, &format!("# semantic equivalent\n{DOMAINS}"));
    call(dir, POLICY, 1, 1, 1);
    call(dir, ROUTE, 0, 3, 0);
    write(domains, DOMAINS);
    // A noncanonical spelling alone changes the snapshot, not the route model.
    let flow = |value: &str| format!("domains: {{A: {{stratum: S2, definition: {value}}}}}\n");
    for text in [
        DOMAINS.replacen('\n', "\u{85}", 1),
        DOMAINS.replacen('\n', "\u{2028}", 1),
        DOMAINS.replacen('\n', "\u{2029}", 1),
        DOMAINS.replace("text", "'text'#header"),
        DOMAINS.replace("text", "'text' #header"),
        flow("\"text\" # suffix\n  "),
        flow("'text'#suffix\n  "),
        flow("'| text'"),
        flow("text | more"),
        flow("\"> text\""),
        flow("-value"),
        flow("?value"),
        DOMAINS.replacen("domains:", "? domains\n:", 1),
        DOMAINS.replacen("domains:", "?\n  domains\n:", 1),
        DOMAINS.replace("    stratum:", "    ?\n      stratum\n    :"),
        DOMAINS.replace("text", "\",value\" # valid comment"),
        DOMAINS.replace("text", "'? extra'"),
    ] {
        write(domains, &text);
        call(dir, "", 1, 4, 1);
        call(dir, ROUTE, 0, 3, 0);
    }
    for text in [
        DOMAINS.replace("text", ",value"),
        DOMAINS.replace("text", "]value"),
        DOMAINS.replace("text", "}value"),
        DOMAINS.replace("text", "? extra"),
        DOMAINS.replace("text", "\"value\"#comment"),
        DOMAINS.replace("text", "value\u{85}    extra"),
        DOMAINS.replace("text", "X\u{2028}    Products"),
        DOMAINS.replace("text", "X\u{2029}    Products"),
        flow("| text"),
        flow("> text"),
        flow("- text"),
        flow("? text"),
        flow("\"text\"#suffix\n  "),
        format!("--- {DOMAINS}"),
        format!("{DOMAINS}? extra\n"),
        format!("{DOMAINS}    ? extra\n"),
        format!("{DOMAINS}? extra\n...\n"),
    ] {
        write(domains, &text);
        call(dir, "", 1, 4, 4);
        call(dir, ROUTE, 1, 3, 3);
    }
    // A single successful route must not conceal a policy load failure.
    for (source, valid) in [
        (DOMAINS.replace("text", "one # end\n    \t# note"), false),
        (DOMAINS.replace("text", "one # end\n     \t# note"), true),
        (DOMAINS.replace("text", "\"one\"\n    \t"), false),
        (DOMAINS.replace("text", "'one'\n   \t# note"), true),
        (DOMAINS.replace("text", "'one'\n  \t# note"), false),
        (DOMAINS.replace("S2", "'S2'\n   \t# note"), false),
        (DOMAINS.replace("S2", "'S2'\n     \t# note"), true),
        (
            "domains:\n  A: {stratum: S2, definition: one\n  \ttwo}\n".to_owned(),
            false,
        ),
        (
            "domains:\n  A: {stratum: S2, definition: one\n   \ttwo}\n".to_owned(),
            true,
        ),
        (flow("one\n\t, "), false),
        (flow("one\ttwo"), true),
        (flow("'one'\n\t, "), true),
        (DOMAINS.replace("text", "one\n    \ttwo"), false),
        (DOMAINS.replace("text", "one\n     \ttwo"), true),
        (flow("-"), false),
        (flow("-, "), false),
        (flow("-- text"), true),
        (flow("-value"), true),
        (flow("?"), true),
        (flow("?, "), true),
        (flow("first # comment\n  second"), false),
        (flow("first # comment\n  "), true),
        (flow("first\u{2028}second"), false),
        (flow("first\u{2028}  second"), true),
        (DOMAINS.replace("text", "\"hello\n    world\""), false),
        (DOMAINS.replace("text", "\"hello\u{2028}    world\""), false),
        (
            DOMAINS.replace("text", "\"hello\u{2028}      world\""),
            true,
        ),
        (DOMAINS.replace("text", "'hello\u{2028}    world'"), true),
    ] {
        write(domains, &source);
        call(dir, "", 1, 4, if valid { 1 } else { 4 });
        for (filter, rows) in [(ROUTE, 3), ("DisplayName~manifest.sha256", 1)] {
            call(
                dir,
                filter,
                i32::from(!valid),
                rows,
                if valid { 0 } else { rows },
            );
        }
    }
    write(domains, DOMAINS);
    let meta = dir.join("Meta");
    let original = fs::metadata(&meta).unwrap().permissions();
    fs::set_permissions(&meta, fs::Permissions::from_mode(0o111)).unwrap();
    call(dir, "", 0, 4, 0);
    fs::set_permissions(&meta, original).unwrap();
    let moved = dir.join("moved");
    fs::rename(&meta, &moved).unwrap();
    symlink("moved", &meta).unwrap();
    call(dir, "", 1, 4, 4);
    fs::remove_file(&meta).unwrap();
    fs::rename(moved, &meta).unwrap();
    call(dir, "", 0, 4, 0);
    for (pattern, bad) in [
        ("Chronicle/**/*.md", 1),
        ("Papers/recipes/D5-P001.yaml", 1),
        ("Papers/**", 2),
        ("**", 3),
    ] {
        write(FRAGMENT, &fragment(pattern));
        assert!(call(dir, "", 1, 4, bad).contains("route contract"));
        call(dir, POLICY, 0, 1, 0);
    }
    for bad in [
        "schema_version=6\n",
        &fragment("A").replace("=6", "=5"),
        &fragment("A").replace("=6", "=6\r"),
    ] {
        write(FRAGMENT, bad);
        call(dir, "", 1, 4, 4);
    }
    let path = dir.join(FRAGMENT);
    fs::remove_file(&path).unwrap();
    call(dir, "", 1, 4, 4);
    write("Meta/saved", &fragment("A"));
    symlink("saved", &path).unwrap();
    call(dir, "", 1, 4, 4);
    fs::remove_file(&path).unwrap();
    rustix::fs::mkfifoat(rustix::fs::CWD, &path, rustix::fs::Mode::RUSR).unwrap();
    call(dir, POLICY, 1, 1, 1);
    fs::remove_file(&path).unwrap();
    write(FRAGMENT, &fragment("A"));
    write(root, &ROOT.replace("FILEMAP.a.toml", "../other"));
    call(dir, "", 1, 4, 4);
    write(root, ROOT);
    call(dir, "", 0, 4, 0);
}
