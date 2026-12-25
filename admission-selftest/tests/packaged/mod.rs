//! Exercise the archive that will be uploaded, with no checkout on the host.
use super::hash;
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Read, Write},
    os::unix::fs::symlink,
    path::Path,
    process::Command,
};

const PASS: &str = include_str!("../fixtures/pass.txt");
const FILEMAP: &str = include_str!("../fixtures/FILEMAP.toml");
const DOMAINS: &str = "domains:\n  Carrier:\n    stratum: S0\n    definition: The golden integer carrier, conjugation, norm, and units.\n";
const SELECTOR: &str = "Meta/admission-selftest/source.json";
const OLD_PIN: &str = "Meta/tools-release.json";
const CLI: &str = "trureturing-admission";
const TOWER: &str = "tools/TOWER.yaml";
const SOURCE: &str = "tools/StrataLint.Cli/Admission/ProductionCliEnvironment.cs";
const GUID: &str = "tools/Architecture/BannedSymbols.Guid.txt";
const ENGINE: &str = "tools/StrataLint.Engine/StrataLint.Engine.csproj";
const LOCK: &str = "tools/StrataLint.Engine/packages.lock.json";
const SOURCE_226: &str = "0a658f91eff9817229c49edb17493205a8c4a109";
const SOURCE_229: &str = "ae0a5e284599a346f13c5322746dcb4fe832145b";

// The host fixture supplies the ownership expectations independently of the archive.
fn registry(source: &str) -> Value {
    let mut projects = Vec::new();
    for row in include_str!("../fixtures/namespaces.txt").lines() {
        let mut fields = row.split_whitespace();
        let dir = fields.next().unwrap();
        let namespace = fields.next().unwrap();
        let name = dir.rsplit('/').next().unwrap();
        match name {
            "StrataLint.PrScript.Tests" if source != SOURCE_226 => continue,
            "StrataLint.HeaderScript.Tests" if !matches!(source, SOURCE_226 | SOURCE_229) => {
                continue;
            }
            _ => {}
        }
        let globals: Vec<_> = fields.map(|file| format!("tools/{dir}/{file}")).collect();
        projects.push(json!({
            "path": format!("tools/{dir}/{name}.csproj"), "assembly": name, "role": "test-support",
            "include": [format!("tools/{dir}/**/*.cs")], "exclude": [], "references": [],
            "owner": null, "owned_test_assembly": null, "test_partition": null,
            "root_namespace": namespace, "namespace_exclude": [], "global_namespace_exceptions": globals
        }));
    }
    json!({"version":1, "projects":projects, "historical_projects":[], "rule_build_inputs":[]})
}

fn change_tower(text: &str, from: &str, to: &str) -> String {
    let (_, tail) = text.split_once("  - id: csharp-architecture\n").unwrap();
    let (section, _) = tail.split_once("  - id:").unwrap();
    assert_eq!(section.matches(from).count(), 1);
    text.replace(section, &section.replace(from, to))
}

pub(super) fn index() {
    assert_eq!(io::stdin().read(&mut [0]).unwrap(), 0);
    let mut reads = fs::OpenOptions::new().append(true).open("reads").unwrap();
    reads.write_all(b".").unwrap();
    // ls-files follows the domain read. Move exactly once, before returning the first index.
    if Path::new("next-domains").exists() {
        fs::rename("next-domains", "Meta/domains.yaml").unwrap();
    }
    // Each observation reads the index before checking the old pin.
    if reads.metadata().unwrap().len() == 2 && Path::new("next-pin").exists() {
        fs::rename("next-pin", OLD_PIN).unwrap();
    }
    for path in env::var("SELFTEST_TRACKED").unwrap().lines() {
        print!("100644 0000000000000000000000000000000000000001 0\t{path}\0");
    }
}

struct Host<'a> {
    root: &'a Path,
    install: &'a Path,
    source: &'a str,
    exits: [Cell<u32>; 3],
}

impl Host<'_> {
    fn expect(
        &self,
        args: &[&str],
        tracked: &[&str],
        reads: usize,
        code: i32,
        out: &str,
        err: &str,
    ) {
        let log = self.root.join("reads");
        fs::write(&log, "").unwrap();
        let result = Command::new(self.install.join(CLI))
            .args(args)
            .current_dir(self.root)
            .env_clear()
            .env("PATH", self.root.join("bin"))
            .env("SELFTEST_TRACKED", tracked.join("\n"))
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(code),
            "{} {err} {result:?}",
            self.source
        );
        assert_eq!(String::from_utf8(result.stdout).unwrap(), out);
        assert_eq!(String::from_utf8(result.stderr).unwrap(), err);
        assert_eq!(fs::read(log).unwrap().len(), reads, "{err}");
        self.exits[code as usize].update(|n| n + 1);
    }

    fn pass(&self) {
        self.expect(&["selftest"], &[], 2, 0, PASS, "");
    }

    fn reject(&self, tracked: &[&str], reads: usize, message: &str) {
        self.expect(
            &["selftest"],
            tracked,
            reads,
            2,
            "",
            &format!("SELFTEST FAIL {message}\n"),
        );
    }

    fn inputs(&self) {
        self.pass();
        self.expect(
            &["selftest", "--observations"],
            &[],
            0,
            2,
            "",
            "USAGE: StrataLint selftest\n",
        );
        let manifest = self.root.join("Meta/FILEMAP.toml");
        fs::write(&manifest, format!("# formatting only\n{FILEMAP}")).unwrap();
        self.pass();
        fs::write(&manifest, FILEMAP).unwrap();

        let domains = self.root.join("Meta/domains.yaml");
        let alternate = DOMAINS.replace("The golden", "A golden");
        let changed = PASS.replace(&hash(DOMAINS.as_bytes()), &hash(alternate.as_bytes()));
        assert_ne!(changed, PASS);
        fs::write(&domains, &alternate).unwrap();
        self.expect(&["selftest"], &[], 2, 0, &changed, "");
        let invalid = DOMAINS.replace("S0", "S1");
        fs::write(&domains, &invalid).unwrap();
        self.reject(&[], 0, "invariant mismatch");
        fs::write(&domains, DOMAINS).unwrap();
        self.pass();

        let next = self.root.join("next-domains");
        fs::write(&next, &alternate).unwrap();
        self.expect(
            &["selftest"],
            &[],
            2,
            1,
            "",
            "SELFTEST FAIL repeated output differs\n",
        );
        assert_eq!(fs::read_to_string(&domains).unwrap(), alternate);
        fs::write(&domains, DOMAINS).unwrap();
        self.pass();
        fs::write(next, invalid).unwrap();
        self.reject(&[], 1, "invariant mismatch");
        fs::write(domains, DOMAINS).unwrap();
        self.pass();
    }

    fn governance(&self, materials: &Path) {
        for name in [TOWER, GUID, ENGINE, LOCK] {
            let path = self.root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(materials.join(name), path).unwrap();
        }
        fs::create_dir_all(self.root.join(SOURCE).parent().unwrap()).unwrap();
        fs::write(self.root.join(SOURCE), "namespace StrataLint.Cli;\n").unwrap();
        // Only a tracked deletion can remove a project from the inventory.
        let project = "tools/StrataLint.Configuration/StrataLint.Configuration.csproj";
        self.reject(
            &[project],
            1,
            &format!("governance=namespace registration: registered engineering project is absent: {project}"),
        );
        let tracked = &[TOWER, SOURCE, GUID, ENGINE, LOCK];
        let pass = || self.expect(&["selftest"], tracked, 2, 0, PASS, "");
        pass();
        let private = "StrataLint.Engine: Microsoft.CodeAnalysis.BannedApiAnalyzers PackageReference must set PrivateAssets=all";
        let mutate = |name: &str, change: fn(&str) -> String, message: &str| {
            let path = self.root.join(name);
            let original = fs::read_to_string(&path).unwrap();
            let changed = change(&original);
            assert_ne!(changed, original, "{name}");
            fs::write(&path, changed).unwrap();
            self.reject(tracked, 1, &format!("governance={message}"));
            // The same broken, untracked file must not shadow installed materials.
            self.pass();
            fs::write(path, original).unwrap();
            pass();
        };
        mutate(
            TOWER,
            |s| change_tower(s, "verification: verified", "verification: unverified"),
            "TOWER: csharp-architecture verification must be verified",
        );
        mutate(
            TOWER,
            |s| {
                change_tower(
                    s,
                    "architecture-tests\n      - banned-api-analyzers",
                    "banned-api-analyzers\n      - architecture-tests",
                )
            },
            "TOWER: csharp-architecture judged_by chain is not canonical",
        );
        mutate(
            SOURCE,
            |s| s.replace("namespace StrataLint.Cli;", "namespace Changed.Cli;"),
            &format!("{SOURCE}: namespace Changed.Cli does not match StrataLint.Cli"),
        );
        mutate(
            GUID,
            |s| format!("{s}\nT:System.Decimal\n"),
            "BannedSymbols.Guid.txt: symbol matrix is not canonical",
        );
        mutate(
            ENGINE,
            |s| s.replace("Microsoft.CodeAnalysis.BannedApiAnalyzers", "OtherAnalyzer"),
            "StrataLint.Engine: expected exactly one Microsoft.CodeAnalysis.BannedApiAnalyzers PackageReference",
        );
        mutate(
            ENGINE,
            |s| s.replace(r#"PrivateAssets="all""#, r#"PrivateAssets="none""#),
            private,
        );
        mutate(
            ENGINE,
            |s| {
                s.replace(
                    r#"PrivateAssets="all""#,
                    r#"xmlns:other="urn:other" other:PrivateAssets="all""#,
                )
            },
            private,
        );
        mutate(
            LOCK,
            |s| s.replace(r#""resolved": "5.6.0""#, r#""resolved": "5.6.1""#),
            "StrataLint.Engine: locked Microsoft.CodeAnalysis.BannedApiAnalyzers resolved is 5.6.1, expected 5.6.0",
        );
    }

    fn ownership(&self, registration: &Value) {
        let registry = self.root.join("Meta/engineering-projects.json");
        let mut missing = registration.clone();
        let cli_project = "tools/StrataLint.Cli/StrataLint.Cli.csproj";
        missing["projects"]
            .as_array_mut()
            .unwrap()
            .retain(|p| p["path"] != cli_project);
        fs::write(&registry, missing.to_string()).unwrap();
        self.reject(
            &[],
            1,
            &format!(
                "governance=namespace registration: unregistered engineering project: {cli_project}"
            ),
        );
        fs::write(&registry, registration.to_string()).unwrap();
        self.pass();

        // No host C# file exists yet. The reported namespace must come from the inventory.
        let mut moved = registration.clone();
        for project in moved["projects"].as_array_mut().unwrap() {
            if project["path"] == cli_project {
                project["exclude"] = json!([SOURCE]);
            } else if project["path"] == ENGINE {
                project["include"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(SOURCE));
            }
        }
        fs::write(&registry, moved.to_string()).unwrap();
        self.reject(
            &[],
            1,
            &format!(
                "governance={SOURCE}: namespace StrataLint.Cli does not match StrataLint.Engine"
            ),
        );
        fs::write(registry, registration.to_string()).unwrap();
        self.pass();
    }

    fn retired_installation(&self) {
        let pin = self.root.join(OLD_PIN);
        let digest = "a".repeat(64);
        let preview = |source: &str| json!({"version":"v0.1.1-pr.fixture", "source_sha":source, "sha256":digest});
        let dev =
            |source: &str| json!({"version":format!("v0.1.1-dev.g{source}"), "sha256":digest});
        let other = if self.source == SOURCE_226 {
            SOURCE_229
        } else {
            SOURCE_226
        };
        let write = |value: Value| fs::write(&pin, value.to_string()).unwrap();
        let conflict = "matching historical tools installation is no longer supported";

        // A conflict on either observation withholds the entire transcript.
        fs::write(self.root.join("next-pin"), dev(self.source).to_string()).unwrap();
        self.reject(&[], 2, conflict);
        self.reject(&[], 1, conflict);
        self.reject(
            &[SOURCE, SOURCE],
            1,
            &format!("unmerged Git index path: {SOURCE}"),
        );
        fs::remove_file(&pin).unwrap();
        self.pass();

        let file = self.root.join(SOURCE);
        let original = fs::read(&file).unwrap();
        fs::write(&file, "namespace Changed.Cli;\n").unwrap();
        write(preview(self.source));
        self.reject(&[], 1, conflict);
        self.reject(&[SOURCE], 1, conflict);
        for valid in [preview(other), dev(other)] {
            write(valid);
            self.pass();
            self.reject(
                &[SOURCE],
                1,
                &format!(
                    "governance={SOURCE}: namespace Changed.Cli does not match StrataLint.Cli"
                ),
            );
        }
        fs::write(file, original).unwrap();
        self.expect(&["selftest"], &[SOURCE], 2, 0, PASS, "");

        for mut bad in [preview(other), dev(self.source)] {
            bad["sha256"] = json!("A".repeat(64));
            write(bad);
            self.reject(&[], 1, "invalid historical archive digest");
        }
        for invalid in [
            json!({"version":"v0.1.1", "sha256":digest}),
            json!({"version":"v0.1.1-pr.fixture", "sha256":digest}),
            preview(&other[..12]),
        ] {
            write(invalid);
            self.reject(&[], 1, "missing or invalid historical tools source");
        }
        write(dev(&other[..12]));
        self.reject(&[], 1, "invalid development tools tag");
        fs::write(&pin, "{").unwrap();
        self.reject(&[], 1, "EOF while parsing an object at line 1 column 1");

        // Without the directory even a malformed pin is ignored.
        fs::rename(self.root.join("tools"), self.root.join("withdrawn")).unwrap();
        self.pass();
        write(preview(self.source));
        self.pass();
        fs::remove_file(pin).unwrap();
        self.pass();
    }

    fn damage(&self, materials: &Path) {
        let withdrawn = self.root.join("withdrawn-inventory");
        fs::rename(materials, &withdrawn).unwrap();
        self.reject(&[], 0, &io::Error::from_raw_os_error(2).to_string());
        fs::rename(withdrawn, materials).unwrap();
        self.pass();

        let selector = self.root.join(SELECTOR);
        let pin = fs::read(&selector).unwrap();
        fs::write(&selector, r#"{"source":"missing"}"#).unwrap();
        self.reject(
            &[],
            0,
            "missing field `inventory_sha256` at line 1 column 20",
        );
        fs::write(selector, pin).unwrap();
        self.pass();

        for (name, reads, reason) in [
            (
                "inventory.json",
                0,
                "installed selftest inventory differs from the host pin",
            ),
            (
                TOWER,
                1,
                "selftest policy input differs from release: tools/TOWER.yaml",
            ),
        ] {
            let path = materials.join(name);
            let bytes = fs::read(&path).unwrap();
            fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(b" ")
                .unwrap();
            self.reject(&[], reads, reason);
            fs::write(path, bytes).unwrap();
            self.pass();
        }
    }
}

fn unpack(archive: &Path, install: &Path) {
    fs::create_dir(install).unwrap();
    let gzip = GzDecoder::new(fs::File::open(archive).unwrap());
    let mut package = tar::Archive::new(gzip);
    let mut files = BTreeSet::new();
    for entry in package.entries().unwrap() {
        let mut entry = entry.unwrap();
        let path = entry.path().unwrap().into_owned();
        assert!(entry.header().entry_type().is_file());
        let mode = if path == Path::new(CLI) { 0o755 } else { 0o644 };
        assert_eq!(entry.header().mode().unwrap(), mode, "{path:?}");
        assert!(files.insert(path.clone()), "duplicate {path:?}");
        assert!(entry.unpack_in(install).unwrap());
    }
    io::copy(&mut package.into_inner(), &mut io::sink()).unwrap();
    assert_eq!(files.len(), 45);
    assert_eq!(
        hash(&fs::read(install.join(CLI)).unwrap()),
        hash(&fs::read(env!("CARGO_BIN_EXE_trureturing-admission")).unwrap())
    );
}

pub(super) fn check(archive: &Path) {
    let scratch = tempfile::tempdir().unwrap();
    let install = scratch.path().join("installed command");
    unpack(archive, &install);
    let pins: BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../sources.json")).unwrap();
    assert_eq!(pins.len(), 4);
    assert!(pins.contains_key(SOURCE_226) && pins.contains_key(SOURCE_229));
    for (source, digest) in pins {
        let materials = install.join("selftest-sources").join(&source);
        let bytes = fs::read(materials.join("inventory.json")).unwrap();
        assert_eq!(hash(&bytes), digest);
        let inventory: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(inventory["source"], source);
        let policy = inventory["policy"].as_object().unwrap();
        assert_eq!(policy.len(), 10);
        for (name, sha) in policy {
            assert_eq!(
                hash(&fs::read(materials.join(name)).unwrap()),
                *sha,
                "{name}"
            );
        }

        let root = scratch.path().join(&source);
        fs::create_dir_all(root.join("Meta/admission-selftest")).unwrap();
        fs::create_dir(root.join("bin")).unwrap();
        symlink(env::current_exe().unwrap(), root.join("bin/git")).unwrap();
        fs::write(
            root.join(SELECTOR),
            json!({"source":source, "inventory_sha256":digest}).to_string(),
        )
        .unwrap();
        fs::write(root.join("Meta/FILEMAP.toml"), FILEMAP).unwrap();
        fs::write(root.join("Meta/domains.yaml"), DOMAINS).unwrap();
        let registration = registry(&source);
        fs::write(
            root.join("Meta/engineering-projects.json"),
            registration.to_string(),
        )
        .unwrap();
        fs::write(root.join("Directory.Packages.props"),
            r#"<Project><ItemGroup><PackageVersion Include="Microsoft.CodeAnalysis.BannedApiAnalyzers" Version="5.6.0" /></ItemGroup></Project>"#).unwrap();
        let host = Host {
            root: &root,
            install: &install,
            source: &source,
            exits: Default::default(),
        };
        host.inputs();
        host.ownership(&registration);
        host.governance(&materials);
        host.retired_installation();
        host.damage(&materials);
        let [passed, divergent, refused] = host.exits.map(Cell::into_inner);
        println!(
            "{source} installed selftest: exit 0={passed}, exit 1={divergent}, exit 2={refused}"
        );
    }
}
