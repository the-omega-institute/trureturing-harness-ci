//! Resolve only the missing interface reached by a package import. Never
//! run a worktree command for the protected snapshot.
use super::{
    INTERFACE, Snapshot,
    boundary::{Error, LAKE, Result},
    syntax,
};
use crate::{
    policy::registration::{self, Interface},
    source_entry::{git, managed_json, materials, process, read_error, snapshot::Entry},
};
use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

const PROFILE: &str = ".config/mise/conf.d/reg-interface.toml";
const REG_MANIFEST: &str = "Reg/lake-manifest.json";
const MANIFEST: &str = "lake-manifest.json";
const INSPECTOR_PROFILE: &str = "Meta/inspector-manifests/mise.toml";
const TOOL: &str = "http:trureturing-interface-inventory";
const BINARY: &str = "trureturing-interface-inventory";
const PREDECESSOR: &str = "0.1.0-alpha.5.pr.123";
const READER: &str = "0.1.0-alpha.6.pr.240";
const LIMIT: usize = 16 * 1024 * 1024;

#[derive(Serialize)]
struct Request<'a> {
    reg_lakefile: &'a str,
    reg_manifest: &'a str,
    root_manifest: &'a str,
    inspector_profile: &'a str,
}

fn source(path: &str) -> bool {
    path.starts_with(INTERFACE) && path.ends_with(".lean")
}

fn property<'a>(value: &'a [u8], key: &str) -> Result<Option<&'a [u8]>> {
    for (name, value) in materials::document_members(value)?.into_iter().rev() {
        if materials::document_string(name)?.as_deref() == Some(key) {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

fn package(bytes: &[u8], protected: bool) -> Result<Option<bool>> {
    let Some(packages) = property(bytes, "packages")?.filter(|v| v.starts_with(b"[")) else {
        return Ok(None);
    };
    for item in materials::document_array(packages)? {
        if let Some(name) = property(item, "name")?
            && materials::document_string(name)?.as_deref() == Some("leanInspectorInterface")
            && let Some(kind) = property(item, "type")?
        {
            let kind = materials::document_string(kind)?;
            let git = kind.as_deref() == Some("git");
            if registration::package_kind(kind.as_deref() == Some("path"), git, protected) {
                return Ok(Some(git));
            }
        }
    }
    Ok(None)
}

fn verify(path: &Path) -> Result<()> {
    let expected = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "aarch64") => "47ecd4d40c2a53b8be15454d4f56ffae0e5e7cd8b196b7bd9e23953cf7770c40",
        ("linux", "x86_64") => "ec0cebcf2b104d1cbc17fa4b0a40862ed01bd23858f4925a2ace4fb1d8d7d4a0",
        ("macos", "aarch64") => "7bfc3819f05d41860c82ec1353ffd1e91aff13163ed3e622f8d1a81ef3be669c",
        _ => {
            return Err(Error::Infrastructure(
                "unsupported platform for the historical Reg Git inventory".into(),
            ));
        }
    };
    let mut file = File::open(path).map_err(|e| read_error(path, e))?;
    file.try_lock_shared().map_err(|e| {
        let error = io::Error::from(e);
        if error.kind() == io::ErrorKind::WouldBlock {
            format!(
                "The process cannot access the file '{}' because it is being used by another process.",
                path.display()
            )
        } else {
            read_error(path, error)
        }
    })?;
    let mut hash = Sha256::new();
    use std::io::Read;
    let mut buffer = [0u8; 8192];
    let copied = loop {
        match file.read(&mut buffer) {
            Ok(0) => break Ok(()),
            Ok(n) => hash.update(&buffer[..n]),
            Err(e) => break Err(e),
        }
    };
    let _ = file.unlock();
    copied.map_err(|e| read_error(path, e))?;
    if hash
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        != expected
    {
        return Err(Error::Infrastructure(
            "historical Reg Git inventory differs from the issued executable".into(),
        ));
    }
    Ok(())
}

fn executable(profile: &str, git: bool, managed: &Path) -> Result<PathBuf> {
    static VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?\z").unwrap()
    });
    let selected = syntax::version(profile, TOOL)
        .map_err(Error::Invalid)?
        .filter(|v| VERSION.is_match(v))
        .ok_or_else(|| {
            Error::Infrastructure("expected an exact Reg interface inventory version".into())
        })?;
    let historical = registration::historical_reader(git, selected == PREDECESSOR);
    let version = if historical { READER } else { &selected };
    let output = process::helper(
        managed,
        "mise",
        &["--no-config", "where", &format!("{TOOL}@{version}")],
        &[],
        64 * 1024,
    )?;
    let text = String::from_utf8_lossy(&output.data);
    let directory = Path::new(text.trim_end_matches(['\r', '\n']));
    if output.code != 0 || !directory.is_absolute() {
        return Err(Error::Infrastructure(format!(
            "cannot locate the installed Reg interface inventory: {version}"
        )));
    }
    let binary = directory.join("tools/lean-inspector").join(BINARY);
    if historical {
        verify(&binary)?;
    }
    Ok(binary)
}

fn byte(value: &[u8]) -> Result<u8> {
    if !matches!(value.first(), Some(b'-' | b'0'..=b'9')) {
        return Err(Error::Infrastructure(materials::element_type(
            "Number", value,
        )));
    }
    std::str::from_utf8(value)
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| {
            Error::Invalid("One of the identified items was in an invalid format.".into())
        })
}

fn decode(data: &[u8]) -> Result<Snapshot> {
    let mut rows = Vec::new();
    for row in materials::document_array(data)? {
        let path = materials::document_string(materials::document_property(row, "path")?)?
            .unwrap_or_default();
        if !source(&path) {
            return Err(Error::Infrastructure(format!(
                "invalid Reg interface source path: {path}"
            )));
        }
        let body = materials::document_array(materials::document_property(row, "bytes")?)?
            .into_iter()
            .map(byte)
            .collect::<Result<Vec<_>>>()?;
        rows.push((path, body));
    }
    if rows.is_empty() {
        return Err(Error::Infrastructure(
            "Reg interface inventory returned no sources".into(),
        ));
    }
    // Read every JSON row before SnapshotDecoder validates the paths and UTF-8.
    let mut added = Snapshot::default();
    for (path, body) in rows {
        if added.files.contains_key(&path) {
            added.decode()?;
            return Err(Error::Infrastructure(format!(
                "Repository path is duplicated or case-colliding: {path}."
            )));
        }
        added.files.insert(
            path,
            Entry {
                body: Some(body.into()),
                identity: None,
                mode: "100644",
            },
        );
    }
    added.decode()?;
    Ok(added)
}

pub(super) struct Reader<'a> {
    pub root: Option<&'a Path>,
    pub managed: &'a Path,
}

impl Reader<'_> {
    pub(super) fn read(self, snapshot: &Snapshot) -> Result<Snapshot> {
        let has = |p: &str| snapshot.files.contains_key(p);
        let profile = has(PROFILE);
        let lake = profile && has(LAKE);
        let pin = lake && has(git::PIN);
        let physical = lake && !pin && snapshot.files.keys().any(|p| source(p));
        let listed = lake
            && !pin
            && !physical
            && snapshot
                .inventory
                .keys()
                .any(|p| source(p) || p == git::PIN);
        if !registration::project_interface(profile, lake, pin, physical, listed) {
            return Ok(Snapshot::default());
        }
        let protected = self.root.is_none();
        let git = match snapshot.files.get(REG_MANIFEST) {
            Some(file) => package(file.bytes(), protected)?,
            None => None,
        };
        let manifest = git.is_some() && has(MANIFEST);
        let output = match registration::interface(
            protected,
            git.is_some(),
            manifest,
            manifest && has(INSPECTOR_PROFILE),
        ) {
            Interface::Original => return Ok(Snapshot::default()),
            Interface::Snapshot => {
                let managed = self.managed.join("");
                let program = executable(snapshot.text(PROFILE)?, git == Some(true), &managed)?;
                let input = managed_json::encode(&Request {
                    reg_lakefile: snapshot.text(LAKE)?,
                    reg_manifest: snapshot.text(REG_MANIFEST)?,
                    root_manifest: snapshot.text(MANIFEST)?,
                    inspector_profile: snapshot.text(INSPECTOR_PROFILE)?,
                })?;
                process::helper(
                    &managed,
                    &program.to_string_lossy(),
                    &["--protected-ledger-sources"],
                    &input,
                    LIMIT,
                )?
            }
            Interface::Local => {
                let Some(root) = self.root else {
                    return Ok(Snapshot::default());
                };
                let config = root.join(".config/mise/conf.d");
                process::helper(
                    root,
                    "/usr/bin/env",
                    &[
                        "MISE_OVERRIDE_CONFIG_FILENAMES=reg-interface.toml",
                        &format!("MISE_CEILING_PATHS={}", root.join(".config/mise").display()),
                        "mise",
                        "-q",
                        "-C",
                        &config.to_string_lossy(),
                        "exec",
                        TOOL,
                        "--",
                        BINARY,
                        "--ledger-sources",
                        &root.to_string_lossy(),
                    ],
                    &[],
                    LIMIT,
                )?
            }
        };
        if output.code != 0 {
            return Err(Error::Infrastructure(format!(
                "Reg interface inventory failed: {}",
                String::from_utf8_lossy(&output.error).trim_end()
            )));
        }
        decode(&output.data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn package_is_selected_in_document_order_with_separate_git_visibility() {
        let text=br#"{"packages":[{"name":"leanInspectorInterface","type":"git"},{"name":"leanInspectorInterface","type":"path"},0]}"#;
        assert_eq!(package(text, true).unwrap(), Some(true));
        assert_eq!(package(text, false).unwrap(), Some(false));
        assert_eq!(
            package(br#"{"packages":[],"packages":{}}"#, true).unwrap(),
            None
        );
        let text = br#"{"packages":[{"name":"other","type":3},{"name":3}]}"#;
        assert!(
            matches!(package(text,false),Err(Error::Infrastructure(s)) if s.contains("'String'"))
        );
    }

    #[test]
    fn profile_database_and_strict_lake_do_not_share_duplicate_semantics() {
        let p = format!("[tools.'{TOOL}']\nversion='1.2.3'\nversion='1.2.4'\n");
        assert_eq!(syntax::version(&p, TOOL).unwrap().as_deref(), Some("1.2.4"));
        let e = toml_edit::Document::parse(p.as_str()).unwrap_err();
        assert!(syntax::lake(&p, e).contains("already defined at (2,1)"));
        assert_eq!(
            syntax::version("bad =", TOOL).unwrap_err(),
            "(1,6) : error : Missing value after `=`."
        );
        assert_eq!(
            syntax::lake("[[x]", toml_edit::Document::parse("[[x]").unwrap_err()),
            "Reg/lakefile.toml(1,4) : error : Unexpected token found `]` (token: `closebracket`) while expecting `]]` (token: `closebracketdouble`)\n"
        );
    }

    #[test]
    fn row_shape_precedes_snapshot_decode_and_only_numeric_format_is_a_finding() {
        let name = "tools/lean-inspector-interface/M.lean";
        let response = |a: serde_json::Value, b: serde_json::Value| {
            decode(&serde_json::to_vec(&json!([{"path":name,"bytes":[a]},b])).unwrap())
        };
        assert!(
            matches!(response(json!(255),json!({"path":"other"})),Err(Error::Infrastructure(e)) if e=="invalid Reg interface source path: other")
        );
        assert!(
            matches!(response(json!(256),json!({})),Err(Error::Invalid(e)) if e=="One of the identified items was in an invalid format.")
        );
        assert!(
            matches!(response(json!(false),json!({})),Err(Error::Infrastructure(e)) if e.contains("'Number'"))
        );
        assert!(
            matches!(response(json!(255),json!({"path":name,"bytes":[]})),Err(Error::Infrastructure(e)) if e.contains("strict UTF-8"))
        );
        assert!(
            matches!(response(json!(0),json!({"path":name.to_lowercase(),"bytes":[]})),Err(Error::Infrastructure(e)) if e.contains("case-colliding"))
        );
        assert_eq!(
            decode(&serde_json::to_vec(&json!([{"path":name,"bytes":[97]}])).unwrap())
                .unwrap()
                .text(name)
                .unwrap(),
            "a"
        );
    }

    #[test]
    fn historical_reader_rejects_a_different_executable_before_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(BINARY);
        std::fs::write(&path, b"unissued").unwrap();
        let result = verify(&path);
        assert!(
            matches!(result,Err(Error::Infrastructure(s)) if s=="historical Reg Git inventory differs from the issued executable" || s=="unsupported platform for the historical Reg Git inventory")
        );
    }
}
