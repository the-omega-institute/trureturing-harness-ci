use super::*;
use std::{fs, sync::Barrier, thread};

const EXPECTED: &str = "690cd509b1abc839230cea1c466c5a404c4b8c2e6b84d57b88877a5fbf3b87a2";
const CORRECTION: &str = "bb7d01f0dfd4419a3d83edbca9f0d28744b23ef764df40a3781d7f120667f402";

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn supplies_the_complete_pinned_runner_contract() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir
        .path()
        .join("with spaces/trureturing-cache-publish-contracts.tar.gz");
    build(&output)?;
    let bytes = fs::read(&output)?;
    assert_eq!(digest(&bytes), EXPECTED);
    build(&output)?;
    assert_eq!(fs::read(output)?, bytes);
    Ok(())
}

#[test]
fn changing_only_build_lock_reproduces_295_but_cannot_replace_291() -> io::Result<()> {
    let mut sources = SOURCES.to_vec();
    let (_, lock) = sources
        .iter_mut()
        .find(|(name, _)| *name == "lib/lean_build_lock_contract.py")
        .unwrap();
    assert_eq!(lock.len(), 11_419);
    *lock = include_bytes!("fixtures/build_lock_295.py");
    assert_eq!(lock.len(), 11_834);
    let updated = encode(&sources)?;
    assert_eq!(digest(&updated), CORRECTION);
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("contracts.tar.gz");
    build(&output)?;
    assert_eq!(
        install(&output, &updated).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(digest(&fs::read(output)?), EXPECTED);
    Ok(())
}

#[test]
fn rejects_partial_corrupt_and_incomplete_archives_before_writing() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("unused/contracts.tar.gz");
    let mut corrupt = encode(SOURCES)?;
    let mut missing = SOURCES.to_vec();
    // This member is absent from the installation but covered by the upstream pin.
    missing.retain(|(name, _)| *name != "lib/cache_material_contract.py");
    let incomplete = encode(&missing)?;
    corrupt[30] ^= 1;
    for invalid in [&[][..], &corrupt[..20], &corrupt, &incomplete] {
        assert_eq!(
            install(&output, invalid).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(!output.parent().unwrap().exists());
    }
    build(&output)?;
    assert_eq!(digest(&fs::read(output)?), EXPECTED);
    Ok(())
}

#[test]
fn failed_replacement_cleans_staging_and_allows_recovery() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("occupied");
    fs::create_dir(&output)?;
    fs::write(output.join("existing"), b"keep")?;
    assert!(build(&output).is_err());
    assert_eq!(fs::read(output.join("existing"))?, b"keep");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    fs::rename(&output, dir.path().join("previous"))?;
    build(&output)?;
    assert_eq!(digest(&fs::read(output)?), EXPECTED);
    Ok(())
}

#[test]
fn concurrent_producers_only_install_complete_bytes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("contracts.tar.gz");
    let ready = Barrier::new(2);
    thread::scope(|scope| {
        let produce = || -> io::Result<()> {
            ready.wait();
            build(&output)?;
            assert_eq!(digest(&fs::read(&output)?), EXPECTED);
            Ok(())
        };
        let first = scope.spawn(produce);
        let second = scope.spawn(produce);
        first.join().unwrap()?;
        second.join().unwrap()
    })?;
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn interrupted_staging_preserves_the_previous_destination() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("contracts.tar.gz");
    fs::write(&output, b"previous")?;
    let error = replace(&output, |file| {
        file.write_all(b"partial")?;
        Err(io::ErrorKind::Interrupted.into())
    })
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert_eq!(fs::read(&output)?, b"previous");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    build(&output)?;
    assert_eq!(digest(&fs::read(output)?), EXPECTED);
    Ok(())
}
