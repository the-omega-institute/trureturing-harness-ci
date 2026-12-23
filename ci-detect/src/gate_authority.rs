//! The FILEMAP verifier reads only the catalog and the entrypoints it declares.
use crate::{Result, policy, topology_projects::hash};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use toml_edit::Document;
use unicode_general_category::{GeneralCategory, get_general_category};

const CATALOG: &str = "Golden/gate-authority-roots.toml";
const SCHEMA: &str = "expected-gate-authority-v1";

#[derive(Debug, Eq, PartialEq)]
pub enum Check {
    Verified { roots: usize, digest: String },
    Stale(Vec<String>),
}

#[derive(Debug, PartialEq)]
struct Definition {
    root_id: String,
    entrypoint: String,
}

fn catalog(bytes: &[u8]) -> Result<Vec<Definition>> {
    if !bytes.ends_with(b"\n") || bytes.contains(&b'\r') || bytes.starts_with(b"\xef\xbb\xbf") {
        return Err(
            "gate authority root catalog must be strict UTF-8 without BOM/CR and end in LF".into(),
        );
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "gate authority root catalog is not strict UTF-8")?;
    let doc = Document::parse(text).map_err(|_| "gate authority root catalog is invalid TOML")?;
    let table = doc.as_table();
    if table.len() != 2 || !table.contains_key("roots") || !table.contains_key("schema") {
        return Err("catalog fields are not closed".into());
    }
    const IDENTITY: &str = "gate authority root catalog identity is invalid";
    if table["schema"].as_str() != Some("gate-authority-roots-v1") {
        return Err(IDENTITY.into());
    }
    // An inline array of objects is not an array of tables in this contract.
    let rows = table["roots"].as_array_of_tables().ok_or(IDENTITY)?;
    let mut roots = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        if row.len() != 2 || !row.contains_key("root_id") || !row.contains_key("entrypoint") {
            return Err(format!("roots[{index}] fields are not closed").into());
        }
        let required = |key: &str| {
            row[key]
                .as_str()
                .filter(|s| !s.is_empty() && s.trim() == *s)
                .map(str::to_owned)
                .ok_or_else(|| format!("roots[{index}].{key} is invalid"))
        };
        let root_id = required("root_id")?;
        let entrypoint = required("entrypoint")?;
        if !policy::repository_path(&entrypoint.encode_utf16().collect::<Vec<_>>()) {
            return Err(format!(
                "roots[{index}].entrypoint must be a normalized repository-relative path"
            )
            .into());
        }
        roots.push(Definition {
            root_id,
            entrypoint,
        });
    }
    let ordered: Vec<_> = roots
        .windows(2)
        .map(|p| p[0].root_id < p[1].root_id)
        .collect();
    if !policy::gate_catalog_ordered(roots.len(), &ordered) {
        return Err("gate authority roots must have unique UTF-8-sorted root_id values".into());
    }
    Ok(roots)
}

// The established writer uses ordinal keys, a space after separators, UTF-16
// escapes for non-BMP and blocked scalars, and one trailing LF.
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Root {
    entrypoint: String,
    entrypoint_blob_sha256: String,
    root_id: String,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Authority {
    old_build_sha256: String,
    roots: Vec<Root>,
    schema: String,
}

pub(crate) struct Canonical;
impl serde_json::ser::Formatter for Canonical {
    fn begin_array_value<W: ?Sized + Write>(&mut self, out: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { out.write_all(b", ") }
    }
    fn begin_object_key<W: ?Sized + Write>(&mut self, out: &mut W, first: bool) -> io::Result<()> {
        self.begin_array_value(out, first)
    }
    fn begin_object_value<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
        out.write_all(b": ")
    }
    fn write_char_escape<W: ?Sized + Write>(
        &mut self,
        out: &mut W,
        code: serde_json::ser::CharEscape,
    ) -> io::Result<()> {
        match code {
            serde_json::ser::CharEscape::AsciiControl(byte) => write!(out, "\\u{byte:04X}"),
            _ => serde_json::ser::CompactFormatter.write_char_escape(out, code),
        }
    }
    fn write_string_fragment<W: ?Sized + Write>(
        &mut self,
        out: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        use GeneralCategory::*;
        for c in fragment.chars() {
            if c.len_utf16() > 1
                || (!c.is_ascii()
                    && matches!(
                        get_general_category(c),
                        PrivateUse
                            | Unassigned
                            | Control
                            | SpaceSeparator
                            | LineSeparator
                            | ParagraphSeparator
                    ))
                || matches!(c, '\x7f' | '\u{feff}')
            {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(out, "\\u{unit:04X}")?;
                }
            } else {
                write!(out, "{c}")?;
            }
        }
        Ok(())
    }
}

fn digest(authority: &Authority) -> Result<String> {
    let mut bytes = SCHEMA.as_bytes().to_vec();
    bytes.push(0);
    let start = bytes.len();
    authority.serialize(&mut serde_json::Serializer::with_formatter(
        &mut bytes, Canonical,
    ))?;
    bytes.push(b'\n');
    if &serde_json::from_slice::<Authority>(&bytes[start..])? != authority {
        return Err("generated authority failed strict validation".into());
    }
    Ok(hash(&bytes))
}

fn inspect(base: &Path, roots: &[Definition], expected: Option<&[Root]>) -> Result<Vec<String>> {
    let mut findings = vec![];
    for (i, root) in roots.iter().enumerate() {
        let path = base.join(&root.entrypoint);
        let prefix = format!("root={} entrypoint={}", root.root_id, root.entrypoint);
        if !path.is_file() {
            findings.push(format!("{prefix} is missing"));
            continue;
        }
        let bytes = fs::read(path)?;
        if expected.is_some_and(|items| hash(&bytes) != items[i].entrypoint_blob_sha256) {
            findings.push(format!("{prefix} blob sha changed during check"));
            continue;
        }
        let Some((_, target)) = root
            .root_id
            .split_once('/')
            .filter(|(a, b)| !a.is_empty() && !b.is_empty())
        else {
            findings.push(format!("root={} has no target segment", root.root_id));
            continue;
        };
        let text = std::str::from_utf8(&bytes).map_err(|error| {
            let index = error.valid_up_to();
            let bad = &bytes[index..index+error.error_len().unwrap_or(bytes.len()-index)];
            let message: String = bad.iter().map(|b| format!("[{b:02X}]")).collect();
            format!("Unable to translate bytes {message} at index {index} from specified code page to Unicode.")
        })?;
        if !text.contains(target) {
            findings.push(format!("{prefix} no longer mentions target={target}"));
        }
    }
    findings.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    Ok(findings)
}

pub fn check(base: &Path) -> Result<Check> {
    let path = base.join(CATALOG);
    let declarations = catalog(&fs::read(&path)?)?;
    let stale = inspect(base, &declarations, None)?;
    if !stale.is_empty() {
        return Ok(Check::Stale(stale));
    }
    // Re-read the producer's inputs and bind its snapshot to the original definitions.
    let current = catalog(&fs::read(path)?)?;
    if current != declarations {
        return Err("generated authority failed strict validation".into());
    }
    let mut roots = Vec::with_capacity(current.len());
    for Definition {
        root_id,
        entrypoint,
    } in current
    {
        let entrypoint_blob_sha256 = hash(&fs::read(base.join(&entrypoint))?);
        roots.push(Root {
            root_id,
            entrypoint,
            entrypoint_blob_sha256,
        });
    }
    let authority = Authority {
        schema: SCHEMA.to_owned(),
        old_build_sha256: "0".repeat(64),
        roots,
    };
    let digest = digest(&authority)?;
    let stale = inspect(base, &declarations, Some(&authority.roots))?;
    if !stale.is_empty() {
        return Ok(Check::Stale(stale));
    }
    Ok(Check::Verified {
        roots: declarations.len(),
        digest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "schema = \"gate-authority-roots-v1\"\n";
    const ROW: &str = "[[roots]]\nroot_id = \"Makefile/gate\"\nentrypoint = \"Makefile\"\n";

    #[test]
    fn requires_closed_tables_order_and_normalized_paths() {
        let valid = format!("{HEADER}{ROW}");
        let earlier = ROW.replace("Makefile/gate", "A/gate");
        for input in [
            HEADER.to_string(),
            valid.trim_end().to_string(),
            valid.replace('\n', "\r\n"),
            format!("\u{feff}{valid}"),
            format!("{HEADER}extra = true\n{ROW}"),
            format!("{valid}extra = true\n"),
            valid.replace("entrypoint", "extra"),
            format!("{valid}{ROW}"),
            format!("{valid}{earlier}"),
            format!("{HEADER}roots = [{{root_id = 'Makefile/gate', entrypoint = 'Makefile'}}]\n"),
            valid.replace("Makefile/gate", " Makefile/gate"),
        ] {
            assert!(catalog(input.as_bytes()).is_err(), "{input:?}");
        }
        for path in ["", "a//b", "/a", "a/./b", "../b", "a\\\\b", "a/"] {
            assert!(
                catalog(
                    valid
                        .replace("\"Makefile\"", &format!("\"{path}\""))
                        .as_bytes()
                )
                .is_err(),
                "{path:?}"
            );
        }
        assert!(catalog(b"\xff\n").is_err());
        assert_eq!(
            catalog(format!("{HEADER}{earlier}{ROW}").as_bytes())
                .unwrap()
                .len(),
            2
        );
        assert!(!policy::gate_catalog_ordered(0, &[]));
        assert!(!policy::gate_catalog_ordered(2, &[]));
    }

    #[test]
    fn canonical_receipts_match_issued_verifier() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        fs::create_dir(base.join("Golden")).unwrap();
        fs::write(base.join("Makefile"), "gate:\n").unwrap();
        for (id, expected) in [
            (
                "Makefile/gate",
                "7a755ff3b6005b4ced4b67f80860f6e386bba7ffd27b8dce78d9b0b4da9b0418",
            ),
            (
                "\u{3b1}\\t/gate",
                "046e4d25e40640f86987eee32c1ec53223b0a00bb90f9ba2769b084b08029089",
            ),
            (
                "a\u{feff}a/gate",
                "385cfdbd63e68e2820677947c59506e33f43d304888078e150139b73fc7e89ef",
            ),
            (
                "a\\u001Ba/gate",
                "5ee18663793669827689551f6f94ef69e9396c75caac1ec460182b071cbdc20f",
            ),
        ] {
            fs::write(
                base.join(CATALOG),
                format!("{HEADER}{ROW}").replace("Makefile/gate", id),
            )
            .unwrap();
            assert_eq!(
                check(base).unwrap(),
                Check::Verified {
                    roots: 1,
                    digest: expected.to_owned()
                }
            );
        }
    }

    #[test]
    fn checks_the_same_entrypoint_before_and_after_production() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let data = format!("{HEADER}{ROW}");
        let defs = catalog(data.as_bytes()).unwrap();
        fs::create_dir(base.join("Golden")).unwrap();
        fs::write(base.join(CATALOG), data).unwrap();
        let path = base.join("Makefile");
        let stale = |message: &str| {
            Check::Stale(vec![format!(
                "root=Makefile/gate entrypoint=Makefile {message}"
            )])
        };
        assert_eq!(check(base).unwrap(), stale("is missing"));
        fs::write(&path, "other\n").unwrap();
        assert_eq!(
            check(base).unwrap(),
            stale("no longer mentions target=gate")
        );
        fs::write(&path, [0xff]).unwrap();
        assert!(check(base).is_err());
        fs::write(&path, "gate: test\n").unwrap();
        let original = Root {
            entrypoint: "Makefile".into(),
            entrypoint_blob_sha256: hash(b"gate:\n"),
            root_id: "Makefile/gate".into(),
        };
        assert_eq!(
            Check::Stale(inspect(base, &defs, Some(&[original])).unwrap()),
            stale("blob sha changed during check")
        );
    }
}
