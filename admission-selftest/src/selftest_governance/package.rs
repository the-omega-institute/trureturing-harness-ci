//! Rebuild the four source inventories from their original Git objects.
use super::{POLICY_FILES, SourceInventory, SourceNamespaces, digest, source_text};
use crate::{Result, selftest, selftest_namespace};
use flate2::{Compression, write::GzEncoder};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
};

const REGISTRATIONS: &str = "tools/StrataLint.Engine/Rules/RepositoryRules.cs";

type Files = BTreeMap<String, Vec<u8>>;

fn inventory(
    source: &str,
    entries: &[u8],
    mut requests: impl Write,
    mut answers: impl BufRead,
) -> Result<Files> {
    let mut inventory = SourceInventory {
        source: source.into(),
        projects: BTreeSet::new(),
        sources: BTreeMap::new(),
        policy: BTreeMap::new(),
    };
    let mut materials = BTreeMap::new();
    for entry in entries
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let (identity, path) = std::str::from_utf8(entry)?
            .split_once('\t')
            .ok_or("invalid Git tree entry")?;
        if !(path.ends_with(".csproj") || path.ends_with(".cs") || POLICY_FILES.contains(&path)) {
            continue;
        }
        let (mode, oid) = identity
            .split_once(" blob ")
            .ok_or("expected a source blob")?;
        if !matches!(mode, "100644" | "100755") {
            return Err(format!("expected a regular source file: {path}").into());
        }
        if path.ends_with(".csproj") {
            inventory.projects.insert(path.to_owned());
        }
        if path.ends_with(".cs") || POLICY_FILES.contains(&path) {
            writeln!(requests, "{oid}")?;
            requests.flush()?;
            let mut header = String::new();
            answers.read_line(&mut header)?;
            let (identity, length) = header
                .trim_end()
                .rsplit_once(' ')
                .ok_or("invalid Git object header")?;
            if identity.strip_suffix(" blob") != Some(oid) {
                return Err(format!("unexpected source object for {path}").into());
            }
            let mut bytes = vec![0; length.parse()?];
            answers.read_exact(&mut bytes)?;
            let mut end = [0];
            answers.read_exact(&mut end)?;
            if end[0] != b'\n' {
                return Err("unterminated Git object".into());
            }
            let hash = digest(&bytes);
            if POLICY_FILES.contains(&path) {
                inventory.policy.insert(path.to_owned(), hash);
                materials.insert(path.to_owned(), bytes);
            } else {
                if path == REGISTRATIONS {
                    check_catalog(std::str::from_utf8(&bytes)?, selftest::RULES)?;
                }
                let declarations = selftest_namespace::declarations(&source_text(&bytes));
                inventory.sources.insert(
                    path.to_owned(),
                    SourceNamespaces {
                        sha256: hash,
                        declarations,
                    },
                );
            }
        }
    }
    if !inventory.sources.contains_key(REGISTRATIONS)
        || inventory.policy.len() != POLICY_FILES.len()
    {
        return Err("selftest source revision lacks governance inputs".into());
    }
    materials.insert("inventory.json".into(), serde_json::to_vec(&inventory)?);
    Ok(materials)
}

// The four pinned trees and the RuleCatalog used to qualify #463 have the
// same RepositoryRules blob. Only this frozen registration syntax is read.
fn check_catalog(source: &str, descriptors: &str) -> Result<()> {
    let list = source
        .split_once("CreateRegistrations() =>")
        .and_then(|(_, rest)| rest.split_once("];"))
        .ok_or("missing rule registration list")?
        .0;
    let mut rules = Vec::new();
    for row in list.split("Register(").skip(1) {
        let (number, args) = row.split_once(',').ok_or("missing rule number")?;
        let number: u32 = number.trim().parse()?;
        let case_id = args
            .split_once("CaseId.CreateKnown(\"")
            .map(|(_, tail)| {
                tail.split_once("\")")
                    .map(|(id, _)| id)
                    .ok_or("missing deferred case")
            })
            .transpose()?;
        rules.push(serde_json::json!({
            "id":format!("SL-{number:03}"), "deferred":case_id.is_some(), "case_id":case_id
        }));
    }
    if rules.is_empty() || rules != serde_json::from_str::<Vec<serde_json::Value>>(descriptors)? {
        return Err("selftest registrations differ from RuleCatalog".into());
    }
    Ok(())
}

fn source_git(root: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("-C").arg(root);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    ] {
        git.env_remove(key);
    }
    git
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = source_git(root).args(args).output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(output.stdout)
}

fn rebuild(root: &Path, source: &str, expected: &str) -> Result<Files> {
    let entries = git(root, &["ls-tree", "-rz", source, "--", "tools"])?;
    let mut batch = source_git(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let materials = inventory(
        source,
        &entries,
        batch.stdin.take().expect("piped Git input"),
        BufReader::new(batch.stdout.take().expect("piped Git output")),
    );
    let status = batch.wait()?;
    let files = materials?;
    if !status.success() {
        return Err("reading selftest Git objects failed".into());
    }
    if digest(&files["inventory.json"]) != expected {
        return Err(format!("selftest inventory differs from the pin for {source}").into());
    }
    Ok(files)
}

fn append(
    archive: &mut tar::Builder<impl Write>,
    name: &str,
    mode: u32,
    data: &[u8],
) -> Result<()> {
    let mut header = tar::Header::new_ustar();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_cksum();
    archive.append_data(&mut header, name, data)?;
    Ok(())
}

/// Package only the native executable and the regenerated public materials.
/// The supplied source pack is a subset of Git objects, never a checkout.
pub fn package(binary: &Path, output: &Path) -> Result<()> {
    let pins: BTreeMap<String, String> = serde_json::from_str(include_str!("../../sources.json"))?;
    if pins.len() != 4 {
        return Err("expected four selftest source pins".into());
    }
    let root = tempfile::tempdir()?;
    git(
        root.path(),
        &[
            "init",
            "--bare",
            "--quiet",
            "--template=",
            "--object-format=sha1",
        ],
    )?;
    let pack = fs::read("governance.pack")?;
    if digest(&pack) != "342ec7e695cb0b3cfb99cc77e0a710c66ef855b39a56b04b8a77d34ddf705df4" {
        return Err("selftest source pack digest mismatch".into());
    }
    let mut source = tempfile::tempfile_in(root.path())?;
    source.write_all(&pack)?;
    std::io::Seek::rewind(&mut source)?;
    let indexed = source_git(root.path())
        .args(["index-pack", "--stdin"])
        .stdin(source)
        .output()?;
    if !indexed.status.success() {
        return Err(String::from_utf8_lossy(&indexed.stderr).into_owned().into());
    }

    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    append(
        &mut archive,
        "trureturing-admission",
        0o755,
        &fs::read(binary)?,
    )?;
    for (source, expected) in pins {
        for (path, bytes) in rebuild(root.path(), &source, &expected)? {
            append(
                &mut archive,
                &format!("selftest-sources/{source}/{path}"),
                0o644,
                &bytes,
            )?;
        }
    }
    let mut tmp =
        tempfile::NamedTempFile::new_in(output.parent().ok_or("missing output directory")?)?;
    tmp.write_all(&archive.into_inner()?.finish()?)?;
    tmp.persist(output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_order_and_deferred_cases_come_from_the_catalog() {
        let source = r#"CreateRegistrations() => [
            Register(7, "Gate", NoFindings, CaseId.CreateKnown("D5-T0011")),
            Register(12, "Header", Headers),
        ];"#;
        let expected = r#"[{"id":"SL-007","deferred":true,"case_id":"D5-T0011"},
            {"id":"SL-012","deferred":false,"case_id":null}]"#;
        check_catalog(source, expected).unwrap();
        for changed in [
            expected.replace("11", "10"),
            expected.replace("true", "false"),
            expected.replace("012", "013"),
            "[]".into(),
        ] {
            assert!(check_catalog(source, &changed).is_err());
        }
        assert!(check_catalog("CreateRegistrations() => [];", "[]").is_err());
    }

    #[test]
    fn reject_non_regular_misidentified_or_incomplete_source_objects() {
        let issue = |tree: &[u8], data: &[u8]| {
            inventory("rev", tree, Vec::new(), data)
                .unwrap_err()
                .to_string()
        };
        let entry = b"100644 blob abc\ttools/A.cs\0";
        assert!(issue(b"120000 blob abc\ttools/A.cs\0", b"").contains("regular source"));
        assert!(issue(entry, b"def blob 2\nxx\n").contains("unexpected source"));
        assert!(issue(entry, b"abc blob 2\nxx!").contains("unterminated"));
        assert!(issue(entry, b"abc blob 2\nxx\n").contains("lacks governance"));
    }

    #[test]
    fn inventory_uses_tree_membership_and_source_bytes() {
        let rules: Vec<serde_json::Value> = serde_json::from_str(selftest::RULES).unwrap();
        let mut catalog = "CreateRegistrations() => [".to_owned();
        for rule in rules {
            let number = &rule["id"].as_str().unwrap()[3..];
            let case = rule["case_id"]
                .as_str()
                .map(|id| format!("CaseId.CreateKnown(\"{id}\")"))
                .unwrap_or_default();
            catalog.push_str(&format!("Register({number}, rule, {case}),"));
        }
        catalog.push_str("];");
        let mut tree = "100644 blob other\ttools/Test.csproj\0".to_owned();
        let mut data = Vec::new();
        let mut requests = Vec::new();
        for (name, bytes) in POLICY_FILES.into_iter().map(|p| (p, "policy")).chain([
            (REGISTRATIONS, catalog.as_str()),
            ("tools/A.cs", "\u{feff}namespace First;\nnamespace Next {"),
        ]) {
            tree.push_str(&format!("100644 blob oid\t{name}\0"));
            writeln!(&mut data, "oid blob {}\n{bytes}", bytes.len()).unwrap();
        }
        let files = inventory("rev", tree.as_bytes(), &mut requests, &data[..]).unwrap();
        assert_eq!(requests, b"oid\n".repeat(12));
        assert_eq!(files.len(), 11);
        let parsed: SourceInventory = serde_json::from_slice(&files["inventory.json"]).unwrap();
        assert!(parsed.projects.contains("tools/Test.csproj"));
        assert_eq!(parsed.sources["tools/A.cs"].declarations, ["First", "Next"]);
        for path in POLICY_FILES {
            assert_eq!(files[path], b"policy");
            assert_eq!(parsed.policy[path], digest(b"policy"));
        }
    }
}
