use super::{
    RegistryError,
    entry::{Kind, Plane},
    load_registry, ordinal,
};
use crate::selftest_namespace::FileMapGlob;
use std::fmt::Write;

pub(crate) struct FileMap {
    pub text: String,
    data: Vec<(FileMapGlob, Vec<FileMapGlob>)>,
}

impl FileMap {
    pub fn is_data(&self, path: &str) -> bool {
        self.data.iter().any(|(pattern, excluded)| {
            pattern.matches(path) && !excluded.iter().any(|p| p.matches(path))
        })
    }
}

fn quote(s: &str) -> String {
    serde_json::to_string(s).expect("a string always serializes")
}
fn field(out: &mut String, key: &str, value: &str) {
    writeln!(out, "{key} = {}", quote(value)).unwrap();
}
fn list<'a>(out: &mut String, key: &str, items: impl IntoIterator<Item = &'a String>) {
    let mut names: Vec<_> = items.into_iter().collect();
    names.sort_by(|a, b| ordinal(a, b));
    let values = names
        .into_iter()
        .map(|s| quote(s))
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(out, "{key} = [{values}]").unwrap();
}

// FileMapCanonicalWriter's field order is the public digest contract.
pub(crate) fn read_filemap() -> crate::Result<FileMap> {
    let mut registry = load_registry().map_err(|error| match error {
        RegistryError::Infrastructure(message) | RegistryError::Finding { message, .. } => message,
    })?;
    let mut text = String::from("schema_version = 6\n\n[residence_policy]\n");
    for key in ["case_id", "desired", "known_violation_count", "status"] {
        let value = &registry.residence[key];
        if let Some(s) = value.as_str() {
            field(&mut text, key, s);
        } else {
            writeln!(text, "{key} = {}", value.as_integer().unwrap()).unwrap();
        }
    }
    registry.evidence.sort_by(|a, b| ordinal(&a.name, &b.name));
    for kind in registry.evidence {
        writeln!(text, "\n[evidence.artifact_kinds.{}]", quote(&kind.name)).unwrap();
        field(&mut text, "profile", &kind.profile);
        list(&mut text, "selectors", &kind.selectors);
        list(&mut text, "path_selectors", &kind.scopes);
    }
    let mut data = Vec::new();
    for entry in registry.entries {
        let exclusions = entry.excluded();
        if entry.kind == Kind::Data {
            data.push((
                FileMapGlob::compile(&entry.row.pattern)?,
                exclusions
                    .iter()
                    .map(|pattern| FileMapGlob::compile(pattern))
                    .collect::<Result<Vec<_>, _>>()?,
            ));
        }
        text.push_str("[[files]]\n");
        field(&mut text, "pattern", &entry.row.pattern);
        if !exclusions.is_empty() {
            list(&mut text, "exclude", &exclusions);
        }
        field(&mut text, "kind", entry.kind.name());
        field(
            &mut text,
            "admission_plane",
            match entry.plane {
                Plane::Judge => "judge",
                Plane::Content => "content",
            },
        );
        field(&mut text, "produced_by", &entry.row.produced_by);
        list(&mut text, "consumed_by", &entry.consumers);
        list(&mut text, "verified_by", &entry.verifiers);
        field(&mut text, "artifact_id", &entry.artifact);
        field(
            &mut text,
            "runtime_disposition",
            &entry.row.runtime_disposition,
        );
        if let Some(mode) = entry.mode {
            field(&mut text, "mode", &mode);
        }
        if let Some(history) = entry.history {
            field(&mut text, "history_requirement", &history);
        }
        if entry.residence_violation {
            text.push_str("residence_violation = true\n");
        }
        if entry.digestion_source {
            text.push_str("digestion_source = true\n");
        }
        if let Some(link) = entry.link {
            writeln!(
                text,
                "symlink = {{ target = {}, kind = {} }}",
                quote(&link.target),
                quote(if link.directory { "directory" } else { "file" })
            )
            .unwrap();
        }
    }
    Ok(FileMap { text, data })
}
