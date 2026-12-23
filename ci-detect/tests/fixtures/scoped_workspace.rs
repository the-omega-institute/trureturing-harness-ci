//! Record each workspace call before checking the captured attestation.
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

fn main() -> io::Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [flag, root, command, report, names] = args.as_slice() else {
        panic!("expected --host-root ROOT verify-scoped REPORT TARGETS");
    };
    assert_eq!(flag, "--host-root");
    assert_eq!(command, "verify-scoped");
    let root = Path::new(root);
    assert_eq!(root.canonicalize()?, env::current_dir()?.canonicalize()?);
    let targets: Vec<_> = names.split(' ').collect();
    for name in &targets {
        assert!(!name.is_empty() && !name.contains([',', '\t', '\r', '\n']));
    }

    let path = Path::new(report);
    assert!(path.is_absolute() && !report.contains(['\t', '\r', '\n']));
    let dir = path.parent().and_then(Path::file_name).unwrap();
    assert!(
        dir.as_encoded_bytes()
            .starts_with(b"stratalint-report-consumer-")
    );
    for suffix in [
        "",
        ".sha256",
        ".input.attestation",
        ".provenance.json",
        ".materials.zip",
    ] {
        let file = format!("{report}{suffix}");
        assert!(
            fs::symlink_metadata(&file)?.is_file(),
            "expected a captured file: {}",
            file
        );
    }

    assert_eq!(targets.len(), 1);
    assert_eq!(
        path.file_stem().unwrap(),
        targets[0].strip_prefix("D5.").unwrap()
    );
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("workspace.log"))?;
    writeln!(log, "{report}\t{}", targets.join(","))?;
    if fs::read(format!("{report}.input.attestation"))? != b"verified" {
        eprintln!("scoped workspace stale");
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}
