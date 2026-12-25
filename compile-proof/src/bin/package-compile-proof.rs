//! Build the installed compiler fixtures from the two authenticated CI assets.
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path, process::Command};
use trureturing_admission::same_bytes;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SNAPSHOT: &str = "9f4354443e8c3688fbbcc0266b1744ca8f4c9030";
const PACK: &str = "cfb1ffdf614cdae4876e6ba2e081cc218f03054ad514e149853b9ec102373cef";
const RESTORE: &str = "5140e1a1fb4d1aeb33ef4afef64d96118b6b88869e3637fbcca2e026be3447af";
const PROJECTS: [&str; 4] = [
    "StrataLint.Engine",
    "StrataLint.Engineering",
    "StrataLint.Runtime",
    "Trureturing.Truth",
];
const FIXTURES: [&str; 12] = [
    "Directory.Build.props",
    "Directory.Packages.props",
    "global.json",
    "tools/tests/Directory.Build.props",
    "tools/Architecture/BannedSymbols.Determinism.txt",
    "tools/Architecture/BannedSymbols.Guid.txt",
    "tools/Architecture/BannedSymbols.txt",
    "tools/tests/BannedApiCompileFailProof/BannedApiCompileFailProof.csproj",
    "tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs",
    "tools/tests/BannedApiCompileFailProof/packages.lock.json",
    "tools/tests/CompileFailProof/CompileFailProof.csproj",
    "tools/tests/CompileFailProof/MissingCapability.cs",
];

fn verified_copy(src: &Path, dst: &Path, expected: &str) -> Result<()> {
    let bytes = fs::read(src)?;
    let actual = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if !same_bytes(actual.as_bytes(), expected.as_bytes()) {
        return Err(format!("SHA-256 mismatch for {}", src.display()).into());
    }
    fs::write(dst, bytes)?;
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{command:?} failed with {status}").into());
    }
    Ok(())
}

fn sdk_property(src: &Path, project: &str, property: &str) -> Result<String> {
    let output = Command::new("dotnet")
        .current_dir(src)
        .args(["msbuild", project, "-nr:false"])
        .arg(format!("-getProperty:{property}"))
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [pack, restore, out] = args.as_slice() else {
        return Err("usage: package-compile-proof tools-226.pack stratalint-restore-inputs.tar.gz OUTPUT.tar.gz".into());
    };
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    verified_copy(Path::new(pack), &root.join("source.pack"), PACK)?;
    verified_copy(Path::new(restore), &root.join("restore.tar.gz"), RESTORE)?;
    let src = root.join("source");
    fs::create_dir(&src)?;
    // MSBuild reports the physical working directory even when TMPDIR is a link.
    let src = src.canonicalize()?;
    // The CI pack is shallow. Materialize only the four Engine inputs and the proof files.
    let git = || {
        let mut cmd = Command::new("git");
        cmd.current_dir(root)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .args(["--no-replace-objects", "--git-dir=input.git"]);
        cmd
    };
    run(git().args([
        "init",
        "-q",
        "--bare",
        "--template=",
        "--object-format=sha1",
    ]))?;
    fs::write(root.join("input.git/shallow"), format!("{SNAPSHOT}\n"))?;
    run(git()
        .args(["index-pack", "--stdin"])
        .stdin(fs::File::open(root.join("source.pack"))?))?;
    run(git()
        .args([
            "archive",
            "--format=tar",
            "--output=input.tar",
            SNAPSHOT,
            "--",
            "LICENSE",
        ])
        .args(FIXTURES)
        .args(PROJECTS.map(|name| format!("tools/{name}"))))?;
    run(Command::new("tar")
        .current_dir(root)
        .args(["-xf", "input.tar", "-C", "source"]))?;
    let mut locked = Command::new("tar");
    locked.current_dir(root).args(["-xzf", "restore.tar.gz"]);
    let mut inputs = Vec::new();
    for name in PROJECTS {
        inputs.push(format!("tools/{name}/{name}.csproj"));
        inputs.push(format!("tools/{name}/packages.lock.json"));
    }
    run(locked.args(&inputs))?;
    for file in inputs {
        if !same_bytes(&fs::read(root.join(&file))?, &fs::read(src.join(&file))?) {
            return Err(format!("locked project mismatch for {file}").into());
        }
    }
    let project = "tools/StrataLint.Engine/StrataLint.Engine.csproj";
    run(Command::new("dotnet").current_dir(&src).args([
        "restore",
        project,
        "--locked-mode",
        "-nr:false",
    ]))?;
    run(Command::new("dotnet")
        .current_dir(&src)
        .args([
            "build",
            project,
            "--no-restore",
            "--configuration",
            "Release",
            "-nr:false",
        ])
        .arg("-p:GenerateRuntimeConfigurationFiles=true")
        .arg(format!("-p:PathMap={}=/trureturing-tools", src.display())))?;
    // Use the SDK's own native host discovery implementation and notices.
    let sdk = std::path::PathBuf::from(sdk_property(&src, project, "NetCoreRoot")?);
    let rid = sdk_property(&src, project, "NETCoreSdkRuntimeIdentifier")?;
    let version = sdk_property(&src, project, "BundledNETCoreAppPackageVersion")?;
    let library = format!("libnethost{}", env::consts::DLL_SUFFIX);
    let nethost = sdk.join(format!(
        "packs/Microsoft.NETCore.App.Host.{rid}/{version}/runtimes/{rid}/native/{library}"
    ));
    let out = Path::new(out);
    let archive = tempfile::NamedTempFile::new_in(out.parent().unwrap())?;
    let mut builder = tar::Builder::new(GzEncoder::new(archive.as_file(), Compression::default()));
    let mut add = |name: &str, source: &Path, mode: u32| -> Result<()> {
        let file = fs::File::open(source)?;
        let mut header = tar::Header::new_gnu();
        header.set_mode(mode);
        header.set_size(file.metadata()?.len());
        builder.append_data(&mut header, name, file)?;
        Ok(())
    };
    add(
        "trureturing-admission",
        &env::current_exe()?.with_file_name("trureturing-admission"),
        0o755,
    )?;
    add(
        "managed/StrataLint.Engine.dll",
        &src.join("tools/StrataLint.Engine/obj/Release/net10.0/ref/StrataLint.Engine.dll"),
        0o644,
    )?;
    add(
        "managed/StrataLint.Engine.runtimeconfig.json",
        &src.join(
            "tools/StrataLint.Engine/bin/Release/net10.0/StrataLint.Engine.runtimeconfig.json",
        ),
        0o644,
    )?;
    add(
        "native/resolve-framework",
        &env::current_exe()?.with_file_name("resolve-framework"),
        0o755,
    )?;
    add(&format!("native/{library}"), &nethost, 0o644)?;
    for notice in ["LICENSE.txt", "ThirdPartyNotices.txt"] {
        add(&format!("native/{notice}"), &sdk.join(notice), 0o644)?;
    }
    add("LICENSE", &src.join("LICENSE"), 0o644)?;
    for file in FIXTURES {
        add(&format!("compile-proof/{file}"), &src.join(file), 0o644)?;
    }
    builder.into_inner()?.finish()?;
    archive.persist_noclobber(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_corruption_before_extracting_or_building() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("input");
        let dst = tmp.path().join("verified");
        fs::write(&src, b"").unwrap();
        for pin in [PACK, RESTORE] {
            assert!(verified_copy(&src, &dst, pin).is_err());
            assert!(!dst.exists());
        }
        verified_copy(
            &src,
            &dst,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        )
        .unwrap();
        assert_eq!(fs::read(dst).unwrap(), b"");
    }
}
