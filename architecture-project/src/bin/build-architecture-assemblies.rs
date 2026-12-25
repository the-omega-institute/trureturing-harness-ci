//! Rebuild the managed part of the #459 architecture project from CI's #896 pack.
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Read},
    path::Path,
    process::Command,
};
use trureturing_architecture_project::{
    Result,
    policy::{ARCHITECTURE_DLL, ARCHITECTURE_PROJECT, same_bytes},
};

const COMMIT: &str = "9f4354443e8c3688fbbcc0266b1744ca8f4c9030";
const PACK_SHA256: &str = "cfb1ffdf614cdae4876e6ba2e081cc218f03054ad514e149853b9ec102373cef";
const PACK_SIZE: u64 = 3_475_026;
const SOURCE_SHA256: &str = "8f86da349b9d1a13768aea69e4bd99b679920f765dbb6f23fe25f1669a2c5241";
const VERIFIER_DLL: &str = "StrataLint.TestEvidence.dll";
const KATEX_LICENSE: &str = "tools/StrataLint.Scribe/Vendor/Katex/LICENSE";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{command:?} failed with {status}").into());
    }
    Ok(())
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    // The caller may be inside a linked worktree or running from a Git hook.
    for (key, _) in env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(key);
        }
    }
    command
        .current_dir(root)
        .env("GIT_CEILING_DIRECTORIES", root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["--no-replace-objects", "--git-dir=input.git"]);
    command
}

fn extract(pack: &Path, root: &Path, source: &Path) -> Result<()> {
    let mut bytes = Vec::new();
    fs::File::open(pack)?
        .take(PACK_SIZE + 1)
        .read_to_end(&mut bytes)?;
    let actual = hex(&Sha256::digest(&bytes));
    if !same_bytes(actual.as_bytes(), PACK_SHA256.as_bytes()) {
        return Err("architecture source pack SHA-256 mismatch".into());
    }
    // Only the authenticated bytes go to Git, even if the input path changes.
    fs::write(root.join("verified.pack"), bytes)?;
    run(git(root).args([
        "init",
        "-q",
        "--bare",
        "--template=",
        "--object-format=sha1",
    ]))?;
    fs::write(root.join("input.git/shallow"), format!("{COMMIT}\n"))?;
    run(git(root)
        .args(["index-pack", "--stdin"])
        .stdin(fs::File::open(root.join("verified.pack"))?))?;
    run(git(root)
        .args([
            "archive",
            "--format=tar",
            "--output=source.tar",
            COMMIT,
            "--",
        ])
        .args(include_str!("../../inputs.txt").lines()))?;
    tar::Archive::new(fs::File::open(root.join("source.tar"))?).unpack(source)?;
    fs::write(
        root.join("inputs.patch"),
        include_bytes!("../../inputs.patch"),
    )?;
    run(git(root).args([
        "apply",
        "--no-index",
        "--unidiff-zero",
        "--whitespace=error",
        "--directory=source",
        "inputs.patch",
    ]))?;
    verify_sources(source)
}

// Bind the entire reconstructed input, including all project files, embedded
// resources and locks. A zero-context patch alone cannot check that boundary.
fn verify_sources(root: &Path) -> Result<()> {
    let mut directories = vec![root.to_owned()];
    let mut files = BTreeSet::new();
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                directories.push(path);
            } else if kind.is_file() {
                files.insert(path.strip_prefix(root)?.as_os_str().to_owned());
            } else {
                return Err(format!("unexpected input type at {}", path.display()).into());
            }
        }
    }
    let mut hash = Sha256::new();
    for path in files {
        hash.update(path.as_encoded_bytes());
        hash.update([0]);
        hash.update(Sha256::digest(fs::read(root.join(path))?));
    }
    let actual = hex(&hash.finalize());
    if !same_bytes(actual.as_bytes(), SOURCE_SHA256.as_bytes()) {
        return Err(format!("reconstructed architecture input SHA-256 mismatch: {actual}").into());
    }
    Ok(())
}

fn build(source: &Path, outputs: &Path) -> Result<()> {
    let sdk = Command::new("dotnet")
        .current_dir(source)
        .arg("--version")
        .output()?;
    if !sdk.status.success() || std::str::from_utf8(&sdk.stdout)?.trim() != "10.0.103" {
        return Err(format!("expected .NET SDK 10.0.103, got {sdk:?}").into());
    }
    run(Command::new("dotnet")
        .current_dir(source)
        .args([
            "build",
            ARCHITECTURE_PROJECT,
            "-c",
            "Release",
            "-p:RestoreLockedMode=true",
            "-p:NuGetAudit=true",
            "-p:NuGetAuditMode=all",
            "-p:NuGetAuditLevel=low",
            "-p:UseAppHost=false",
            "-p:SatelliteResourceLanguages=en",
            "-p:ContinuousIntegrationBuild=true",
            "-p:UseSharedCompilation=false",
            "-nr:false",
        ])
        .arg(format!(
            "-p:PathMap={}=/trureturing-tools",
            source.display()
        ))
        .arg(format!("-p:OutDir={}/", outputs.display())))
}

// Both consumers load from their own directory. Keep each runtime closure
// complete, including DLLs which occur in both manifests.
fn runtime(outputs: &Path, owner: &str) -> Result<BTreeSet<String>> {
    let manifest = Path::new(owner).with_extension("deps.json");
    let deps: serde_json::Value = serde_json::from_slice(&fs::read(outputs.join(manifest))?)?;
    let target = deps["runtimeTarget"]["name"]
        .as_str()
        .ok_or("missing runtime target")?;
    let packages = deps["targets"][target]
        .as_object()
        .ok_or("missing runtime packages")?;
    let mut files = BTreeSet::new();
    for package in packages.values() {
        if let Some(runtime) = package.get("runtime") {
            for file in runtime.as_object().ok_or("invalid runtime assets")?.keys() {
                if file.ends_with(".dll") {
                    let name = Path::new(file)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .ok_or("invalid DLL path")?;
                    files.insert(name.to_owned());
                }
            }
        }
    }
    if !files.contains(owner) {
        return Err(format!("missing runtime assembly {owner}").into());
    }
    Ok(files)
}

fn install(source: &Path, outputs: &Path, destination: &Path) -> Result<()> {
    let mut tests = runtime(outputs, ARCHITECTURE_DLL)?;
    let verifier = runtime(outputs, VERIFIER_DLL)?;
    if !tests.contains("testhost.dll")
        || !verifier.contains("StrataLint.Engineering.dll")
        || !verifier.contains("StrataLint.Runtime.dll")
    {
        return Err("incomplete test host or evidence runtime".into());
    }
    // The xUnit adapter is an SDK copy item outside the runtime manifest.
    tests.insert("xunit.runner.visualstudio.testadapter.dll".into());
    for (directory, files, owner) in [
        ("project-tests/assemblies", tests, ARCHITECTURE_DLL),
        ("managed", verifier, VERIFIER_DLL),
    ] {
        let dir = destination.join(directory);
        fs::create_dir_all(&dir)?;
        for name in files {
            fs::copy(outputs.join(&name), dir.join(name))?;
        }
        let config = Path::new(owner).with_extension("runtimeconfig.json");
        fs::copy(outputs.join(&config), dir.join(config))?;
    }
    let deps = Path::new(ARCHITECTURE_DLL).with_extension("deps.json");
    fs::copy(
        outputs.join(&deps),
        destination.join("project-tests/assemblies").join(deps),
    )?;
    fs::copy(source.join("LICENSE"), destination.join("LICENSE"))?;
    fs::copy(
        source.join(KATEX_LICENSE),
        destination.join("LICENSE.KaTeX"),
    )?;
    Ok(())
}

fn check_destination(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(meta) if meta.is_dir() && fs::read_dir(path)?.next().is_none() => Ok(()),
        _ => Err("expected an empty or new output directory".into()),
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [pack, out] = args.as_slice() else {
        return Err("usage: build-architecture-assemblies INPUT_226_PACK OUTPUT_DIRECTORY".into());
    };
    let out = Path::new(out);
    let parent = out.parent().ok_or("expected an output directory")?;
    check_destination(out)?;
    let scratch = tempfile::tempdir()?;
    // MSBuild uses physical paths even when TMPDIR is a symlink.
    let root = scratch.path().canonicalize()?;
    let source = root.join("source");
    let outputs = root.join("assemblies");
    extract(Path::new(pack), &root, &source)?;
    build(&source, &outputs)?;

    // Publish the complete pair together. On Unix rename rejects nonempty directories.
    fs::create_dir_all(parent)?;
    let staging = tempfile::tempdir_in(parent)?;
    let payload = staging.path().join("payload");
    install(&source, &outputs, &payload)?;
    fs::rename(payload, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reject_a_truncated_pack_before_extracting_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let bad = root.join("short.pack");
        fs::write(&bad, b"PACK").unwrap();
        let failure = extract(&bad, root, &root.join("source")).unwrap_err();
        assert_eq!(
            failure.to_string(),
            "architecture source pack SHA-256 mismatch"
        );
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }

    #[test]
    fn accept_only_empty_or_new_destinations() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("dest");
        check_destination(&dest).unwrap();
        fs::create_dir(&dest).unwrap();
        check_destination(&dest).unwrap();
        let link = tmp.path().join("alias");
        std::os::unix::fs::symlink(&dest, &link).unwrap();
        assert!(check_destination(&link).is_err());
        fs::write(dest.join("original"), b"keep").unwrap();
        assert!(check_destination(&dest).is_err());
        assert_eq!(fs::read(dest.join("original")).unwrap(), b"keep");
    }

    #[test]
    fn select_managed_runtime_members_from_the_named_target_only() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let manifest = root.join("owner.deps.json");
        let mut deps = json!({
            "runtimeTarget": {"name": "selected"},
            "targets": {
                "selected": {
                    "package": {
                        "runtime": {"owner.dll": {}, "lib/net10.0/engine.dll": {}, "other.xml": {}},
                        "runtimeTargets": {"runtimes/other/native/library.so": {}}
                    }
                },
                "other": {"missing": {"runtime": {"other.dll": {}}}}
            }
        });
        fs::write(&manifest, deps.to_string()).unwrap();
        assert_eq!(
            runtime(root, "owner.dll").unwrap(),
            BTreeSet::from(["owner.dll".to_owned(), "engine.dll".to_owned()])
        );
        deps["runtimeTarget"]["name"] = json!("other");
        fs::write(&manifest, deps.to_string()).unwrap();
        assert!(runtime(root, "owner.dll").is_err());
        deps["runtimeTarget"]["name"] = json!("absent");
        fs::write(&manifest, deps.to_string()).unwrap();
        assert!(runtime(root, "owner.dll").is_err());
    }
}
