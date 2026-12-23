//! Canonical bytes are built from already validated TOML values. In particular,
//! includes, comments and layout do not contribute to the FILEMAP identity.
use super::{DOMAINS, MAP, Policy, Result, Snapshot, decisions, filemap, ordinal};
use crate::{policy::report_bytes_equal, source_entry::snapshot::Entry};
use toml_edit::{Item, TableLike};

fn quote(value: &str) -> String {
    let mut text = String::from("\"");
    for ch in value.chars() {
        match decisions::escape(ch as u32) {
            0 => text.push(ch),
            1 => text.push_str(&format!("\\u{:04X}", ch as u32)),
            c => {
                text.push('\\');
                text.push(char::from(c));
            }
        }
    }
    text.push('"');
    text
}

const INVALID: &str = "FILEMAP policy re-encode fixed point failed.";

fn table<'a>(row: &'a dyn TableLike, key: &str) -> Result<&'a dyn TableLike> {
    Ok(row.get(key).and_then(Item::as_table_like).ok_or(INVALID)?)
}

fn string(row: &dyn TableLike, key: &str) -> Result<String> {
    Ok(quote(row.get(key).and_then(Item::as_str).ok_or(INVALID)?))
}

fn field(text: &mut String, row: &dyn TableLike, key: &str) -> Result<()> {
    text.push_str(&format!("{key} = {}\n", string(row, key)?));
    Ok(())
}

fn list(text: &mut String, row: &dyn TableLike, key: &str) -> Result<()> {
    let array = row.get(key).and_then(Item::as_array).ok_or(INVALID)?;
    let mut values = array
        .iter()
        .map(|v| v.as_str().ok_or(INVALID))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    values.sort_by(|a, b| ordinal(a, b));
    let items = values.into_iter().map(quote).collect::<Vec<_>>();
    text.push_str(&format!("{key} = [{}]\n", items.join(", ")));
    Ok(())
}

// The loader supplies the same global ordinal row order as the lookup index.
pub(super) fn write(root: &dyn TableLike, rows: Vec<&dyn TableLike>) -> Result<Vec<u8>> {
    let mut text = String::from("schema_version = 6\n\n[residence_policy]\n");
    let residence = table(root, "residence_policy")?;
    field(&mut text, residence, "case_id")?;
    field(&mut text, residence, "desired")?;
    let count = residence
        .get("known_violation_count")
        .and_then(Item::as_integer)
        .ok_or(INVALID)?;
    text.push_str(&format!("known_violation_count = {count}\n"));
    field(&mut text, residence, "status")?;

    let kinds = table(table(root, "evidence")?, "artifact_kinds")?;
    let mut artifacts = kinds.iter().collect::<Vec<_>>();
    artifacts.sort_by(|a, b| ordinal(a.0, b.0));
    for (id, value) in artifacts {
        let kind = value.as_table_like().ok_or(INVALID)?;
        text.push_str(&format!("\n[evidence.artifact_kinds.{}]\n", quote(id)));
        field(&mut text, kind, "profile")?;
        list(&mut text, kind, "selectors")?;
        list(&mut text, kind, "path_selectors")?;
    }

    for row in rows {
        text.push_str("[[files]]\n");
        field(&mut text, row, "pattern")?;
        if row.contains_key("exclude") {
            list(&mut text, row, "exclude")?;
        }
        for key in ["kind", "admission_plane", "produced_by"] {
            field(&mut text, row, key)?;
        }
        for key in ["consumed_by", "verified_by"] {
            list(&mut text, row, key)?;
        }
        for key in ["artifact_id", "runtime_disposition"] {
            field(&mut text, row, key)?;
        }
        for key in ["mode", "history_requirement"] {
            if row.contains_key(key) {
                field(&mut text, row, key)?;
            }
        }
        for key in ["residence_violation", "digestion_source"] {
            if row.contains_key(key) {
                text.push_str(&format!("{key} = true\n"));
            }
        }
        if row.contains_key("symlink") {
            let link = table(row, "symlink")?;
            text.push_str(&format!(
                "symlink = {{ target = {}, kind = {} }}\n",
                string(link, "target")?,
                string(link, "kind")?
            ));
        }
    }
    Ok(text.into_bytes())
}

impl Policy {
    /// The vocabulary must match byte for byte. FILEMAP instead compares
    /// expanded policies and must also stand alone after serialization.
    pub(in crate::source_entry) fn check_policy_bytes(&self, snapshot: &Snapshot) -> Result<()> {
        if !snapshot
            .files
            .get(DOMAINS)
            .is_some_and(|entry| report_bytes_equal(entry.bytes(), &self.canonical_domains))
        {
            return Err(
                "Repository domain bytes do not match the validated canonical policy.".into(),
            );
        }
        let expected = &self.map.canonical;
        if !report_bytes_equal(&filemap(snapshot)?.0.canonical, expected) {
            return Err(
                "Repository FILEMAP policy differs from the validated canonical policy.".into(),
            );
        }
        let mut standalone = Snapshot::default();
        standalone.files.insert(
            MAP.into(),
            Entry {
                body: Some(expected.clone()),
                identity: None,
                mode: "100644",
            },
        );
        if !report_bytes_equal(&filemap(&standalone)?.0.canonical, expected) {
            return Err(INVALID.into());
        }
        Ok(())
    }
}
