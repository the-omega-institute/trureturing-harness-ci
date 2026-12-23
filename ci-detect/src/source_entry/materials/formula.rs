//! Installed SL-015 literal resolution. An invalid declaration becomes a
//! finding. Process and deferred string-access failures escape the delegate.
use super::{
    ANALYZER, ANALYZERS, Failure, Materials, PUBLISHED, REGISTRY, Snapshot, declaration_for,
    digest, document_members, document_string, member_with, process, registry, select_registered,
};
use crate::source_entry::{git::PIN, managed_json};
use Failure::{Infrastructure, Invalid};
use indexmap::IndexMap;
use serde_json::json;
use std::{collections::HashMap, path::Path, sync::Arc};

const TOWER: &str = "tools/TOWER.yaml";
const ID: &str = "SL-015";
type Hashes = HashMap<String, String>;
type Read<T> = std::result::Result<T, Failure>;

pub(in crate::source_entry) fn formula_inputs(
    snapshot: &Snapshot,
    managed: &Path,
) -> Read<Materials> {
    let path = registry(snapshot);
    let file = snapshot
        .files
        .get(path)
        .ok_or_else(|| Invalid(format!("missing check material registration: {path}: {ID}")))?;
    let text = process::strict(file.bytes()).map_err(Infrastructure)?;
    let read = || {
        check_tokens(text.as_bytes(), super::Shape::Record(super::MANIFEST), "$")?;
        let check = declaration_for(text, path, ID)?;
        select_registered(snapshot, managed, path, text, check, ID)
    };
    read().map_err(|error| match error {
        Invalid(message) => Invalid(format!(
            "invalid check material registration: {path}: {ID}: {message}"
        )),
        other => other,
    })
}

// Serializer conversion can fail before the end of the object. A DOM
// reader instead validates all syntax before looking at any property.
fn check_tokens(bytes: &[u8], shape: super::Shape, path: &str) -> super::Result<()> {
    let view = super::document_text(bytes);
    let text = view.as_ref();
    let mut reader = super::Prefix {
        evidence: false,
        text,
        rest: text,
        original: Some(bytes),
        base_declarations: false,
        probe: None,
        formula_path: Some(path.to_owned()),
    };
    reader.value(shape, path, 0)?;
    reader.whitespace();
    if !reader.rest.is_empty() {
        return Err(
            reader.unexpected("is invalid after a single JSON value. Expected end of data.")
        );
    }
    Ok(())
}

pub(in crate::source_entry) fn formula_document(
    text: &str,
) -> super::Result<&serde_json::value::RawValue> {
    check_tokens(text.as_bytes(), super::Shape::Skip, "")?;
    super::raw_document(text, super::Shape::Skip)
}

fn hashes(raw: &[u8], analyzer: bool) -> Read<Hashes> {
    let mut result = HashMap::new();
    let decode = |v: &[u8]| {
        document_string(v).map_err(|e| {
            if analyzer {
                Infrastructure(e)
            } else {
                Invalid(format!("invalid published_materials string: {e}"))
            }
        })
    };
    let kind = if analyzer {
        "analyzer"
    } else {
        "published_materials"
    };
    for (key, token) in document_members(raw)? {
        let name = decode(key)?.expect("property name");
        if !analyzer && !PUBLISHED.contains(&name.as_str()) {
            return Err(Invalid(format!("unknown published_materials path: {name}")));
        }
        let invalid = || Invalid(format!("invalid or duplicate {kind} digest: {name}"));
        if analyzer && !ANALYZERS.contains(&name.as_str()) || !token.starts_with(b"\"") {
            return Err(invalid());
        }
        let hash = decode(token)?.filter(|s| digest(s)).ok_or_else(invalid)?;
        if result.contains_key(&name) {
            return Err(invalid());
        }
        result.insert(name, hash);
    }
    if analyzer && result.len() != ANALYZERS.len() {
        return Err(Invalid("expected all three analyzer digests".into()));
    }
    Ok(result)
}

fn analyzer_hashes(bytes: &[u8]) -> Read<Hashes> {
    let text = process::strict(bytes).map_err(Infrastructure)?;
    let invalid = || Invalid("expected managed-analyzer-inputs-v1 with files".into());
    let read = || {
        let value = formula_document(text)?;
        if !value.get().starts_with('{') {
            return Err(invalid());
        }
        let entries = document_members(value.get().as_bytes())?;
        let mut files = None;
        let mut schema = None;
        for (k, v) in &entries {
            match document_string(k).map_err(Infrastructure)?.as_deref() {
                Some("schema") => schema = Some(*v),
                Some("files") => files = Some(*v),
                _ => (),
            }
        }
        if entries.len() != 2 || files.is_none() {
            return Err(invalid());
        }
        let s = schema.ok_or_else(invalid)?;
        let f = files.ok_or_else(invalid)?;
        if !s.starts_with(b"\"")
            || document_string(s).map_err(Infrastructure)?.as_deref()
                != Some("managed-analyzer-inputs-v1")
            || !f.starts_with(b"{")
        {
            return Err(invalid());
        }
        hashes(f, true)
    };
    read().map_err(|e| match e {
        Invalid(m) => Invalid(format!("invalid analyzer declaration: {ANALYZER}: {m}")),
        other => other,
    })
}

// Both SL-003 and SL-015 inspect the object shape before decoding each key
// and digest in declaration order. A later invalid escape must not win.
pub(super) fn published_digests(raw: &[u8]) -> Read<Hashes> {
    if !raw.starts_with(b"{") {
        return Err(Invalid("published_materials must be an object".into()));
    }
    hashes(raw, false)
}

fn published_hashes(
    snapshot: &Snapshot,
    managed: &Path,
    path: &str,
    text: &str,
    includes: &[String],
) -> Read<Hashes> {
    if path != REGISTRY {
        return Ok(Hashes::new());
    }
    let pinned = snapshot.files.contains_key(PIN) || snapshot.index_mode(PIN).is_some();
    if pinned {
        let Some(pin) = snapshot.files.get(PIN).and_then(|e| e.body.as_deref()) else {
            return Ok(Hashes::new());
        };
        if !includes.iter().any(|s| s == TOWER) || snapshot.files.contains_key(TOWER) {
            return Ok(Hashes::new());
        }
        let request = managed_json::encode(&json!({
            "pin":process::strict(pin).map_err(Infrastructure)?,
            "tracked":snapshot.index_mode(TOWER).is_some(),
            "observed":snapshot.inventory.contains_key(TOWER),
        }))
        .map_err(Infrastructure)?;
        let reply = call(managed, "published-tower", &request, 64 * 1024)?;
        if reply.code != 0 {
            return Err(Invalid(format!(
                "TOWER membership: {}",
                String::from_utf8_lossy(&reply.error).trim_end()
            )));
        }
        check_tokens(&reply.data, super::Shape::Boolean, "$")?;
        if !serde_json::from_slice::<bool>(&reply.data).map_err(|e| Invalid(e.to_string()))? {
            return Ok(Hashes::new());
        }
    }
    let value = formula_document(text)?;
    let mut found = None;
    for (k, v) in document_members(value.get().as_bytes())? {
        if document_string(k).map_err(Infrastructure)?.as_deref() == Some("published_materials")
            && found.replace(v).is_some()
        {
            return Err(Invalid("duplicate published_materials declaration".into()));
        }
    }
    let Some(raw) = found else {
        return Ok(Hashes::new());
    };
    let mut map = published_digests(raw)?;
    if pinned {
        map.retain(|path, _| path == TOWER);
    }
    Ok(map)
}

fn call(
    managed: &Path,
    command: &str,
    input: &[u8],
    limit: usize,
) -> Read<process::Output<Vec<u8>>> {
    let exe = managed.with_file_name("trureturing-admission");
    if command == "material-sources" && (!exe.is_absolute() || !exe.is_file()) {
        return Err(Infrastructure(
            "missing installed material source selector".into(),
        ));
    }
    let name = exe
        .to_str()
        .ok_or_else(|| Infrastructure("invalid admission executable path".into()))?;
    process::helper(&managed.join(""), name, &[command], input, limit).map_err(Infrastructure)
}

fn choices(managed: &Path, rows: &[serde_json::Value]) -> Read<Vec<i32>> {
    let data = managed_json::encode(&rows).map_err(Infrastructure)?;
    let reply = call(managed, "material-sources", &data, 64 * 1024 * 1024)?;
    if reply.code != 0 || !reply.error.is_empty() {
        return Err(Infrastructure(
            "installed material source selection failed".into(),
        ));
    }
    decode_choices(&reply.data, rows.len())
}

fn decode_choices(data: &[u8], count: usize) -> Read<Vec<i32>> {
    check_tokens(data, super::Shape::Array("System.Int32"), "$")?;
    let invalid = || Infrastructure("invalid installed material source selection".into());
    let values = serde_json::from_slice::<Option<Vec<&serde_json::value::RawValue>>>(data)
        .map_err(|_| invalid())?
        .filter(|v| v.len() == count)
        .ok_or_else(invalid)?;
    values
        .into_iter()
        .map(|v| {
            v.get()
                .parse::<i32>()
                .ok()
                .filter(|n| (0..=3).contains(n))
                .ok_or_else(invalid)
        })
        .collect()
}

pub(super) fn members(
    snapshot: &Snapshot,
    managed: &Path,
    path: &str,
    text: &str,
    includes: &[String],
) -> Read<IndexMap<String, Arc<[u8]>>> {
    let issued = published_hashes(snapshot, managed, path, text, includes)?;
    let analyzer = snapshot.files.get(ANALYZER).filter(|_| {
        includes.iter().any(|s| ANALYZERS.contains(&s.as_str()))
            && !snapshot.files.contains_key(PIN)
            && !ANALYZERS
                .iter()
                .any(|&p| snapshot.inventory.contains_key(p) || snapshot.files.contains_key(p))
    });
    let mut result = IndexMap::new();
    if analyzer.is_none() && issued.is_empty() {
        return Ok(result);
    }
    let literals: Vec<_> = includes.iter().filter(|s| !s.contains('*')).collect();
    let rows: Vec<_> = literals
        .iter()
        .map(|&p| {
            json!({
                "local":snapshot.files.contains_key(p),
                "indexed":snapshot.index_mode(p).is_some(),
                "analyzer":analyzer.is_some() && ANALYZERS.contains(&p.as_str()),
                "issued":issued.contains_key(p),
            })
        })
        .collect();
    let mut cached = None;
    for (p, choice) in literals.into_iter().zip(choices(managed, &rows)?) {
        let missing = || {
            Infrastructure(format!(
                "The given key '{p}' was not present in the dictionary."
            ))
        };
        let hash = match choice {
            0 => continue,
            1 => {
                if cached.is_none() {
                    let file = analyzer.ok_or_else(|| {
                        Infrastructure(
                            "Object reference not set to an instance of an object.".into(),
                        )
                    })?;
                    cached = Some(analyzer_hashes(file.bytes())?);
                }
                cached.as_ref().and_then(|m| m.get(p)).ok_or_else(missing)?
            }
            2 => issued.get(p).ok_or_else(missing)?,
            _ => return Err(Invalid(format!("registered input is absent: {ID}: {p}"))),
        };
        let bytes = member_with(managed, p, hash, choice == 1, |bytes| {
            process::strict(bytes).map(|_| ())
        })?;
        result.insert(p.clone(), bytes);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choices_validate_all_conversions_before_range_and_length() {
        for (data, expected) in [
            ("[5,null]", "System.Int32. Path: $[1]"),
            ("[2,]", "reader options. Path: $[1]"),
            ("[1]x", "Expected end of data. Path: $[1]"),
            ("false", "System.Int32[]. Path: $"),
            ("[2.0]", "System.Int32. Path: $[0]"),
            ("[2147483648]", "System.Int32. Path: $[0]"),
        ] {
            assert!(
                matches!(decode_choices(data.as_bytes(),1),Err(Invalid(m)) if m.contains(expected))
            );
        }
        for data in ["null", "[]", "[4]", "[1,2]"] {
            assert!(matches!(
                decode_choices(data.as_bytes(), 1),
                Err(Infrastructure(_))
            ));
        }
        assert_eq!(decode_choices(b"[0,1,2,3]", 4).ok(), Some(vec![0, 1, 2, 3]));
    }

    #[test]
    fn declaration_reads_before_missing_fields_and_reports_next_index() {
        for (text, expected) in [
            (r#"{"checks":[null x]}"#, "$.checks[1]"),
            (r#"{"schema":42}"#, "$.schema"),
            (
                r#"{"checks":[{"materials":["a"}]}"#,
                "$.checks[0].materials[1]",
            ),
            (
                r#"{"checks":[{"id":"abc","id":"def"}]}"#,
                "Duplicate property 'id'",
            ),
        ] {
            assert!(
                check_tokens(
                    text.as_bytes(),
                    super::super::Shape::Record(super::super::MANIFEST),
                    "$"
                )
                .unwrap_err()
                .contains(expected)
            );
        }
    }
}
