//! These expectations come from the original archives, independently of the
//! installed selector. See #824 for the archive comparison and #164/#230 pairing.
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Write,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

type Hashes = BTreeMap<String, String>;

#[derive(Deserialize)]
struct Fixtures {
    archives: Vec<Archive>,
    inventories: BTreeMap<String, Hashes>,
    inspectors: BTreeMap<String, Hashes>,
    sources: Hashes,
}

#[derive(Deserialize)]
struct Archive {
    tag: String,
    sha256: String,
    members: usize,
    paths_sha256: String,
    projects: usize,
    projects_sha256: String,
    inventory: String,
    tower: Option<bool>,
    inspector: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    paths: Vec<String>,
    projects: Hashes,
    sources: BTreeMap<String, String>,
}

fn invoke(cmd: &mut Command, query: &Value, tag: &str) -> Value {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let sent = child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(query).unwrap());
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.code() == Some(0) && out.stderr.is_empty(),
        "{tag} {cmd:?}: {} {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    sent.unwrap();
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{tag} {cmd:?}: {e}"))
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn project_rows(projects: &Hashes) -> Vec<u8> {
    let mut rows = Vec::new();
    for (path, hash) in projects {
        assert!(!path.contains(['\t', '\r', '\n']) && !hash.contains(['\t', '\r', '\n']));
        writeln!(rows, "100644\t{hash}\t{path}").unwrap();
    }
    rows
}

fn check_inputs(reply: &Value, archive: &Archive, sources: &Hashes) {
    let tag = &archive.tag;
    assert!(reply.is_object(), "{tag}: expected protected delta inputs");
    let inputs = Inputs::deserialize(reply).unwrap();
    assert_eq!(inputs.paths.len(), archive.members, "{tag}");
    assert!(inputs.paths.windows(2).all(|w| w[0] < w[1]), "{tag}");
    let mut paths = Vec::new();
    for path in &inputs.paths {
        assert!(!path.contains(['\r', '\n']), "{tag}: {path:?}");
        writeln!(paths, "{path}").unwrap();
    }
    assert_eq!(sha256(&paths), archive.paths_sha256, "{tag}");
    assert_eq!(inputs.projects.len(), archive.projects, "{tag}");
    assert_eq!(
        sha256(&project_rows(&inputs.projects)),
        archive.projects_sha256,
        "{tag}"
    );
    assert_eq!(inputs.sources.len(), sources.len(), "{tag}");
    for (path, hash) in sources {
        assert_eq!(
            &sha256(inputs.sources[path].as_bytes()),
            hash,
            "{tag}: {path}"
        );
    }
}

fn check_inspector(binary: &Path, root: &Path, archive: &Archive, hashes: &Hashes) {
    let tag = &archive.tag;
    assert_eq!(hashes.len(), 143, "{tag}");
    let registrations = root.join("inspector-registrations");
    let registration = [
        ".config/mise/conf.d/compiled-judge-runtime.toml",
        "Meta/ReportProducers/lean-managed-project.json",
        "Meta/ReportProducers/inspector-planning-sources.json",
        "lean-report-inputs.json",
    ]
    .map(|name| (name, fs::read(registrations.join(name)).unwrap()));
    let request = json!({
        "archive": archive.sha256,
        "registration": BTreeMap::from(registration),
        "hashes": hashes,
    });
    let workspace = tempfile::tempdir_in(root).unwrap();
    let unchanged = |query: &Value| {
        invoke(
            Command::new(binary)
                .arg("retired-inspector")
                .current_dir(workspace.path()),
            query,
            tag,
        )
        .as_bool()
        .unwrap()
    };
    assert!(unchanged(&request), "{tag}");
    let mut unknown = request.clone();
    unknown["archive"] = json!("0".repeat(64));
    assert!(!unchanged(&unknown), "{tag}: unknown archive");

    let module = hashes
        .keys()
        .find(|p| !p.ends_with("/lakefile.lean"))
        .unwrap();
    let mut partial = request.clone();
    partial["hashes"]
        .as_object_mut()
        .unwrap()
        .remove(module)
        .unwrap();
    assert!(!unchanged(&partial), "{tag}: missing {module}");
    let mut changed = request.clone();
    changed["hashes"][module.as_str()] = json!("0".repeat(64));
    assert!(!unchanged(&changed), "{tag}: changed {module}");
    let mut altered = request.clone();
    altered["registration"]["lean-report-inputs.json"]
        .as_array_mut()
        .unwrap()
        .push(json!(10));
    assert!(!unchanged(&altered), "{tag}: changed registration");

    assert!(
        Path::new(module)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    );
    let overlay = workspace.path().join(module);
    fs::create_dir_all(overlay.parent().unwrap()).unwrap();
    fs::write(overlay, b"changed").unwrap();
    assert!(!unchanged(&request), "{tag}: overlay {module}");
}

#[test]
#[ignore = "requires installed Admission and Inspector registrations under RUNNER_TEMP"]
fn installed_protected_delta() {
    let root = PathBuf::from(env::var_os("RUNNER_TEMP").expect("RUNNER_TEMP"));
    assert!(root.is_absolute());
    let binary = root.join("installed/trureturing-admission");
    assert!(binary.symlink_metadata().unwrap().is_file());
    let fixtures: Fixtures = serde_json::from_str(include_str!("protected-delta.json")).unwrap();
    assert_eq!(fixtures.archives.len(), 15);
    assert_eq!(fixtures.sources.len(), 5);
    let mut towers = 0;
    let mut inspectors = 0;
    let mut digests = BTreeSet::new();
    for archive in &fixtures.archives {
        let tag = &archive.tag;
        assert!(digests.insert(&archive.sha256), "{tag}: duplicate archive");
        if let Some(key) = &archive.inspector {
            check_inspector(&binary, &root, archive, &fixtures.inspectors[key]);
            inspectors += 1;
        }
        if let Some(expected) = archive.tower {
            let pin = json!({"sha256": archive.sha256}).to_string();
            for (tracked, observed, want) in [
                (false, false, expected),
                (true, false, false),
                (false, true, false),
            ] {
                let query = json!({"pin": pin, "tracked": tracked, "observed": observed});
                let actual = invoke(Command::new(&binary).arg("published-tower"), &query, tag);
                assert_eq!(actual, json!(want), "{tag}: {query}");
            }
            towers += 1;
        }

        // The installed inventory can contain a project absent from this archive.
        let temp = tempfile::tempdir_in(&root).unwrap();
        let file = temp.path().join("engineering-project-files.txt");
        fs::write(
            &file,
            project_rows(&fixtures.inventories[&archive.inventory]),
        )
        .unwrap();
        let select = |query: &Value| {
            invoke(
                Command::new(&binary)
                    .arg("protected-delta-inputs")
                    .env("TRURETURING_ENGINEERING_PROJECT_FILES", &file),
                query,
                tag,
            )
        };
        let mut request = json!({
            "digest": archive.sha256,
            "change_count": 1,
            "pin_deleted": true,
            "candidate_has_release_paths": false,
        });
        let inputs = select(&request);
        check_inputs(&inputs, archive, &fixtures.sources);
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
    }
    assert_eq!((towers, inspectors), (4, 2));
}
