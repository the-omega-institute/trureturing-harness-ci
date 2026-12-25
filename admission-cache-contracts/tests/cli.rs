use super::*;
use std::fs;

#[test]
fn closed_diagnostics_preserve_usage_and_io_errors() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let occupied = dir.path().as_os_str().to_owned();
    let marker = dir.path().join("marker");
    fs::write(&marker, b"unchanged")?;
    for (args, status) in [
        (vec![], 2),
        (vec![occupied.clone(), occupied.clone()], 2),
        (vec![occupied], 1),
    ] {
        let (reader, writer) = io::pipe()?;
        drop(reader);
        assert_eq!(run(args.into_iter(), writer), ExitCode::from(status));
    }
    assert_eq!(fs::read(marker)?, b"unchanged");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn diagnostics_are_reported_only_for_failures() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut message = Vec::new();
    assert_eq!(run(std::iter::empty(), &mut message), ExitCode::from(2));
    assert_eq!(message, b"usage: package-cache-contracts OUTPUT\n");
    message.clear();
    let path = dir.path().as_os_str().to_owned();
    assert_eq!(run(std::iter::once(path), &mut message), ExitCode::FAILURE);
    assert!(message.starts_with(b"package-cache-contracts: "));
    assert!(message.ends_with(b"\n"));
    message.clear();
    let archive = dir.path().join("contracts.tar.gz");
    let output = archive.as_os_str().to_owned();
    assert_eq!(
        run(std::iter::once(output), &mut message),
        ExitCode::SUCCESS
    );
    assert!(message.is_empty());
    assert_eq!(archive.metadata()?.len(), 91_719);
    Ok(())
}
