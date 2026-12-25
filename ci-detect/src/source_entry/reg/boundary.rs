use super::{
    INSPECTOR, Snapshot, imports, interface, matches, module, resolve, string, strings, syntax,
    tables,
};
use crate::{
    git_release,
    policy::{self, registration},
    source_entry::{process, scoped::Finding},
};
use indexmap::IndexSet;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};
use toml_edit::TableLike;

pub(super) const LAKE: &str = "Reg/lakefile.toml";
type Edges = IndexSet<(String, String)>;

#[derive(Debug)]
pub(super) enum Error {
    Invalid(String),
    Infrastructure(String),
    Unavailable,
    Deferred,
}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self::Infrastructure(message)
    }
}

pub(super) type Result<T> = std::result::Result<T, Error>;

fn field<'a>(table: &'a dyn TableLike, key: &str, default: &'a str) -> Result<&'a str> {
    string(table, key, default)
        .ok_or_else(|| Error::Invalid(format!("{key} must be a nonempty string")))
}

fn package(
    snapshot: &Snapshot,
    table: &dyn TableLike,
    edges: &mut Edges,
    modules: &mut HashMap<String, String>,
    implementation: &impl Fn(&str) -> bool,
) -> Result<IndexSet<String>> {
    let rows = |key| {
        tables(table, key)
            .ok_or_else(|| Error::Invalid(format!("{key} must be an array of tables")))
    };
    let list = |table: &dyn TableLike, key: &str, default| {
        strings(table, key, default)
            .ok_or_else(|| Error::Invalid(format!("{key} must be an array of strings")))
    };
    // Both arrays are materialized before the first require. Target fields
    // are read only after requires, defaults and the package directory.
    let libs = rows("lean_lib")?;
    let exes = rows("lean_exe")?;
    for req in rows("require")? {
        let name = field(req, "name", "")?;
        let path = match req.get("path").and_then(|v| v.as_str()) {
            Some(relative) => resolve("Reg", relative).map_err(Error::Invalid)?,
            None => String::new(),
        };
        if registration::implementation_edge(
            name == "leanInspector",
            path == "tools/lean-inspector",
        ) {
            edges.insert((LAKE.into(), format!("require:{name}:{path}")));
        }
    }
    for default in list(table, "defaultTargets", vec![])? {
        if registration::implementation_edge(
            implementation(default.split([':', '/']).next().unwrap_or_default()),
            default.starts_with("leanInspector/"),
        ) {
            edges.insert((LAKE.into(), format!("defaultTarget:{default}")));
        }
    }

    let paths = || snapshot.files.keys().filter(|p| p.ends_with(".lean"));
    for path in paths() {
        modules.insert(module(path), path.clone());
    }
    let package = resolve("Reg", field(table, "srcDir", ".")?).map_err(Error::Invalid)?;
    let mut sources = IndexSet::new();
    for (targets, kind) in [(libs, "library"), (exes, "executable")] {
        for target in targets {
            let name = field(target, "name", "")?;
            let directory =
                resolve(&package, field(target, "srcDir", ".")?).map_err(Error::Invalid)?;
            let executable = kind == "executable";
            let (roots, globs) = if executable {
                (vec![field(target, "root", name)?.to_owned()], vec![])
            } else {
                (
                    list(target, "roots", vec![name.to_owned()])?,
                    list(target, "globs", vec![format!("{name}.*")])?,
                )
            };
            if registration::implementation_edge(
                implementation(name),
                directory == "tools/lean-inspector" || directory.starts_with(INSPECTOR),
            ) {
                edges.insert((LAKE.into(), format!("{kind}:{name}:{directory}")));
            }
            let prefix = if directory.is_empty() {
                directory
            } else {
                format!("{directory}/")
            };
            for path in paths() {
                let Some(local) = path
                    .strip_prefix(&prefix)
                    .and_then(|s| s.strip_suffix(".lean"))
                else {
                    continue;
                };
                let key = local.replace('/', ".");
                let root = roots.contains(&key);
                if registration::target(
                    root,
                    !root && globs.iter().any(|g| matches(&key, g)),
                    executable,
                ) {
                    modules.insert(key, path.clone());
                    sources.insert(path.clone());
                }
            }
        }
    }
    Ok(sources)
}

// None runs only CanReadHistoricalClosure. A protected rule pass has a
// reader but no worktree. A current pass additionally has a worktree.
pub(super) fn walk(
    snapshot: &Snapshot,
    mut reader: Option<interface::Reader<'_>>,
) -> Result<Edges> {
    let historical = reader.is_none();
    let mut edges = Edges::new();
    let Some(lake) = snapshot.files.get(LAKE) else {
        return Ok(edges);
    };
    let text = process::strict(lake.bytes())?;
    let document = toml_edit::Document::parse(text).map_err(|error| {
        if historical {
            Error::Deferred
        } else {
            Error::Invalid(syntax::lake(text, error))
        }
    })?;
    let roots = [
        "LeanInformationAudit",
        "LeanInformationAuditAnalysis",
        "LeanInformationAuditRegTests",
        "LeanInformationAuditRegAnalysis",
    ]
    .map(|root| root.encode_utf16().collect::<Vec<_>>());
    let roots = roots.each_ref().map(Vec::as_slice);
    let implementation =
        |name: &str| registration::forbidden(&name.encode_utf16().collect::<Vec<_>>(), &roots);
    let mut modules = HashMap::new();
    let sources = package(
        snapshot,
        document.as_table(),
        &mut edges,
        &mut modules,
        &implementation,
    )?;
    let mut pending: Vec<_> = sources.into_iter().collect();
    let mut visited = HashSet::new();
    let mut supplement = Snapshot::default();
    while let Some(path) = pending.pop() {
        if !visited.insert(path.clone()) {
            continue;
        }
        let file = snapshot
            .files
            .get(&path)
            .or_else(|| supplement.files.get(&path))
            .ok_or_else(|| Error::Invalid(format!("missing package dependency source {path}")))?;
        if historical && !policy::historical_body(git_release::tool(&path), file.body.is_some()) {
            return Err(Error::Unavailable);
        }
        let text = process::strict(file.bytes())?;
        let header = if historical {
            imports::header(text).ok_or(Error::Deferred)?
        } else {
            imports::strict(text).map_err(Error::Invalid)?
        };
        for import in header {
            let interface = import.starts_with("LeanInformationAuditInterface.");
            if registration::request_interface(
                reader.is_some(),
                interface,
                reader.is_some() && interface && modules.contains_key(&import),
            ) && let Some(read) = reader.take()
            {
                supplement = read.read(snapshot)?;
                for extra in supplement.files.keys() {
                    modules
                        .entry(module(extra))
                        .or_insert_with(|| extra.clone());
                }
            }
            let dependency = modules.get(&import);
            let judge = implementation(&import);
            let inspector = !judge && dependency.is_some_and(|p| p.starts_with(INSPECTOR));
            let required = import == "Reg"
                || import.starts_with("Reg.")
                || interface
                || import.starts_with("D5.");
            match policy::historical_edge(judge, inspector, dependency.is_some(), required) {
                1 => {
                    if let Some(found) = dependency {
                        pending.push(found.clone());
                    }
                }
                2 => {
                    return Err(Error::Invalid(format!(
                        "missing package dependency {import} imported by {path}"
                    )));
                }
                _ if registration::implementation_edge(judge, inspector) => {
                    edges.insert((path.clone(), format!("import:{import}")));
                }
                _ => {}
            }
        }
    }
    Ok(edges)
}

pub(in crate::source_entry) fn evaluate(
    base: &Snapshot,
    current: &Snapshot,
    root: &Path,
    managed: &Path,
) -> crate::source_entry::Result<Vec<Finding>> {
    let mut rows = Vec::new();
    let before = walk(
        base,
        Some(interface::Reader {
            root: None,
            managed,
        }),
    );
    let (old, new) = match before.and_then(|old| {
        walk(
            current,
            Some(interface::Reader {
                root: Some(root),
                managed,
            }),
        )
        .map(|new| (old, new))
    }) {
        Ok(edges) => edges,
        Err(Error::Invalid(message)) => {
            return Ok(vec![Finding::new(
                LAKE,
                &format!("REG-IMPLEMENTATION: {message}"),
                None,
            )]);
        }
        Err(Error::Infrastructure(message)) => return Err(message),
        Err(Error::Unavailable | Error::Deferred) => {
            return Err("unexpected historical source probe".into());
        }
    };
    let mut added: Vec<_> = new.difference(&old).collect();
    added.sort_by(|(p, a), (q, b)| {
        p.encode_utf16()
            .cmp(q.encode_utf16())
            .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
    });
    for (path, dependency) in added {
        rows.push(Finding::new(
            path,
            &format!("REG-IMPLEMENTATION: forbidden dependency {dependency}"),
            None,
        ));
    }
    let mut owners = BTreeMap::new();
    for (path, _) in &old {
        owners
            .entry(path.encode_utf16().collect::<Vec<_>>())
            .or_insert((path, 0usize))
            .1 += 1;
    }
    for (path, total) in owners.into_values() {
        let remaining = new.iter().filter(|(owner, _)| owner == path).count();
        // An expanded interface is not a debt owner in either original snapshot.
        let equal = current.files.get(path).and_then(|a| {
            base.files
                .get(path)
                .map(|b| policy::report_bytes_equal(a.bytes(), b.bytes()))
        });
        if registration::block_debt(equal, total, remaining) {
            rows.push(Finding::new(
                path,
                "REG-IMPLEMENTATION: changed debt owner must strictly reduce dependencies",
                None,
            ));
        }
        rows.push(Finding::new(
            path,
            &format!("REG-IMPLEMENTATION debt: base={total}, candidate={remaining}"),
            Some(0),
        ));
    }
    Ok(rows)
}
