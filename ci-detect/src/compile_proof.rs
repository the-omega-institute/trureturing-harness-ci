use crate::{
    Result,
    policy::{compilation_proof_matches, proof_rows_match},
};
use regex::Regex;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompilerObservation {
    raw_exit: i32,
    transcript: String,
    diagnostics: String,
    source: Option<String>,
}

const CAP_PROJECT: &str = "tools/tests/CompileFailProof/CompileFailProof.csproj";
const BAN_PROJECT: &str = "tools/tests/BannedApiCompileFailProof/BannedApiCompileFailProof.csproj";
const BAN_LOCK: &str = "tools/tests/BannedApiCompileFailProof/packages.lock.json";

static CAPABILITY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"MissingCapability\.cs\(\d+,\d+\): error CS7036:[^\r\n]*\bmetaClear\b").unwrap()
});
static BANNED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"BannedApiViolations\.cs\((\d+),\d+\): error RS0030:").unwrap());

impl CompilerObservation {
    fn matches(&self, capability: bool) -> Result<bool> {
        let mut errors = self
            .diagnostics
            .lines()
            .filter(|line| line.contains(": error "));
        if capability {
            return Ok(compilation_proof_matches(
                self.raw_exit == 1,
                CAPABILITY.is_match(&self.diagnostics),
                errors.all(|line| CAPABILITY.is_match(line)),
                true,
            ));
        }
        let source = self
            .source
            .as_ref()
            .ok_or("missing compiler proof source")?;
        let expected: Vec<_> = source
            .split('\n')
            .enumerate()
            .filter_map(|(i, line)| line.contains("// banned-api-proof").then_some(i + 1))
            .collect();
        let actual = BANNED
            .captures_iter(&self.diagnostics)
            .map(|capture| capture[1].parse::<usize>())
            .collect::<std::result::Result<BTreeSet<_>, _>>()?;
        Ok(compilation_proof_matches(
            self.raw_exit == 1,
            !expected.is_empty(),
            errors.all(|line| line.contains(": error RS0030:")),
            proof_rows_match(&expected, &actual.into_iter().collect::<Vec<_>>()),
        ))
    }
}

fn fixture(root: &Path, installation: &Path, destination: &Path, capability: bool) -> Result<()> {
    let published = installation.join("compile-proof");
    let project = if capability { CAP_PROJECT } else { BAN_PROJECT };
    let fixture_source = if capability {
        "tools/tests/CompileFailProof/MissingCapability.cs"
    } else {
        "tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs"
    };
    let mut files = vec![
        "Directory.Build.props",
        "Directory.Packages.props",
        "global.json",
        "tools/tests/Directory.Build.props",
        "tools/Architecture/BannedSymbols.Determinism.txt",
        fixture_source,
        project,
        BAN_LOCK,
    ];
    if !capability {
        files.extend([
            "tools/Architecture/BannedSymbols.txt",
            "tools/Architecture/BannedSymbols.Guid.txt",
        ]);
    }
    for logical in files {
        let local = root.join(logical);
        let source = if local.try_exists()? {
            local
        } else {
            published.join(logical)
        };
        let target = destination.join(logical);
        fs::create_dir_all(target.parent().unwrap())?;
        fs::copy(source, &target)?;
    }
    if capability {
        // The Engine's released DLL supplies its compile-time public API. Both
        // original fixtures use the same direct analyzer and its locked NuGet hash.
        let path = destination.join(CAP_PROJECT);
        let original = fs::read_to_string(&path)?;
        let doc = roxmltree::Document::parse(&original)?;
        let mut references = doc.descendants().filter(|node| {
            node.has_tag_name("ProjectReference")
                && node.attribute("Include")
                    == Some("../../StrataLint.Engine/StrataLint.Engine.csproj")
        });
        let registered = references
            .next()
            .ok_or("missing registered capability Engine project reference")?;
        if references.next().is_some() {
            return Err("ambiguous capability Engine project reference".into());
        }
        let span = registered.range();
        let installed = r#"<Reference Include="StrataLint.Engine"><HintPath>$(ProofEngineAssembly)</HintPath></Reference>"#;
        let mut projected = original.clone();
        projected.replace_range(span, installed);
        fs::write(&path, projected)?;
        fs::copy(
            destination.join(BAN_LOCK),
            path.with_file_name("packages.lock.json"),
        )?;
    }
    Ok(())
}

pub fn run(name: &str) -> Result<i32> {
    let capability = name == "capability-proof";
    if !capability && name != "banned-api-proof" {
        return Err("unknown compilation proof".into());
    }
    let host = env::current_dir()?;
    let installation = env::current_exe()?
        .parent()
        .ok_or("missing admission installation")?
        .to_path_buf();
    let managed = installation.join("managed");
    let full = host
        .join(if capability { CAP_PROJECT } else { BAN_PROJECT })
        .is_file()
        && (!capability
            || host
                .join("tools/StrataLint.Engine/StrataLint.Engine.csproj")
                .is_file());
    let scratch;
    let (cwd, mode): (PathBuf, &str) = if full {
        (host, "--compiler-observations")
    } else {
        scratch = tempfile::tempdir()?;
        fixture(&host, &installation, scratch.path(), capability)?;
        (
            scratch.path().to_path_buf(),
            "--installed-compiler-observations",
        )
    };
    let result = Command::new("dotnet")
        .arg(managed.join("StrataLint.dll"))
        .args(["compile-proof", name, mode])
        .current_dir(cwd)
        .env("ProofEngineAssembly", managed.join("StrataLint.Engine.dll"))
        .output()?;
    if !result.status.success() {
        io::stdout().lock().write_all(&result.stdout)?;
        io::stderr().lock().write_all(&result.stderr)?;
        return Ok(result.status.code().unwrap_or(2));
    }
    let obs: CompilerObservation = serde_json::from_slice(&result.stdout)?;
    io::stdout().lock().write_all(obs.transcript.as_bytes())?;
    if !obs.matches(capability)? {
        eprintln!("COMPILATION_PROOF_FAILED {name}");
        return Ok(1);
    }
    let diagnostic = if capability { "CS7036" } else { "RS0030" };
    println!(
        r#"EXPECTED_DIAGNOSTIC {{"proof":"{name}","diagnostic":"{diagnostic}","status":"matched","raw_exit":1}}"#
    );
    Ok(0)
}
