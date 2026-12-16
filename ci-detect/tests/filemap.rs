use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Output, Stdio},
};

const ROOT: &str = r#"schema_version = 6
include = ["FILEMAP.docs.toml"]
files = [
 {pattern = "A", kind = "program", admission_plane = "judge", produced_by = "Writer", consumed_by = ["Build"], verified_by = ["Gate"], artifact_id = "none", runtime_disposition = "committed-source"},
]
[residence_policy]
case_id = "Case"
desired = "plain source"
known_violation_count = 0
status = "closed"
[evidence.artifact_kinds.json]
profile = "structured-json"
selectors = ["content"]
path_selectors = ["formal"]
"#;
const INCLUDE: &str = r#"schema_version = 6
[[files]]
pattern = "B"
kind = "generated"
admission_plane = "content"
produced_by = "Writer"
consumed_by = ["Read"]
verified_by = ["Writer"]
artifact_id = "Export"
runtime_disposition = "committed-source"
mode = "100644"
history_requirement = "not-required"
"#;

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
        .arg("filemap-conform")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap()
}
fn query(root: &Path) -> Output {
    run(root, &["--producer-write-set", "Writer"])
}
fn refused(out: Output, reason: &str) {
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(reason),
        "{out:?}"
    );
}

#[test]
fn captured_policy_requires_all_documents_without_checkout_or_links() {
    const DOMAIN: &str = "Meta/domains.yaml";
    const MAIN: &str = "Meta/FILEMAP.toml";
    const PART: &str = "Meta/FILEMAP.docs.toml";
    let documents = [
        (MAIN, ROOT),
        (PART, INCLUDE),
        (
            DOMAIN,
            "domains:\n  Algebra: {stratum: S3, definition: Exterior powers}\n",
        ),
    ];
    let empty = tempfile::tempdir().unwrap();
    let check = |docs: &[(&str, &str)]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .arg("filemap-snapshot-policy")
            .current_dir(empty.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        serde_json::to_writer(
            child.stdin.take().unwrap(),
            &serde_json::json!({"documents": docs}),
        )
        .unwrap();
        child.wait_with_output().unwrap()
    };
    let ok = check(&documents);
    assert!(ok.status.success(), "{ok:?}");
    assert!(ok.stdout.is_empty() && ok.stderr.is_empty());
    for (i, path) in [(0, MAIN), (1, PART), (2, DOMAIN)] {
        let mut missing = documents.to_vec();
        let removed = missing.remove(i);
        refused(check(&missing), path);
        let mut duplicate = documents.to_vec();
        duplicate.push(removed);
        refused(check(&duplicate), "duplicate policy document");
    }
    let mut extra = documents.to_vec();
    extra.push(("Meta/FILEMAP.extra.toml", INCLUDE));
    refused(check(&extra), "undeclared FILEMAP");
    for (i, text, reason) in [
        (0, "schema_version = 6\n", "files or include"),
        (1, "schema_version = 6\n", "included files require"),
        (2, "domains: {}\n", "must not be empty"),
        (2, "domains: {}\ndomains: {}\n", "Duplicate key"),
    ] {
        let mut bad = documents;
        bad[i].1 = text;
        refused(check(&bad), reason);
    }
    let mut bad_entry = documents;
    let unsafe_pattern = INCLUDE.replace("\"B\"", "\"B?\"");
    bad_entry[1].1 = &unsafe_pattern;
    refused(check(&bad_entry), "unsafe FILEMAP pattern");
}

#[test]
fn scope_errors_precede_repository_errors_and_only_findings_get_a_header() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let scope = root.join("scope.json");
    for (body, message) in [
        ("null", "missing filemap inspection scope"),
        (
            "{}",
            "JSON deserialization for type 'StrataLint.FileMap.FileMapInspectionScope' was missing required properties including: 'paths', 'actors'.",
        ),
        (
            r#"{"Paths":[],"actors":false}"#,
            "The JSON property 'Paths' could not be mapped to any .NET member contained in type 'StrataLint.FileMap.FileMapInspectionScope'.",
        ),
        (
            r#"{"paths":[],"actors":false,"actors":true}"#,
            "Duplicate property 'actors' encountered during deserialization of type 'StrataLint.FileMap.FileMapInspectionScope'.",
        ),
        (
            r#"{"paths":[],"actors":false,"inventory":null}"#,
            "The JSON value could not be converted to StrataLint.FileMap.FileMapInspectionScope. Path: $.inventory | LineNumber: 0 | BytePositionInLine: 43.",
        ),
        (
            r#"{"paths":}"#,
            "'}' is an invalid start of a value. Path: $.paths | LineNumber: 0 | BytePositionInLine: 9.",
        ),
    ] {
        fs::write(&scope, body).unwrap();
        let out = run(root, &["--scope", "missing/../scope.json"]);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert_eq!(
            out.stderr,
            format!("INFRASTRUCTURE_FAILURE filemap-conform: {message}\n").as_bytes(),
            "{body}"
        );
    }
    fs::write(&scope, r#"{"paths":[],"actors":false}"#).unwrap();
    refused(run(root, &["--scope", "scope.json"]), "Meta/FILEMAP.toml");

    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/FILEMAP.docs.toml"), INCLUDE).unwrap();
    fs::write(
        root.join("Meta/FILEMAP.toml"),
        ROOT.replace("pattern = \"A\"", "pattern = \"A?\""),
    )
    .unwrap();
    let out = run(root, &["--scope", scope.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    assert_eq!(
        out.stdout,
        b"FILEMAP_SCOPE {\"scope\":\"delta\",\"paths\":0,\"actors\":false,\"inventory\":false}\nFILEMAP-PATTERN-UNSAFE A?: unsafe FILEMAP pattern: A?\n"
    );
}

#[test]
fn validates_both_documents_before_selecting_rows() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let meta = root.join("Meta");
    fs::create_dir(&meta).unwrap();
    fs::write(meta.join("FILEMAP.docs.toml"), INCLUDE).unwrap();
    fs::write(meta.join("FILEMAP.toml"), ROOT).unwrap();
    let out = query(root);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"A\nB\n");
    refused(
        run(root, &["--producer-write-set", "writer"]),
        "no committed write set",
    );
    refused(
        run(
            root,
            &["--scope", "scope", "--producer-write-set", "Writer"],
        ),
        "USAGE",
    );
    for (from, to, reason) in [
        (
            "known_violation_count = 0",
            "known_violation_count = -2",
            "non-negative 32-bit",
        ),
        ("[\"Build\"]", "[\"Build\",\"Build\"]", "case collisions"),
        ("[\"Gate\"]", "[]", "non-empty string array"),
        (
            "structured-json",
            "other-profile",
            "unknown Evidence profile",
        ),
        (
            "schema_version = 6",
            "schema_version = 6\nschema_version = 6",
            "invalid TOML",
        ),
        (
            "include = [\"FILEMAP.docs.toml\"]",
            "include = [\"../outside.toml\"]",
            "include must be a nonempty array",
        ),
        (
            "pattern = \"A\"",
            "pattern = \"A?\"",
            "unsafe FILEMAP pattern",
        ),
        (
            "kind = \"program\"",
            "kind = \"ledger\"",
            "ledger kind requires",
        ),
        ("consumed_by", "unknown_field", "unknown keys"),
    ] {
        fs::write(meta.join("FILEMAP.toml"), ROOT.replace(from, to)).unwrap();
        refused(query(root), reason);
    }
    for (data, reason) in [
        (
            [b"\xef\xbb\xbf".as_slice(), ROOT.as_bytes()].concat(),
            "UTF-8 BOM",
        ),
        (ROOT.trim_end().as_bytes().to_vec(), "end in LF"),
        (ROOT.replace('\n', "\r\n").into_bytes(), "end in LF"),
        (vec![0xff, b'\n'], "not strict UTF-8"),
    ] {
        fs::write(meta.join("FILEMAP.toml"), data).unwrap();
        refused(query(root), reason);
    }
    fs::write(meta.join("FILEMAP.toml"), ROOT).unwrap();
    for (from, to, reason) in [
        (
            "pattern = \"B\"",
            "pattern = \"A\"",
            "across all included files",
        ),
        ("100644", "902644", "projection fields are invalid"),
        (
            "verified_by = [\"Writer\"]",
            "verified_by = [\"Reader\"]",
            "must include its producer",
        ),
        (
            "schema_version = 6",
            "schema_version = 5",
            "included files require exactly",
        ),
    ] {
        fs::write(meta.join("FILEMAP.docs.toml"), INCLUDE.replace(from, to)).unwrap();
        refused(query(root), reason);
    }
}

#[test]
fn scribe_resources_requires_the_fetcher_among_its_verifiers() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let meta = root.join("Meta");
    fs::create_dir(&meta).unwrap();
    fs::write(meta.join("FILEMAP.toml"), ROOT).unwrap();
    let corrected = INCLUDE
        .replace("\"B\"", "\"Generated/scribe-resources/**\"")
        .replace(
            "produced_by = \"Writer\"",
            "produced_by = \"trureturing-scribe-fetch\"",
        )
        .replace(
            "verified_by = [\"Writer\"]",
            "verified_by = [\"ScribeResourceCommands\", \"trureturing-scribe-fetch\"]",
        )
        .replace("\"Export\"", "\"none\"")
        .replace("\"committed-source\"", "\"run-local\"")
        .replace(
            "mode = \"100644\"\nhistory_requirement = \"not-required\"\n",
            "",
        );
    fs::write(meta.join("FILEMAP.docs.toml"), &corrected).unwrap();
    let output = query(root);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"A\n");
    let missing = corrected.replace(
        r#"["ScribeResourceCommands", "trureturing-scribe-fetch"]"#,
        r#"["ScribeResourceCommands"]"#,
    );
    fs::write(meta.join("FILEMAP.docs.toml"), missing).unwrap();
    refused(
        query(root),
        "generated verified_by must include its producer",
    );
}

#[test]
fn checks_file_identity_and_registered_symlink_coverage() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let meta = root.join("Meta");
    refused(query(root), "Could not find a part of the path");
    fs::create_dir(&meta).unwrap();
    refused(query(root), "Could not find file");
    fs::create_dir(meta.join("FILEMAP.toml")).unwrap();
    refused(query(root), "is denied");
    fs::remove_dir(meta.join("FILEMAP.toml")).unwrap();
    fs::write(meta.join("FILEMAP.toml"), ROOT).unwrap();
    refused(query(root), "included file is unavailable");
    fs::create_dir(meta.join("FILEMAP.docs.toml")).unwrap();
    refused(query(root), "included file is unavailable");
    fs::remove_dir(meta.join("FILEMAP.docs.toml")).unwrap();
    fs::write(root.join("fragment"), INCLUDE).unwrap();
    symlink("../fragment", meta.join("FILEMAP.docs.toml")).unwrap();
    refused(query(root), "sources must be regular files");
    fs::remove_file(meta.join("FILEMAP.docs.toml")).unwrap();
    fs::write(
        meta.join("FILEMAP.docs.toml"),
        INCLUDE.replace("pattern = \"B\"", "pattern = \"**/*\""),
    )
    .unwrap();
    let link = ROOT.replace(
        "pattern = \"A\"",
        "pattern = \"A\", symlink = {target=\"C\",kind=\"file\"}",
    );
    fs::write(meta.join("FILEMAP.toml"), &link).unwrap();
    refused(query(root), "must match exactly one FILEMAP entry");
    fs::write(
        meta.join("FILEMAP.docs.toml"),
        INCLUDE.replace("pattern = \"B\"", "pattern = \"**/*\"\nexclude=[\"A\"]"),
    )
    .unwrap();
    let out = query(root);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"**/*\nA\n");
    fs::write(
        meta.join("FILEMAP.toml"),
        link.replace("target=\"C\"", "target=\"../C\""),
    )
    .unwrap();
    refused(query(root), "canonical relative path");
    fs::rename(&meta, root.join("other")).unwrap();
    symlink("other", &meta).unwrap();
    refused(query(root), "symlink ancestor");
}

#[test]
fn whole_tree_preserves_registry_findings_and_rejects_unavailable_inputs() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let meta = root.join("Meta");
    fs::create_dir(&meta).unwrap();
    fs::write(meta.join("FILEMAP.docs.toml"), INCLUDE).unwrap();
    fs::write(
        meta.join("FILEMAP.toml"),
        ROOT.replace("admission_plane = \"judge\", ", ""),
    )
    .unwrap();
    let outcome = run(root, &[]);
    assert_eq!(outcome.status.code(), Some(1));
    assert_eq!(
        outcome.stdout,
        b"FILEMAP-ADMISSION-PLANE-MISSING A: Invalid FILEMAP at Meta/FILEMAP.toml:files[0]: FILEMAP-ADMISSION-PLANE-MISSING: admission_plane is required.\n"
    );
    assert!(outcome.stderr.is_empty());

    fs::write(meta.join("FILEMAP.toml"), ROOT).unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    fs::write(meta.join("tools-release.json"), "{}").unwrap();
    refused(run(root, &[]), "invalid SHA-256 in Meta/tools-release.json");
}

#[test]
fn filemap_runtime_provider_errors_are_explicit_and_producer_queries_ignore_it() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir(root.join(".git")).unwrap();
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/FILEMAP.toml"), ROOT).unwrap();
    fs::write(root.join("Meta/FILEMAP.docs.toml"), INCLUDE).unwrap();
    fs::write(root.join("scope.json"), r#"{"paths":[],"actors":false}"#).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .arg("filemap-conform")
            .args(args)
            .env("TRURETURING_FILEMAP_COMPILED_JUDGE_RUNTIME", "relative")
            .env("PATH", root)
            .current_dir(root)
            .output()
            .unwrap()
    };

    for args in [&[][..], &["--scope", "scope.json"][..]] {
        refused(
            run(args),
            "TRURETURING_FILEMAP_COMPILED_JUDGE_RUNTIME: expected an absolute executable path",
        );
    }
    let output = run(&["--producer-write-set", "Writer"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"A\nB\n");

    fs::write(root.join("Meta/tools-release.json"), "{}").unwrap();
    refused(run(&[]), "invalid SHA-256 in Meta/tools-release.json");
}
