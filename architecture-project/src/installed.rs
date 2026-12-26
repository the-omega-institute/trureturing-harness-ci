//! Installed replay of the Linux x64 #459 reference selection on every target.
//! The budget alone follows the target platform. The caller keeps the
//! authenticated installation stable for the duration of the plan.
use crate::{
    Result,
    execution::Plan,
    native::{self, Inputs, ProjectInputs, Run},
    platform::{Assembly, PinnedReferences, ReferenceManifest},
    policy, registered_sources,
};
use sha2::{Digest, Sha256};
use std::{
    env::consts::{ARCH, OS},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

const FRAMEWORK: [u8; 32] = pin("c6f3ded3120653a13d11dca0fc04257d7da1c1f68019b4091af19019a67c89a0");
const APPLICATION: [u8; 32] =
    pin("ab52c8b8b9d40090ce6d560ade0cfb1325efdea5736b258a6b20bc20a3666deb");

const fn pin(mut hex: &str) -> [u8; 32] {
    let mut bytes = [0; 32];
    let mut i = 0;
    while i < bytes.len() {
        let (pair, rest) = hex.split_at(2);
        let Ok(byte) = u8::from_str_radix(pair, 16) else {
            panic!("invalid SHA-256 pin");
        };
        bytes[i] = byte;
        hex = rest;
        i += 1;
    }
    assert!(hex.is_empty());
    bytes
}

/// Called by the Budget producer after its single read, before decoding.
pub(crate) fn verify_budget(bytes: Vec<u8>) -> std::result::Result<Vec<u8>, String> {
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !policy::installed_budget(OS, ARCH, &digest) {
        return Err(format!(
            "Expected the issued budget.ecma335 for {OS} {ARCH}."
        ));
    }
    Ok(bytes)
}

struct Member {
    path: PathBuf,
    identity: String,
    mvid: String,
    sha256: String,
}

fn read_list(path: &Path, root: &Path, scope: &str, pin: &[u8; 32]) -> Result<Vec<Member>> {
    if !path.symlink_metadata()?.is_file() {
        return Err("expected a regular reference manifest".into());
    }
    // Bound the read by the larger pinned file plus one byte. Hash the
    // exact wire bytes before interpreting any field as an installed path.
    let mut bytes = Vec::new();
    architecture_checkout::open_regular(path)?
        .take(41_137 + 1)
        .read_to_end(&mut bytes)?;
    if !policy::same_bytes(&Sha256::digest(&bytes), pin) {
        return Err("reference manifest differs from the Linux x64 #459 selection".into());
    }
    let mut members = Vec::new();
    for line in std::str::from_utf8(&bytes)?.split_terminator('\n') {
        let fields: Vec<_> = line.split('\t').collect();
        let [group, name, identity, mvid, sha256] = fields[..] else {
            return Err("expected five manifest fields".into());
        };
        if group != scope || Path::new(name).file_name() != Some(name.as_ref()) {
            return Err("invalid reference member".into());
        }
        members.push(Member {
            path: root.join(name),
            identity: identity.into(),
            mvid: mvid.into(),
            sha256: sha256.into(),
        });
    }
    Ok(members)
}

struct Group {
    root: PathBuf,
    pin: [u8; 32],
    members: Result<Vec<Member>>,
}

impl Group {
    fn select(directory: &Path, scope: &str, pin: [u8; 32], needed: bool) -> Self {
        let root = directory.join(scope);
        let members = if needed {
            let path = directory.join(format!("{scope}.tsv"));
            read_list(&path, &root, scope, &pin)
                .map_err(|e| format!("{}: {e}", path.display()).into())
        } else {
            Ok(Vec::new())
        };
        Self { root, pin, members }
    }

    // check_lists requires two nonempty groups with matching pins before
    // any payload read. An unavailable list therefore fails at consumption,
    // preserving prior source failures and the results of independent cases.
    fn files(&self) -> Vec<Assembly<'_>> {
        self.members
            .iter()
            .flatten()
            .map(|m| Assembly {
                path: &m.path,
                identity: &m.identity,
                mvid: &m.mvid,
                sha256: &m.sha256,
            })
            .collect()
    }

    fn manifest<'a>(&'a self, files: &'a [Assembly<'a>]) -> ReferenceManifest<'a> {
        ReferenceManifest {
            root: &self.root,
            files,
            sha256: self.pin,
        }
    }
}

fn consumers() -> Vec<&'static str> {
    architecture_policy::dependencies::METHODS
        .iter()
        .map(|m| m.test_id)
        .chain(architecture_entries::METHODS.iter().map(|m| m.test_id))
        .chain([architecture_type_census::METHOD.test_id])
        .collect()
}

fn reference_directory(install: &Path) -> Result<PathBuf> {
    // Resolve a symlink before a parent step, ahead of lexical checkout reads.
    let root = if install.components().any(|p| p == Component::ParentDir) {
        install.canonicalize()?
    } else {
        install.to_owned()
    };
    Ok(root.join("architecture-reference"))
}

/// Even an empty filter can create a directory where a later repair
/// needs a file. Protect those paths without reading unselected inputs.
pub(crate) fn guard_output(install: &Path, output: &Path) -> Result<()> {
    if output.as_os_str().is_empty() || output.is_dir() {
        return Ok(());
    }
    let directory = reference_directory(install)?;
    for name in ["framework.tsv", "application.tsv", "budget.ecma335"] {
        let path = directory.join(name);
        if matches!(path.try_exists(), Ok(false)) && native::conflicts_with_file(output, &path)? {
            return Err(format!("report would create the input path {}", path.display()).into());
        }
    }
    for group in ["framework", "application"] {
        let scope = directory.join(group);
        if native::conflicts_with_member(output, &scope)? {
            return Err(format!(
                "report would prevent restoring tables in {}",
                scope.display()
            )
            .into());
        }
    }
    Ok(())
}

/// Run the selected native cases with the installed source catalog and
/// the fixed replay profile. No manifest path or digest comes from the host.
pub fn run_plan(
    install: &Path,
    host: &Path,
    git: &Path,
    plan: &Plan,
    output: Option<&Path>,
) -> Result<Run> {
    let registered = registered_sources(host, install, git)?;
    let consumers = consumers();
    let needed = policy::needs_manifests(plan.cases(), &consumers);
    if let Some(out) = output {
        guard_output(install, out)?;
    }
    let directory = reference_directory(install)?;
    let framework = Group::select(&directory, "framework", FRAMEWORK, needed);
    let application = Group::select(&directory, "application", APPLICATION, needed);
    let files = framework.files();
    let apps = application.files();
    let references = PinnedReferences {
        framework: framework.manifest(&files),
        application: application.manifest(&apps),
    };
    let inputs = ProjectInputs {
        commands: Inputs {
            checkout: host,
            git,
            lean_assembly: &directory.join("budget.ecma335"),
        },
        registered: &registered,
        assemblies: &application.root,
    };
    let run = native::execute_metadata(plan, inputs, references, output)?;
    if run.summary.exit != 0
        && plan.cases().iter().zip(&run.results).any(|(case, result)| {
            consumers.contains(&case.test_id) && matches!(result, native::CaseResult::Error(_))
        })
    {
        for group in [&framework, &application] {
            if let Err(error) = &group.members {
                let _ = writeln!(std::io::stderr(), "{error}");
            }
        }
    }
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{execution::CASES, native::CaseResult};
    use std::fs;

    #[test]
    fn only_seven_consumers_require_the_ordered_manifests() {
        let consumers = consumers();
        assert!(!policy::needs_manifests(&[], &consumers));
        let mut selected = 0;
        for &case in CASES {
            let expected = matches!(
                case.method_name,
                "EngineReferencesExactlyDeclaredDependencies"
                    | "CliReferencesExactlyConfigurationEngineScribeTestEvidenceTomlynAndTruth"
                    | "TestEvidenceReferencesOnlyIdentitySchemaAndProcessRuntime"
                    | "ConfigurationReferencesExactlyEngineAndYamlDotNet"
                    | "ScribeReferencesExactlyEngineJintQuestPdfAndTruth"
                    | "TrackedDotnetExecutableEntryPointsAreEnumerated"
                    | "ProductionTypesAreNotReferencedOnlyByTests"
            );
            assert_eq!(policy::needs_manifests(&[case], &consumers), expected);
            selected += usize::from(expected);
        }
        assert_eq!(selected, 7);
        assert!(policy::needs_manifests(CASES, &consumers));
    }

    #[test]
    fn unavailable_manifest_fails_only_at_the_selected_consumer() {
        let dir = tempfile::tempdir().unwrap();
        let host = dir.path();
        let install = host.join("install");
        let refs = install.join("architecture-reference");
        fs::create_dir_all(&refs).unwrap();
        let git = host.join("unused");
        let plan = Plan::select(|id| {
            matches!(
                id.method_name,
                "ProductionReferencePathsIncludesInvocation"
                    | "EngineReferencesExactlyDeclaredDependencies"
            )
        });
        let run = || run_plan(&install, host, &git, &plan, None).unwrap();
        for scope in ["framework", "application"] {
            let path = refs.join(format!("{scope}.tsv"));
            let dest = path.join("reports");
            assert!(run_plan(&install, host, &git, &plan, Some(&dest)).is_err());
            assert!(!path.exists());
            let missing = run();
            assert_eq!((missing.summary.executed, missing.summary.exit), (1, 2));
            assert!(matches!(
                missing.results.as_slice(),
                [CaseResult::Passed, CaseResult::Error(_)]
            ));
            fs::write(&path, b"framework\tExample.ecma335\tExample\tmvid\tsha\n").unwrap();
            assert_eq!(run().summary, missing.summary);
            fs::remove_file(&path).unwrap();
        }
        let independent =
            Plan::select(|id| id.method_name == "ProductionReferencePathsIncludesInvocation");
        assert_eq!(
            run_plan(&install, host, &git, &independent, None)
                .unwrap()
                .summary
                .exit,
            0
        );
    }

    #[test]
    fn an_unrelated_export_cannot_prevent_a_later_repair() {
        let temp = tempfile::tempdir().unwrap();
        let host = temp.path();
        let install = host.join("install");
        let git = host.join("unused");
        let refs = install.join("architecture-reference");
        fs::create_dir_all(&refs).unwrap();
        let graph =
            Plan::select(|id| id.method_name == "ProductionReferencePathsIncludesInvocation");
        let alias = host.join("alias");
        std::os::unix::fs::symlink(&refs, &alias).unwrap();
        for name in ["framework.tsv", "application.tsv", "budget.ecma335"] {
            let path = refs.join(name);
            let output = alias.join(name).join("reports");
            assert!(guard_output(&install, &path).is_err());
            assert!(run_plan(&install, host, &git, &graph, Some(&output)).is_err());
            assert!(!path.exists());
            fs::write(&path, b"unselected").unwrap();
        }
        for group in ["application", "framework"] {
            let directory = refs.join(group);
            let path = directory.join("Engine.ecma335");
            assert!(guard_output(&install, &path).is_err());
            fs::create_dir(&directory).unwrap();
            for parent in [&alias, &refs] {
                let output = parent
                    .join(group)
                    .join("Engine.ecma335/../../../../outside");
                assert!(guard_output(&install, &output).is_err());
                assert!(run_plan(&install, host, &git, &graph, Some(&output)).is_err());
                assert!(!path.exists() && !host.join("outside").exists());
            }
            assert!(guard_output(&install, &directory.join("Engine.ECMA335/logs")).is_err());
            guard_output(&install, &directory.join("reports/logs")).unwrap();
            fs::write(&path, b"restored").unwrap();
        }
        let output = host.join("reports/Engine.ecma335");
        assert_eq!(
            run_plan(&install, host, &git, &graph, Some(&output))
                .unwrap()
                .summary
                .exit,
            0
        );
    }

    #[test]
    fn budget_selection_is_target_specific() {
        let targets = [
            (
                "linux",
                "x86_64",
                "8f8d137fdbf3540ed3409521977fba5d5f436bcd9c0cf01d5822646217b2f98c",
            ),
            (
                "linux",
                "aarch64",
                "218ceb65a87d813fcfb93d4ce958c7fdd427a8f34aaeee6b1fd33f142053e2d6",
            ),
            (
                "macos",
                "aarch64",
                "4ac22288a2e5513c1b99e29b7025999a983f653f3d3fc826fee6dea64126a246",
            ),
        ];
        for (os, arch, pin) in targets {
            for (_, _, digest) in targets {
                assert_eq!(policy::installed_budget(os, arch, digest), digest == pin);
            }
            assert!(!policy::installed_budget(os, arch, &pin[1..]));
            assert!(!policy::installed_budget("macos", "x86_64", pin));
        }
        assert!(verify_budget(Vec::new()).is_err());
    }
}
