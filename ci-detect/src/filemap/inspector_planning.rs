//! Supply the downstream modules that Scribe reads from its registered planning graph.
use super::{Registry, Result, compiled_judge, facts, lean_report, release, scope::Scope};
use crate::{policy, sha256_hex};
use serde::Deserialize;
use std::{fmt::Write, os::fd::OwnedFd, path::Path};

const PROFILE: &str = ".config/mise/conf.d/compiled-judge-runtime.toml";
const BINDING: &str = "Meta/ReportProducers/inspector-planning-sources.json";
const DIGEST: &str = "TRURETURING_FILEMAP_INSPECTOR_PLANNING_SHA256";
const MANIFEST: &str = "inspector-planning-files.txt";
const TOOL: &str = "trureturing-compiled-judge-runtime";

#[derive(Deserialize)]
struct Binding {
    schema: String,
    manifest_sha256: String,
    files_sha256: String,
}

fn registration(path: &str) -> Option<&'static str> {
    const FIXTURE: &str = "tools/lean-inspector/InformationSourceFixture.lean";
    if path == FIXTURE {
        return Some(FIXTURE);
    }
    if !path.ends_with(".lean") {
        return None;
    }
    if path.starts_with("tools/lean-inspector/LeanInformationAuditRegAnalysis/") {
        Some("tools/lean-inspector/LeanInformationAuditRegAnalysis/**/*.lean")
    } else if path.starts_with("tools/lean-inspector/LeanInformationAuditRegTests/") {
        Some("tools/lean-inspector/LeanInformationAuditRegTests/**/*.lean")
    } else {
        None
    }
}

fn sources(
    package: &OwnedFd,
    binding: &Binding,
    expected: &str,
    select: impl Fn(&str) -> bool,
) -> Result<Vec<(String, Vec<u8>)>> {
    if binding.schema != "inspector-planning-sources-v1"
        || !policy::tools_release_digest(expected.as_bytes())
        || binding.files_sha256 != expected
    {
        return Err(format!(
            "{BINDING}: unexpected planning source digest or schema"
        ));
    }
    let manifest =
        release::verified_package_member(package, MANIFEST, Some(0o644), &binding.manifest_sha256)?;
    let manifest = std::str::from_utf8(&manifest).map_err(|e| format!("{MANIFEST}: {e}"))?;
    let mut previous = "";
    let mut records = String::new();
    let mut files = Vec::new();
    for name in manifest
        .strip_suffix('\n')
        .ok_or_else(|| format!("{MANIFEST}: missing final newline"))?
        .split('\n')
    {
        if name <= previous
            || !facts::repo_path(name)
            || !name.ends_with(".lean")
            || !(name.starts_with("tools/lean-inspector/")
                || name.starts_with("tools/lean-inspector-interface/"))
        {
            return Err(format!("{MANIFEST}: invalid planning source {name}"));
        }
        let bytes = release::read_package_file(package, name, Some(0o644))?
            .ok_or_else(|| format!("missing Inspector planning source {name}"))?;
        writeln!(
            records,
            "{name}\0{mode}\0{hash}",
            mode = "100644",
            hash = sha256_hex(&bytes)
        )
        .unwrap();
        if select(name) {
            files.push((name.to_owned(), bytes));
        }
        previous = name;
    }
    if sha256_hex(records.as_bytes()) != binding.files_sha256 {
        return Err(format!(
            "{BINDING}: planning sources differ from their registered digest"
        ));
    }
    Ok(files)
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let Some(value) = std::env::var_os(DIGEST) else {
        return Ok(());
    };
    let selected = |path: &str| {
        registration(path)
            .is_some_and(|pattern| registry.registered_judge_program_pattern(path, pattern))
    };
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|r| r.path == PROFILE))
        || scope
            .paths
            .as_ref()
            .is_some_and(|paths| !paths.iter().any(|p| selected(p)))
    {
        return Ok(());
    }
    let expected = value
        .to_str()
        .ok_or_else(|| format!("{DIGEST}: expected SHA-256"))?;
    let host = release::open_root(root)?;
    let binding = serde_json::from_slice(&release::read_plain_source(&host, BINDING)?)
        .map_err(|e| format!("{BINDING}: {e}"))?;
    let tool = compiled_judge::selected_tool(root, TOOL)?;
    let (platform, asset, _) = compiled_judge::runtime_platform()?;
    compiled_judge::verify_runtime_pin(&tool, platform, asset)?;
    let directory = std::path::absolute(root).map_err(|e| e.to_string())?;
    let executable = lean_report::scoped_executable(
        &directory,
        PROFILE,
        "http:trureturing-compiled-judge-runtime",
        TOOL,
    )?;
    let package = release::open_root(executable.parent().unwrap())?;
    let files = sources(&package, &binding, expected, |p| {
        scope.includes(p) && selected(p)
    })?;
    super::workspace_package::supply_plain_snapshot(root, rows, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn inspector_planning_checks_every_registered_module_before_supplying_a_subset() {
        let directory = tempfile::tempdir().unwrap();
        let fixture = "tools/lean-inspector/InformationSourceFixture.lean";
        let nonselected = "tools/lean-inspector/Inspector.lean";
        let manifest = format!("{fixture}\n{nonselected}\n");
        let root = directory.path();
        fs::create_dir_all(root.join("tools/lean-inspector")).unwrap();
        fs::write(root.join(MANIFEST), &manifest).unwrap();
        let mut records = String::new();
        for name in [fixture, nonselected] {
            fs::write(root.join(name), name).unwrap();
            writeln!(
                records,
                "{name}\0{mode}\0{hash}",
                mode = "100644",
                hash = sha256_hex(name.as_bytes())
            )
            .unwrap();
        }
        let binding = Binding {
            schema: "inspector-planning-sources-v1".into(),
            manifest_sha256: sha256_hex(manifest.as_bytes()),
            files_sha256: sha256_hex(records.as_bytes()),
        };
        let package = release::open_root(root).unwrap();
        let observe = || {
            sources(&package, &binding, &binding.files_sha256, |p| {
                registration(p).is_some()
            })
        };
        assert_eq!(
            observe().unwrap(),
            vec![(fixture.into(), fixture.as_bytes().to_vec())]
        );
        fs::write(root.join(nonselected), "changed").unwrap();
        assert!(observe().is_err());
        fs::write(root.join(nonselected), nonselected).unwrap();
        fs::set_permissions(root.join(nonselected), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(observe().is_err());
        fs::remove_file(root.join(nonselected)).unwrap();
        assert!(observe().is_err());
        fs::write(root.join(nonselected), nonselected).unwrap();
        assert_eq!(observe().unwrap().len(), 1);
        fs::write(root.join(MANIFEST), format!("{fixture}\n")).unwrap();
        assert!(observe().is_err());
    }
}
