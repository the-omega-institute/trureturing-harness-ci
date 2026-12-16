//! Check the caller's captured link targets without reopening the checkout.
use super::{
    ROOT, RegistryError, Result,
    conform::below,
    entry::{self, Link, Pattern},
    facts::{FileKind, Mode, WorktreeRow},
    source,
};
use std::collections::HashMap;

pub(super) fn validate<'a>(
    present: &[&WorktreeRow],
    by_path: &HashMap<&str, &WorktreeRow>,
    declared: impl Fn(&str) -> Option<&'a Link>,
) -> Result<()> {
    let links: Vec<_> = present
        .iter()
        .filter(|row| row.kind == FileKind::Symlink)
        .collect();
    for row in &links {
        let path = row.path.as_str();
        let reject = |reason| format!("non-regular repository entry {path}: {reason}");
        let link = declared(path)
            .filter(|link| row.link_target.as_ref() == Some(&link.target))
            .ok_or_else(|| reject("symlink target must exactly match its FILEMAP declaration"))?;
        let target = link.resolved.as_str();
        if links
            .iter()
            .any(|row| target == row.path || below(target, &row.path))
        {
            return Err(reject(
                "symlink target must have no symlink ancestors or chains",
            ));
        }
        if link.directory {
            let mut members = present
                .iter()
                .filter(|row| below(&row.path, target))
                .peekable();
            if !crate::policy::plain_directory(
                by_path.contains_key(target),
                members.peek().is_some(),
                members.any(|row| row.kind != FileKind::Regular),
            ) {
                return Err(reject(
                    "target directory must contain plain files, all present in the same snapshot",
                ));
            }
        } else if !by_path.contains_key(target) {
            return Err(reject(
                "plain target file must be present in the same snapshot",
            ));
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    regular: Vec<String>,
    links: Vec<(String, String)>,
    documents: Vec<(String, String)>,
}

fn problem(error: RegistryError) -> String {
    match error {
        RegistryError::Infrastructure(message) | RegistryError::Finding { message, .. } => message,
    }
}

pub fn check_snapshot(input: impl std::io::Read) -> Result<()> {
    let snapshot: Snapshot = serde_json::from_reader(input).map_err(|e| e.to_string())?;
    if snapshot.links.is_empty() {
        return Ok(());
    }
    let mut rows = Vec::new();
    for (path, target) in snapshot.regular.into_iter().map(|path| (path, None)).chain(
        snapshot
            .links
            .into_iter()
            .map(|(path, target)| (path, Some(target))),
    ) {
        if path.contains(['\\', '\0'])
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(format!("invalid snapshot path {path}"));
        }
        let (kind, mode) = if target.is_some() {
            (FileKind::Symlink, Mode::Symlink)
        } else {
            (FileKind::Regular, Mode::Plain)
        };
        rows.push(WorktreeRow {
            path,
            index_mode: None,
            kind,
            effective_mode: Some(mode),
            link_target: target,
            published_contents: None,
        });
    }
    let present: Vec<_> = rows.iter().collect();
    let by_path: HashMap<_, _> = rows.iter().map(|row| (row.path.as_str(), row)).collect();
    if rows.len() != by_path.len() {
        return Err("duplicate snapshot path".into());
    }
    let mut contents = HashMap::new();
    for (path, text) in snapshot.documents {
        if !by_path
            .get(path.as_str())
            .is_some_and(|row| row.kind == FileKind::Regular)
            || !super::conform::is_policy_path(&path)
            || contents.insert(path, text).is_some()
        {
            return Err("invalid or duplicate FILEMAP input".into());
        }
    }
    let documents = source::collect(|name, _| {
        let path = format!("Meta/{name}");
        let text = contents
            .get(&path)
            .ok_or_else(|| format!("plain FILEMAP missing from snapshot: {path}"))?;
        source::parse_bytes(text.as_bytes(), &path)
    })?;
    let mut rules = Vec::new();
    let mut declared = HashMap::new();
    for (path, doc) in &documents {
        let Some(files) = doc.get("files") else {
            continue;
        };
        for (i, table) in source::tables(files, path)?.into_iter().enumerate() {
            let location = format!("{path}:files[{i}]");
            let pattern = table
                .get("pattern")
                .and_then(toml::Value::as_str)
                .ok_or("invalid file pattern")?;
            rules.push((
                Pattern::parse(pattern).map_err(problem)?,
                entry::exclusions(table, &location).map_err(problem)?,
            ));
            if table.contains_key("symlink") {
                let link = entry::parse_link(table, &location)?;
                if declared.insert(pattern, link).is_some() {
                    return Err(format!("duplicate link declaration {pattern}"));
                }
            }
        }
    }
    for path in declared.keys() {
        let count = rules
            .iter()
            .filter(|(include, exclude)| {
                include.matches(path) && !exclude.iter().any(|p| p.matches(path))
            })
            .count();
        if !crate::policy::link_covered(count) {
            return Err(super::invalid(
                ROOT,
                format!("symlink path {path} must match exactly one FILEMAP entry"),
            ));
        }
    }
    validate(&present, &by_path, |path| declared.get(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FRAGMENT: &str = "Meta/FILEMAP.alias.toml";
    const POLICY: &str = "schema_version = 6\ninclude = ['FILEMAP.alias.toml']\n";
    const RULE: &str = "schema_version = 6\n[[files]]\npattern = 'alias'\nruntime_disposition = 'committed-source'\nsymlink = { target = 'real', kind = 'directory' }\n";

    fn sample() -> serde_json::Value {
        json!({"regular":[ROOT,FRAGMENT,"real/a"],"links":[["alias","real"]],"documents":[[ROOT,POLICY],[FRAGMENT,RULE]]})
    }
    fn check(value: serde_json::Value) -> Result<()> {
        check_snapshot(value.to_string().as_bytes())
    }

    #[test]
    fn uses_only_the_snapshot() {
        check(sample()).unwrap();
        check(json!({"regular":[],"links":[],"documents":[]})).unwrap();
        let mut file = sample();
        file["regular"][2] = json!("real");
        file["documents"][1][1] = json!(RULE.replace("directory", "file"));
        check(file).unwrap();
    }
    #[test]
    fn rejects_bad_policy_and_missing_targets() {
        for (key, value) in [
            ("links", json!([["alias", "other"]])),
            ("links", json!([["alias", "real"], ["real/a", "other"]])),
            ("regular", json!([ROOT, FRAGMENT])),
            ("regular", json!([ROOT, FRAGMENT, "real", "real/a"])),
            ("regular", json!([ROOT, FRAGMENT, "real/a", "real/a"])),
            ("documents", json!([[ROOT, POLICY]])),
            (
                "documents",
                json!([[ROOT, POLICY], [FRAGMENT, "schema_version = 6\n"]]),
            ),
            (
                "documents",
                json!([
                    [ROOT, POLICY],
                    [FRAGMENT, format!("{RULE}[[files]]\npattern = '*'\n")]
                ]),
            ),
            (
                "documents",
                json!([
                    [ROOT, POLICY],
                    [FRAGMENT, RULE.replace("committed-source", "absent")]
                ]),
            ),
        ] {
            let mut bad = sample();
            bad[key] = value;
            assert!(check(bad.clone()).is_err(), "{bad}");
        }
    }
}
