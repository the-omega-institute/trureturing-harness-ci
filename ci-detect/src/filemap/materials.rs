use super::{entry::Pattern, ordinal};
use crate::policy;
use serde::Deserialize;
use std::collections::HashSet;

/// The admission engine supplies the declaration and inventory from the same
/// snapshot. Historical checks must never look up paths in today's worktree.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckMaterials {
    paths: HashSet<String>,
    materials: Option<Vec<Option<String>>>,
    material_excludes: Option<Vec<Option<String>>>,
}

fn patterns<'a>(
    entries: &'a Option<Vec<Option<String>>>,
    check: &str,
) -> Result<Vec<(&'a str, Pattern)>, String> {
    let invalid = || format!("missing or duplicate registered execution/build inputs: {check}");
    let entries = entries.as_ref().ok_or_else(invalid)?;
    if entries.iter().collect::<HashSet<_>>().len() != entries.len() {
        return Err(invalid());
    }
    entries
        .iter()
        .map(|entry| {
            let text = entry.as_deref().unwrap_or_default();
            if entry.is_none() || text.contains(':') {
                return Err(format!("invalid registered input: {check}: {text}"));
            }
            let pattern =
                Pattern::parse(text).map_err(|_| format!("unsafe FILEMAP pattern: {text}"))?;
            Ok((text, pattern))
        })
        .collect()
}

impl CheckMaterials {
    pub fn select(self, check: &str) -> Result<Vec<String>, String> {
        let includes = patterns(&self.materials, check)?;
        let excludes = patterns(&self.material_excludes, check)?;
        let excluded = |path: &str| excludes.iter().any(|(_, pattern)| pattern.matches(path));
        let literals = || {
            includes
                .iter()
                .map(|(path, _)| *path)
                .filter(|path| !path.contains('*'))
        };
        if let Some(path) = literals().find(|path| excluded(path)) {
            return Err(format!(
                "conflicting required registered input and exclusion: {check}: {path}"
            ));
        }
        if let Some(path) = literals().find(|path| !self.paths.contains(*path)) {
            return Err(format!("registered input is absent: {check}: {path}"));
        }
        let mut selected = if includes.iter().all(|(path, _)| !path.contains('*')) {
            literals().map(String::from).collect()
        } else {
            self.paths
                .into_iter()
                .filter(|path| {
                    policy::registered_material_selected(
                        includes.iter().any(|(_, pattern)| pattern.matches(path)),
                        excluded(path),
                    )
                })
                .collect::<Vec<_>>()
        };
        selected.sort_unstable_by(|left, right| ordinal(left, right));
        Ok(selected)
    }
}

#[cfg(test)]
mod tests {
    use super::CheckMaterials;
    use serde_json::{Value, json};

    fn select(materials: Value, excludes: Value) -> Result<Vec<String>, String> {
        let input = json!({
            "paths": ["root.txt", "nested/a.txt", "nested/sub/b.txt", "nested/skip.txt",
                      "nested/𐀀.txt", "nested/\u{e000}.txt"],
            "materials": materials,
            "material_excludes": excludes
        });
        serde_json::from_value::<CheckMaterials>(input)
            .unwrap()
            .select("SL-003")
    }

    #[test]
    fn matches_literal_and_recursive_inputs_in_ordinal_order() {
        assert_eq!(
            select(
                json!(["root.txt", "nested/**/*.txt", "nested/a.txt"]),
                json!(["nested/skip.txt"])
            )
            .unwrap(),
            [
                "nested/a.txt",
                "nested/sub/b.txt",
                "nested/𐀀.txt",
                "nested/\u{e000}.txt",
                "root.txt"
            ]
        );
        assert!(select(json!([]), json!([])).unwrap().is_empty());
        assert_eq!(
            select(json!(["root.txt"]), json!([])).unwrap(),
            ["root.txt"]
        );
    }

    #[test]
    fn rejects_invalid_declarations_and_requires_literal_paths() {
        for (inc, exc, error) in [
            (
                json!(["root.txt", "root.txt"]),
                json!([]),
                "missing or duplicate",
            ),
            (
                json!(["absent.txt", "*.txt"]),
                json!([]),
                "registered input is absent",
            ),
            (
                json!(["absent.txt", "root.txt"]),
                json!(["*.txt"]),
                "conflicting required",
            ),
            (json!(["../unsafe"]), json!([]), "unsafe FILEMAP pattern"),
            (json!(["x:y"]), json!([]), "invalid registered input"),
            (json!([null]), json!([]), "invalid registered input"),
            (json!(["*.txt"]), Value::Null, "missing or duplicate"),
        ] {
            assert!(select(inc, exc).unwrap_err().starts_with(error));
        }
    }
}
