//! Rebuild the three test projects and their real verifier from CI's #896 source pack.
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, env, fs, path::Path, process::Command};
use trureturing_check_fast::{ASSEMBLIES, MATERIALS, Result, filter, policy::same_bytes};

const SOURCE: &str = "9f4354443e8c3688fbbcc0266b1744ca8f4c9030";
const SHA256: &str = "cfb1ffdf614cdae4876e6ba2e081cc218f03054ad514e149853b9ec102373cef";

fn run(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{command:?} failed with {status}").into());
    }
    Ok(())
}

fn extract(pack: &Path, root: &Path, source: &Path) -> Result<()> {
    let bytes = fs::read(pack)?;
    let actual = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if !same_bytes(actual.as_bytes(), SHA256.as_bytes()) {
        return Err("check-fast source pack SHA-256 mismatch".into());
    }
    fs::write(root.join("verified.pack"), bytes)?;
    let git = || {
        let mut command = Command::new("git");
        command
            .current_dir(root)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .args(["--no-replace-objects", "--git-dir=input.git"]);
        command
    };
    run(git().args([
        "init",
        "-q",
        "--bare",
        "--template=",
        "--object-format=sha1",
    ]))?;
    fs::write(root.join("input.git/shallow"), format!("{SOURCE}\n"))?;
    run(git()
        .args(["index-pack", "--stdin"])
        .stdin(fs::File::open(root.join("verified.pack"))?))?;
    run(git()
        .args([
            "archive",
            "--format=tar",
            "--output=source.tar",
            SOURCE,
            "--",
        ])
        .args(include_str!("../../inputs.txt").lines()))?;
    tar::Archive::new(fs::File::open(root.join("source.tar"))?).unpack(source)?;
    Ok(())
}

fn build(source: &Path, outputs: &Path) -> Result<()> {
    for owner in ASSEMBLIES {
        run(Command::new("dotnet")
            .current_dir(source)
            .arg("build")
            .arg(format!("tools/tests/{owner}/{owner}.csproj"))
            .args([
                "-c",
                "Release",
                "-p:RestoreLockedMode=true",
                "-p:UseAppHost=false",
                "-p:SatelliteResourceLanguages=en",
                "-nr:false",
            ])
            .arg(format!(
                "-p:PathMap={}=/trureturing-tools",
                source.display()
            ))
            .arg(format!("-p:OutDir={}/", outputs.display())))?;
    }
    Ok(())
}

// Use SDK runtime manifests for the original shared DLL layout. The adapter
// is supplied as a copy item, outside the NuGet runtime assets.
fn dependencies(outputs: &Path, assembly: &str) -> Result<BTreeSet<String>> {
    let deps: serde_json::Value =
        serde_json::from_slice(&fs::read(outputs.join(format!("{assembly}.deps.json")))?)?;
    let target = deps["runtimeTarget"]["name"]
        .as_str()
        .ok_or("missing runtime target")?;
    let packages = deps["targets"][target]
        .as_object()
        .ok_or("missing runtime packages")?;
    let mut names = BTreeSet::new();
    for package in packages.values() {
        if let Some(runtime) = package.get("runtime") {
            for file in runtime.as_object().ok_or("invalid runtime assets")?.keys() {
                if file.ends_with(".dll") {
                    names.insert(file.rsplit('/').next().unwrap().to_owned());
                }
            }
        }
    }
    if !names.contains(&format!("{assembly}.dll")) {
        return Err(format!("missing runtime assembly {assembly}").into());
    }
    Ok(names)
}

fn package(source: &Path, outputs: &Path, binary: &Path, out: &Path) -> Result<()> {
    let shared = dependencies(outputs, "StrataLint")?;
    let mut tests = BTreeSet::from(["xunit.runner.visualstudio.testadapter.dll".to_owned()]);
    for owner in ASSEMBLIES {
        tests.extend(dependencies(outputs, owner)?);
        tests.insert(format!("{owner}.deps.json"));
        tests.insert(format!("{owner}.runtimeconfig.json"));
    }
    if !shared.contains("StrataLint.TestEvidence.dll") || !tests.contains("testhost.dll") {
        return Err("missing test host or test evidence assembly".into());
    }
    let makefile = fs::read_to_string(source.join("tools/Makefile"))?;
    let selection = filter(&makefile)?;
    let staged = tempfile::NamedTempFile::new_in(out.parent().ok_or("expected an archive path")?)?;
    let mut archive = tar::Builder::new(GzEncoder::new(staged.as_file(), Compression::default()));
    let mut add = |name: &str, bytes: &[u8]| -> Result<()> {
        let mut header = tar::Header::new_ustar();
        header.set_mode(if name == "trureturing-admission" {
            0o755
        } else {
            0o644
        });
        header.set_size(bytes.len() as u64);
        archive.append_data(&mut header, name, bytes)?;
        Ok(())
    };
    add("trureturing-admission", &fs::read(binary)?)?;
    add("LICENSE", &fs::read(source.join("LICENSE"))?)?;
    add(
        "LICENSE.KaTeX",
        &fs::read(source.join("tools/StrataLint.Scribe/Vendor/Katex/LICENSE"))?,
    )?;
    add("check-fast/filter", selection.as_bytes())?;
    for (path, directory) in MATERIALS {
        add(
            &format!("{directory}/{path}"),
            &fs::read(source.join(path))?,
        )?;
    }
    for file in &shared {
        add(&format!("managed/{file}"), &fs::read(outputs.join(file))?)?;
    }
    let config = "StrataLint.TestEvidence.runtimeconfig.json";
    add(
        &format!("managed/{config}"),
        &fs::read(outputs.join(config))?,
    )?;
    for file in tests.difference(&shared) {
        add(
            &format!("check-fast/assemblies/{file}"),
            &fs::read(outputs.join(file))?,
        )?;
    }
    archive.into_inner()?.finish()?;
    staged.persist_noclobber(out)?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [pack, out] = args.as_slice() else {
        return Err("usage: package-check-fast tools-226.pack OUTPUT.tar.gz".into());
    };
    // MSBuild uses physical paths even when the temporary directory is a link.
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let source = root.join("source");
    let outputs = root.join("assemblies");
    extract(Path::new(pack), &root, &source)?;
    build(&source, &outputs)?;
    let binary = env::current_exe()?.with_file_name("trureturing-admission");
    package(&source, &outputs, &binary, Path::new(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_source_is_refused_before_git() {
        let root = tempfile::tempdir().unwrap();
        let pack = root.path().join("input");
        let src = root.path().join("src");
        for bytes in [b"".as_slice(), b"PACK"] {
            fs::write(&pack, bytes).unwrap();
            assert_eq!(
                extract(&pack, root.path(), &src).unwrap_err().to_string(),
                "check-fast source pack SHA-256 mismatch"
            );
            assert!(!src.exists());
            assert!(!root.path().join("verified.pack").exists());
        }
    }

    #[test]
    fn select_only_the_named_runtime_and_require_the_owner() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("Tests.deps.json");
        fs::write(&file, br#"{"runtimeTarget":{"name":"sdk"},"targets":{"sdk":{"tests":{"runtime":{"Tests.dll":{},"lib/net10.0/Shared.dll":{}}}},"other":{"unused":{"runtime":{"Extra.dll":{}}}}}}"#).unwrap();
        assert_eq!(
            dependencies(root.path(), "Tests").unwrap(),
            BTreeSet::from(["Tests.dll".into(), "Shared.dll".into()])
        );
        fs::write(
            &file,
            br#"{"runtimeTarget":{"name":"sdk"},"targets":{"sdk":{}}}"#,
        )
        .unwrap();
        assert!(dependencies(root.path(), "Tests").is_err());
    }
}
