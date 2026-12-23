//! The historical projection and SL-001 read the same Lake package closure.
//! Only the rule resolves missing interfaces and reports package errors.
mod boundary;
mod interface;
mod syntax;
pub(super) use boundary::evaluate;
pub(super) mod imports;
use super::snapshot::Snapshot;
use toml_edit::TableLike;

const INSPECTOR: &str = "tools/lean-inspector/";
const INTERFACE: &str = "tools/lean-inspector-interface/";

// LeanImportClosure.ModuleName does not strip the programming src/ prefix.
pub(in crate::source_entry) fn module(path: &str) -> String {
    let stem = path
        .strip_prefix(INSPECTOR)
        .or_else(|| path.strip_prefix(INTERFACE))
        .unwrap_or(path);
    stem.strip_suffix(".lean").unwrap_or(stem).replace('/', ".")
}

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

fn resolve(directory: &str, relative: &str) -> Result<String, String> {
    if relative.starts_with('/') || relative.contains('\\') {
        return Err("package source must be a repository-relative path".into());
    }
    let mut segments = Vec::new();
    for part in directory.split('/').chain(relative.split('/')) {
        match part {
            "" | "." => (),
            ".." => {
                segments
                    .pop()
                    .ok_or("package source escapes the repository")?;
            }
            part => segments.push(part),
        }
    }
    Ok(segments.join("/"))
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
    snapshot.files.get(boundary::LAKE)?;
    match boundary::walk(snapshot, None) {
        Ok(_) => Some(true),
        Err(boundary::Error::Unavailable) => Some(false),
        Err(_) => None,
    }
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

    fn findings(before: &Snapshot, after: &Snapshot) -> Vec<(String, String, Option<i32>)> {
        let dir = tempfile::tempdir().unwrap();
        evaluate(before, after, dir.path(), dir.path())
            .unwrap()
            .into_iter()
            .map(|f| {
                (
                    String::from_utf16(&f.path.unwrap()).unwrap(),
                    String::from_utf16(&f.message.unwrap()).unwrap(),
                    f.effect,
                )
            })
            .collect()
    }

    #[test]
    fn lake_targets_are_checked_before_requires_and_a_later_error_discards_earlier_edges() {
        let mut state = Snapshot::default();
        let empty = Snapshot::default();
        for (config, reason) in [
            (
                "lean_lib=42\nlean_exe=1\nrequire=0",
                "lean_lib must be an array of tables",
            ),
            (
                "lean_lib=[{name=1}]\nlean_exe=1\nrequire=0",
                "lean_exe must be an array of tables",
            ),
            (
                "require=[{name='leanInspector'}]\ndefaultTargets=['']",
                "defaultTargets must be an array of strings",
            ),
            (
                "require=[{name='x',path='../../tool'}]",
                "package source escapes the repository",
            ),
        ] {
            add(&mut state, boundary::LAKE, Some(config));
            assert_eq!(
                findings(&empty, &state),
                [(
                    boundary::LAKE.into(),
                    format!("REG-IMPLEMENTATION: {reason}"),
                    None
                )]
            );
        }
        add(
            &mut state,
            boundary::LAKE,
            Some(
                "require=[{name='x',path='../tools/lean-inspector'}]\ndefaultTargets=['leanInspector/X']\n[[lean_exe]]\nname='Run'\nsrcDir='../tools/lean-inspector'",
            ),
        );
        let rows = findings(&empty, &state);
        assert_eq!(rows.len(), 3);
        for (row, end) in rows.iter().zip([
            "defaultTarget:leanInspector/X",
            "executable:Run:tools/lean-inspector",
            "require:x:tools/lean-inspector",
        ]) {
            assert!(row.1.ends_with(end));
        }
    }

    #[test]
    fn package_roots_override_module_names_and_a_cycle_is_visited_once() {
        let mut state = Snapshot::default();
        add(
            &mut state,
            boundary::LAKE,
            Some("[[lean_lib]]\nname='Alias'\nroots=['R','Hidden']\nglobs=['Tree.+']"),
        );
        for (name, body) in [
            ("Reg/R.lean", "import Hidden\nimport Other"),
            ("tools/lean-inspector/Hidden.lean", "import 3"),
            ("Reg/Hidden.lean", "import R\nimport LeanInformationAudit.A"),
            ("Reg/Tree.lean", "import 3"),
            ("Reg/Tree/A.lean", "import LeanInformationAuditRegTests"),
            ("tools/lean-inspector/Other.lean", "import 3"),
        ] {
            add(&mut state, name, Some(body));
        }
        let rows = findings(&Snapshot::default(), &state);
        assert_eq!(rows.len(), 3);
        for (row, (path, end)) in rows.iter().zip([
            ("Reg/Hidden.lean", "import:LeanInformationAudit.A"),
            ("Reg/R.lean", "import:Other"),
            ("Reg/Tree/A.lean", "import:LeanInformationAuditRegTests"),
        ]) {
            assert_eq!(row.0, path);
            assert!(row.1.ends_with(end));
        }
    }

    #[test]
    fn debt_is_per_original_owner_with_new_edges_first_and_deleted_owners_observed() {
        let make = |drop: bool| {
            let mut state = Snapshot::default();
            add(&mut state, boundary::LAKE, Some("[[lean_lib]]\nname='R'"));
            if !drop {
                add(
                    &mut state,
                    "Reg/R/A.lean",
                    Some("import LeanInformationAudit.A"),
                );
            }
            add(
                &mut state,
                "Reg/R/B.lean",
                Some(if drop {
                    "import LeanInformationAudit.C\nimport LeanInformationAudit.C"
                } else {
                    "import LeanInformationAudit.B"
                }),
            );
            state
        };
        let rows = findings(&make(false), &make(true));
        assert_eq!(rows.len(), 4);
        assert!(rows[0].1.ends_with("import:LeanInformationAudit.C"));
        assert!(rows[1].1.ends_with("base=1, candidate=0"));
        assert!(
            rows[2]
                .1
                .ends_with("changed debt owner must strictly reduce dependencies")
        );
        assert!(rows[3].1.ends_with("base=1, candidate=1"));
        assert_eq!(
            rows.iter().map(|x| x.2).collect::<Vec<_>>(),
            [None, Some(0), None, Some(0)]
        );
    }

    #[test]
    fn a_listed_pin_or_interface_suppresses_even_a_broken_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = Snapshot::default();
        for (p, text) in [
            (boundary::LAKE, "[[lean_lib]]\nname='R'"),
            ("Reg/R.lean", "import LeanInformationAuditInterface.Model"),
            (".config/mise/conf.d/reg-interface.toml", ""),
            ("Reg/lake-manifest.json", "null"),
        ] {
            add(&mut state, p, Some(text));
        }
        assert!(readable(&state));
        assert!(
            evaluate(&state, &Snapshot::default(), dir.path(), dir.path())
                .unwrap_err()
                .contains("'Object'")
        );
        for path in [
            "Meta/tools-release.json",
            "tools/lean-inspector-interface/Extra.lean",
        ] {
            state.inventory.clear();
            state.inventory.insert(path.into(), None);
            assert!(
                findings(&state, &Snapshot::default())[0]
                    .1
                    .contains("missing package dependency")
            );
            assert!(
                findings(&Snapshot::default(), &state)[0]
                    .1
                    .contains("missing package dependency")
            );
        }
    }
}
