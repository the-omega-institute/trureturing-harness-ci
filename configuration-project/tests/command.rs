//! Exercise the consumer entry with no source tree or other tool on PATH.
use std::{collections::BTreeSet, fs, path::Path, process::Command};

const ID: &str = "StrataLint.Configuration.Tests";
const PROJECT: &str =
    "tools/tests/StrataLint.Configuration.Tests/StrataLint.Configuration.Tests.csproj";

fn command(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_trureturing-admission"));
    cmd.current_dir(root)
        .env("PATH", root.join("empty"))
        .env("TEST_RESULTS_DIRECTORY", root.join("reports"))
        .arg("project-test");
    cmd
}

fn selection(root: &Path, filter: &str, rows: usize, methods: usize) {
    let files = || {
        fs::read_dir(root.join("reports"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<BTreeSet<_>>()
    };
    let before = files();
    let mut cmd = command(root);
    cmd.arg(PROJECT);
    if !filter.is_empty() {
        cmd.args(["--filter", filter]);
    }
    let result = cmd.output().unwrap();
    assert_eq!(
        result.status.code(),
        Some(if rows == 0 { 2 } else { 0 }),
        "{filter}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let files = files();
    assert!(before.is_subset(&files));
    let mut added = files.difference(&before);
    let path = added.next().unwrap().join("canonical.trx");
    assert_eq!(added.count(), 0);
    let xml = fs::read_to_string(path).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for row in doc
        .descendants()
        .filter(|n| n.has_tag_name("UnitTestResult"))
    {
        assert_eq!(row.attribute("outcome"), Some("Passed"));
        assert!(ids.insert(row.attribute("testId").unwrap()));
        let name = row.attribute("testName").unwrap();
        assert!(name.starts_with(ID));
        names.insert(name.split('(').next().unwrap());
    }
    assert_eq!(ids.len(), rows);
    assert_eq!(names.len(), methods);
    if rows == 0 {
        assert!(result.stdout.is_empty());
    } else {
        assert_eq!(
            String::from_utf8(result.stdout).unwrap().trim(),
            format!(
                "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={ID} evidence=trx executed={methods}"
            )
        );
    }
}

fn main() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("reports")).unwrap();
    fs::create_dir(root.join("Meta")).unwrap();
    // Only RepositoryConfiguration reads the consuming checkout's policy.
    fs::write(root.join("Meta/FILEMAP.toml"), "invalid policy").unwrap();
    fs::write(root.join("Meta/domains.yaml"), "domains: {}").unwrap();
    selection(root, "", 219, 50);
    selection(root, "FullyQualifiedName~RouteSkeletonEmitsEditMe", 1, 1);
    selection(root, "FullyQualifiedName=Documented.Missing.Scenario", 0, 0);
    selection(root, "RepositoryPolicyLoaderTests", 19, 4);
    selection(root, "RouteTests", 41, 14);
    selection(root, "StrictSourcePathTests", 9, 2);
    selection(root, "TypeModelTests", 150, 30);
    selection(
        root,
        "FullyQualifiedName~MakefileIsClosedWorldRegisteredAndBootstrapProtected",
        1,
        1,
    );
    selection(
        root,
        "FullyQualifiedName~BlueprintCompositionRootAllowsOnlyOneDirectProject",
        1,
        1,
    );
    // Two distinct GID arguments truncate to the same VSTest display name.
    selection(root, "DisplayName~TokenDampedSweepC", 2, 1);
    for args in [
        vec!["other.csproj"],
        vec![PROJECT, "--filter", " "],
        vec![PROJECT, "--filter", "("],
    ] {
        let out = command(root).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
    }
    let blocked = root.join("not-a-directory");
    fs::write(&blocked, "keep").unwrap();
    let out = command(root)
        .env("TEST_RESULTS_DIRECTORY", &blocked)
        .arg(PROJECT)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_eq!(fs::read_to_string(blocked).unwrap(), "keep");
    selection(root, "", 219, 50);
}
