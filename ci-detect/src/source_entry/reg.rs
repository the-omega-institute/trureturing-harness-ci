//! CanReadHistoricalClosure. Only a reachable tool with an unread body
//! disqualifies the historical projection. Normal rule errors stay deferred.
mod imports;
use super::snapshot::Snapshot;
use crate::{git_release, policy};
use indexmap::IndexSet;
use std::collections::{HashMap, HashSet};
use toml_edit::{Document, TableLike};

const INSPECTOR: &str = "tools/lean-inspector/";
const INTERFACE: &str = "tools/lean-inspector-interface/";

fn tables<'a>(table: &'a dyn TableLike, key: &str) -> Option<Vec<&'a dyn TableLike>> {
    let Some(item) = table.get(key) else {
        return Some(vec![]);
    };
    if let Some(array) = item.as_array_of_tables() {
        return Some(array.iter().map(|row| row as &dyn TableLike).collect());
    }
    item.as_array()?
        .iter()
        .map(|v| Some(v.as_inline_table()? as &dyn TableLike))
        .collect()
}

fn string<'a>(table: &'a dyn TableLike, key: &str, default: &'a str) -> Option<&'a str> {
    let value = match table.get(key) {
        None => default,
        Some(v) => v.as_str()?,
    };
    (!value.is_empty()).then_some(value)
}

fn strings(table: &dyn TableLike, key: &str, default: Vec<String>) -> Option<Vec<String>> {
    let Some(item) = table.get(key) else {
        return Some(default);
    };
    item.as_array()?
        .iter()
        .map(|v| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
        .collect()
}

fn resolve(directory: &str, relative: &str) -> Option<String> {
    if relative.starts_with('/') || relative.contains('\\') {
        return None;
    }
    let mut segments = Vec::new();
    for part in directory.split('/').chain(relative.split('/')) {
        match part {
            "" | "." => (),
            ".." => {
                segments.pop()?;
            }
            part => segments.push(part),
        }
    }
    Some(segments.join("/"))
}

fn matches(module: &str, pattern: &str) -> bool {
    if let Some(root) = pattern.strip_suffix(".*") {
        module == root
            || module
                .strip_prefix(root)
                .is_some_and(|s| s.starts_with('.'))
    } else if let Some(root) = pattern.strip_suffix(".+") {
        module
            .strip_prefix(root)
            .is_some_and(|s| s.starts_with('.'))
    } else {
        module == pattern
    }
}

// None indicates the original format/Lean parse exception, handled by the rule.
fn collect(snapshot: &Snapshot) -> Option<bool> {
    let config = snapshot.files.get("Reg/lakefile.toml")?;
    let document = Document::parse(std::str::from_utf8(config.bytes()).ok()?).ok()?;
    let table = document.as_table();
    for req in tables(table, "require")? {
        string(req, "name", "")?;
        if let Some(path) = req.get("path").and_then(|v| v.as_str()) {
            resolve("Reg", path)?;
        }
    }
    strings(table, "defaultTargets", vec![])?;
    let mut modules = HashMap::new();
    let paths = || {
        snapshot
            .files
            .keys()
            .map(String::as_str)
            .filter(|p| p.ends_with(".lean"))
    };
    for path in paths() {
        let name = path
            .strip_prefix(INSPECTOR)
            .or_else(|| path.strip_prefix(INTERFACE))
            .unwrap_or(path);
        modules.insert(name.strip_suffix(".lean")?.replace('/', "."), path);
    }
    let package = resolve("Reg", string(table, "srcDir", ".")?)?;
    let mut sources = IndexSet::new();
    for kind in ["lean_lib", "lean_exe"] {
        for target in tables(table, kind)? {
            let name = string(target, "name", "")?;
            let mut directory = resolve(&package, string(target, "srcDir", ".")?)?;
            if !directory.is_empty() {
                directory.push('/');
            }
            let (roots, globs) = if kind == "lean_exe" {
                (vec![string(target, "root", name)?.to_owned()], vec![])
            } else {
                (
                    strings(target, "roots", vec![name.to_owned()])?,
                    strings(target, "globs", vec![format!("{name}.*")])?,
                )
            };
            for path in paths() {
                let Some(local) = path.strip_prefix(&directory) else {
                    continue;
                };
                let module = local.strip_suffix(".lean")?.replace('/', ".");
                if roots.contains(&module) || globs.iter().any(|g| matches(&module, g)) {
                    modules.insert(module, path);
                    sources.insert(path);
                }
            }
        }
    }
    let roots = [
        "LeanInformationAudit",
        "LeanInformationAuditAnalysis",
        "LeanInformationAuditRegTests",
        "LeanInformationAuditRegAnalysis",
    ]
    .map(|root| root.encode_utf16().collect::<Vec<_>>());
    let roots = roots.each_ref().map(Vec::as_slice);
    let mut pending: Vec<_> = sources.into_iter().collect();
    let mut visited = HashSet::new();
    while let Some(path) = pending.pop() {
        if !visited.insert(path) {
            continue;
        }
        let entry = snapshot.files.get(path)?;
        if !policy::historical_body(git_release::tool(path), entry.body.is_some()) {
            return Some(false);
        }
        for import in imports::header(std::str::from_utf8(entry.bytes()).ok()?)? {
            let dependency = modules.get(&import).copied();
            let implementation =
                policy::registration::forbidden(&import.encode_utf16().collect::<Vec<_>>(), &roots);
            let required = import == "Reg"
                || ["Reg.", "LeanInformationAuditInterface.", "D5."]
                    .iter()
                    .any(|r| import.starts_with(r));
            match policy::historical_edge(
                implementation,
                dependency.is_some_and(|p| p.starts_with(INSPECTOR)),
                dependency.is_some(),
                required,
            ) {
                1 => pending.push(dependency?),
                2 => return None,
                _ => (),
            }
        }
    }
    Some(true)
}

pub(super) fn readable(snapshot: &Snapshot) -> bool {
    collect(snapshot).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::super::snapshot::Entry;
    use super::*;
    use std::sync::Arc;

    fn add(snapshot: &mut Snapshot, path: &str, body: Option<&str>) {
        snapshot.files.insert(
            path.to_owned(),
            Entry {
                body: body.map(|text| Arc::from(text.as_bytes())),
                identity: None,
                mode: "100644",
                indexed: false,
            },
        );
    }

    #[test]
    fn only_reachable_unavailable_tool_bodies_force_archive_loading() {
        let mut s = Snapshot::default();
        let tool = "tools/scripts/Test.lean";
        add(
            &mut s,
            "Reg/lakefile.toml",
            Some("[[lean_lib]]\nname='Reg'\nsrcDir='..'"),
        );
        add(&mut s, tool, None);
        add(&mut s, "D5/A.lean", Some("import tools.scripts.Test"));
        add(&mut s, "tools/lean-inspector/Private.lean", None);
        add(
            &mut s,
            "Reg/Main.lean",
            Some("import LeanInformationAudit.X\nimport Private"),
        );
        assert_eq!(collect(&s), Some(true));
        add(&mut s, "Reg/Main.lean", Some("import D5.A"));
        assert!(!readable(&s));
        add(&mut s, tool, Some(""));
        assert_eq!(collect(&s), Some(true));
        add(&mut s, tool, Some("import Reg.Main"));
        assert!(readable(&s));
        add(&mut s, tool, None);
        assert!(!readable(&s));
        for text in [
            "import Reg.Missing",
            "import tools.scripts.Test /-",
            "import «",
        ] {
            add(&mut s, "Reg/Main.lean", Some(text));
            assert_eq!(collect(&s), None);
            assert!(readable(&s));
        }
        add(&mut s, "Reg/lakefile.toml", Some("[[lean_lib]"));
        assert!(readable(&s));
    }
}
