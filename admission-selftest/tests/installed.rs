//! The installed command gets only the mock index reader on PATH.
mod packaged;

use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, exit},
};

fn hash(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn main() {
    if Path::new(&env::args_os().next().unwrap())
        .file_name()
        .unwrap()
        == "git"
    {
        let args: Vec<_> = env::args().skip(1).collect();
        assert_eq!(
            args,
            [
                "-C",
                env::current_dir().unwrap().to_str().unwrap(),
                "ls-files",
                "--stage",
                "-z"
            ]
        );
        if env::var_os("SELFTEST_TRACKED").is_some() {
            return packaged::index();
        }
        if Path::new("unmerged").exists() {
            print!("100644 oid 1\ttools/A.cs\0");
        } else {
            eprint!("index unavailable");
            exit(41);
        }
        return;
    }
    let mut args = env::args_os().skip(1);
    if args.any(|arg| arg == "--archive") {
        let archive = args.next().expect("expected --archive PATH");
        assert!(args.next().is_none(), "expected a single archive");
        return packaged::check(Path::new(&archive));
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let driver = root.join("trureturing-admission");
    fs::copy(env!("CARGO_BIN_EXE_trureturing-admission"), &driver).unwrap();
    symlink(env::current_exe().unwrap(), root.join("git")).unwrap();
    let reject = |args: &[&str], error: &str| {
        let out = Command::new(&driver)
            .current_dir(&root)
            .env_clear()
            .env("PATH", &root)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert_eq!(String::from_utf8(out.stderr).unwrap(), format!("{error}\n"));
    };
    reject(
        &["selftest", "--observations"],
        "USAGE: StrataLint selftest",
    );
    let check = |msg: &str| reject(&["selftest"], &format!("SELFTEST FAIL {msg}"));
    let dir = root.join("Meta/admission-selftest");
    fs::create_dir_all(&dir).unwrap();
    let manifest = root.join("Meta/FILEMAP.toml");
    let domains = root.join("Meta/domains.yaml");
    let pin = dir.join("source.json");
    let source = "a".repeat(40);
    fs::write(&manifest, "schema_version = 1\n").unwrap();
    let carrier = |s: &str| {
        fs::write(
            &domains,
            format!("domains:\n  Carrier:\n    stratum: {s}\n    definition: Probe\n"),
        )
        .unwrap()
    };
    carrier("S1");
    fs::write(&pin, r#"{"source":"bad","inventory_sha256":"x"}"#).unwrap();
    check("Invalid FILEMAP at Meta/FILEMAP.toml: root schema_version must be 2, 3, 4, 5 or 6.");
    fs::write(manifest, include_bytes!("fixtures/FILEMAP.toml")).unwrap();
    check("invariant mismatch");
    carrier("S0");
    check("invalid selftest source revision");
    let installed = root.join("selftest-sources").join(&source);
    fs::create_dir_all(&installed).unwrap();
    let inventory = installed.join("inventory.json");
    let bytes=json!({"source":source,"policy":(0..10).map(|i|(format!("policy-{i}"),"hash")).collect::<std::collections::BTreeMap<_,_>>(),"projects":[],"sources":{}}).to_string();
    fs::write(
        &pin,
        json!({"source":source,"inventory_sha256":hash(bytes.as_bytes())}).to_string(),
    )
    .unwrap();
    fs::write(&inventory, b"broken").unwrap();
    check("installed selftest inventory differs from the host pin");
    fs::write(&inventory, bytes).unwrap();
    check("index unavailable");
    fs::write(root.join("unmerged"), "").unwrap();
    check("unmerged Git index path: tools/A.cs");
}
