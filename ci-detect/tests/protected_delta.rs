//! Shared projection of the four archive records in #825, independent of the selector.
//! ci-detect/tests/protected-delta.json at 2a6626c4d9c27dbc3bda68b2223d23ddcdc7797a
//! Original SHA-256 5bd134d062cca49807026e2ab9111a5c52e3f1eb324f1b7520346ca5b836b4d2
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

type Hashes = BTreeMap<String, String>;

#[derive(Deserialize)]
struct Archive {
    tag: String,
    sha256: String,
}

#[derive(Deserialize)]
struct Fixture {
    archives: [Archive; 4],
    paths_sha256: String,
    projects_sha256: String,
    projects: Hashes,
    sources: Hashes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    paths: Vec<String>,
    projects: Hashes,
    sources: BTreeMap<String, String>,
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn invoke(binary: &Path, inventory: &Path, query: &Value) -> Output {
    let mut child = Command::new(binary)
        .arg("protected-delta-inputs")
        .env("TRURETURING_ENGINEERING_PROJECT_FILES", inventory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let sent = child
        .stdin
        .take()
        .unwrap()
        .write_all(query.to_string().as_bytes());
    let output = child.wait_with_output().unwrap();
    sent.unwrap();
    output
}

fn check_inputs(reply: &Value, expected: &Fixture, tag: &str) {
    assert!(reply.is_object(), "{tag}: expected protected delta inputs");
    let inputs = Inputs::deserialize(reply).unwrap();
    assert_eq!(inputs.paths.len(), 1443, "{tag}");
    assert!(inputs.paths.windows(2).all(|w| w[0] < w[1]), "{tag}");
    let mut paths = Vec::new();
    for path in &inputs.paths {
        assert!(!path.contains(['\r', '\n']), "{tag}: {path:?}");
        writeln!(paths, "{path}").unwrap();
    }
    assert_eq!(sha256(&paths), expected.paths_sha256, "{tag}");
    assert_eq!(inputs.projects, expected.projects, "{tag}");
    assert_eq!(inputs.sources.len(), expected.sources.len(), "{tag}");
    for (path, hash) in &expected.sources {
        assert_eq!(
            &sha256(inputs.sources[path].as_bytes()),
            hash,
            "{tag}: {path}"
        );
    }
}

#[test]
#[ignore = "requires the unpacked Admission release under RUNNER_TEMP"]
fn installed_protected_delta() {
    let root = PathBuf::from(env::var_os("RUNNER_TEMP").expect("RUNNER_TEMP"));
    assert!(root.is_absolute());
    let binary = root.join("installed/trureturing-admission");
    assert!(binary.symlink_metadata().unwrap().is_file());
    let expected: Fixture = serde_json::from_str(include_str!("protected-delta.json")).unwrap();
    assert_eq!(expected.projects.len(), 54);
    assert_eq!(expected.sources.len(), 5);
    let mut rows = Vec::new();
    for (path, hash) in &expected.projects {
        writeln!(rows, "100644\t{hash}\t{path}").unwrap();
    }
    assert_eq!(sha256(&rows), expected.projects_sha256);
    let tmp = tempfile::tempdir_in(&root).unwrap();
    let inventory = tmp.path().join("engineering-project-files.txt");
    fs::write(&inventory, &rows).unwrap();

    let mut digests = BTreeSet::new();
    for archive in &expected.archives {
        let tag = &archive.tag;
        assert!(digests.insert(&archive.sha256), "{tag}: duplicate archive");
        let select = |query: &Value| -> Value {
            let out = invoke(&binary, &inventory, query);
            assert!(
                out.status.code() == Some(0) && out.stderr.is_empty(),
                "{tag} {query}: {out:?}"
            );
            serde_json::from_slice(&out.stdout).unwrap()
        };
        let mut request = json!({
            "digest": archive.sha256,
            "change_count": 1,
            "pin_deleted": true,
            "candidate_has_release_paths": false,
        });
        let inputs = select(&request);
        check_inputs(&inputs, &expected, tag);
        let mut paired = request.clone();
        paired["change_count"] = json!(2);
        paired["registration_removed"] = json!(true);
        assert_eq!(select(&paired), inputs, "{tag}: paired deletion");
        let mut kept = paired.clone();
        kept["registration_removed"] = json!(false);
        assert!(select(&kept).is_null(), "{tag}: registration retained");
        paired["change_count"] = json!(3);
        assert!(select(&paired).is_null(), "{tag}: third change");
        request["candidate_has_release_paths"] = json!(true);
        assert!(select(&request).is_null(), "{tag}: release paths");
        println!("{tag}: 2 matching projections, 3 null results");

        // All four identities share this inventory. Fail and recover at the same path.
        if digests.len() == 1 {
            request["candidate_has_release_paths"] = json!(false);
            fs::remove_file(&inventory).unwrap();
            let missing = invoke(&binary, &inventory, &request);
            assert_eq!(missing.status.code(), Some(1));
            assert!(missing.stdout.is_empty());
            assert!(
                String::from_utf8(missing.stderr)
                    .unwrap()
                    .starts_with(&format!("cannot read {}:", inventory.display()))
            );
            let mut altered = rows.clone();
            let first = b"100644\t".len();
            altered[first] = if altered[first] == b'0' { b'1' } else { b'0' };
            fs::write(&inventory, altered).unwrap();
            let wrong = invoke(&binary, &inventory, &request);
            assert_eq!(wrong.status.code(), Some(1));
            assert!(wrong.stdout.is_empty());
            assert_eq!(
                String::from_utf8(wrong.stderr).unwrap(),
                format!(
                    "missing engineering project inventory for {}\n",
                    expected.projects_sha256
                )
            );
            fs::write(&inventory, &rows).unwrap();
            assert_eq!(select(&request), inputs, "{tag}: recovery");
            println!(
                "{tag}: missing and mismatched inventories rejected, restored projection matched"
            );
        }
    }
}
