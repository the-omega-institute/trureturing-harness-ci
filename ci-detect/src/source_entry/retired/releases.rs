use super::*;
use crate::{git_projection, source_entry::scoped};
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    process::Command,
};

fn store(root: &Path, bytes: &[u8]) -> (Vec<u8>, PathBuf) {
    let hash: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let dir = root.join("build/tools-releases");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{hash}.tar.gz"));
    fs::write(&path, bytes).unwrap();
    (
        serde_json::to_vec(&serde_json::json!({"sha256":hash})).unwrap(),
        path,
    )
}

fn release(root: &Path, files: &[(&str, u32, &[u8])]) -> (Vec<u8>, PathBuf) {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for &(path, mode, body) in files {
        let mut h = tar::Header::new_ustar();
        h.set_size(body.len() as u64);
        h.set_mode(mode);
        h.set_cksum();
        tar.append_data(&mut h, path, body).unwrap();
    }
    store(root, &tar.into_inner().unwrap().finish().unwrap())
}

#[test]
fn every_hit_authenticates_the_local_archive_and_failed_reads_do_not_evict() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let cache = Cache::default();
    let read = |pin: &[u8]| read_cached(root, pin, &cache);
    let make = |byte| release(root, &[("tools/x", 0o644, &[byte])]);
    let (a, path) = make(1);
    let bytes = fs::read(&path).unwrap();
    let first = read(&a).unwrap();
    let (b, _) = make(2);
    let second = read(&b).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(read(&a).unwrap_err().starts_with("Could not find file"));
    fs::write(&path, b"wrong").unwrap();
    assert_eq!(
        read(&a).unwrap_err(),
        format!("tools release digest mismatch: {}", path.display())
    );
    fs::write(&path, bytes).unwrap();
    let (bad, _) = store(root, b"broken");
    assert!(read(&bad).is_err());
    assert!(Arc::ptr_eq(&first, &read(&a).unwrap()));
    read(&make(3).0).unwrap();
    read(&make(4).0).unwrap();
    assert!(Arc::ptr_eq(&second, &read(&b).unwrap()));
    assert!(!Arc::ptr_eq(&first, &read(&a).unwrap()));
    assert_eq!(cache.lock().unwrap().len(), 2);
}

#[test]
fn installation_compares_only_observed_content_and_never_substitutes_missing_members() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (pin, _) = release(
        root,
        &[
            ("tools/x", 0o700, b"expected"),
            ("tools/xx", 0o600, b"unused"),
        ],
    );
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join(PIN), &pin).unwrap();
    let files = load_pin(root, &pin).unwrap();
    let m = &files["tools/x"];
    assert!(m.matches(5, None, Some(&m.hash)));
    assert!(!m.matches(5, None, Some(&[0; 32])));
    assert!(!m.matches(4, Some(b"expected"), None));
    let paths = || files.keys().cloned().collect();
    assert_eq!(
        git_projection::select_members(paths(), vec![":(literal)tools/x".into()]).unwrap(),
        ["tools/x"]
    );
    assert_eq!(
        git_projection::select_members(paths(), vec!["tools/".into()]).unwrap(),
        ["tools/x", "tools/xx"]
    );
    git(root, &["init", "-q"]);
    let read = |body| snapshot::selected(root, root, vec![":(literal)tools/x".into()], body);
    let mismatch = "installed file differs from pinned tools release: tools/x";
    assert_eq!(read(|_| false).err().unwrap(), mismatch);
    fs::create_dir(root.join("tools")).unwrap();
    let path = root.join("tools/x");
    symlink("missing", &path).unwrap();
    assert_eq!(read(|_| true).err().unwrap(), mismatch);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(read(|_| true).err().unwrap(), mismatch);
    fs::remove_dir(&path).unwrap();
    fs::write(&path, b"different").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o651)).unwrap();
    assert!(read(|_| false).unwrap().files["tools/x"].body.is_none());
    assert_eq!(read(|_| true).err().unwrap(), mismatch);
    fs::write(&path, b"expected").unwrap();
    let s = read(|_| true).unwrap();
    assert_eq!(s.files.len(), 1);
    assert_eq!(s.files["tools/x"].mode, "100755");
    assert_eq!(s.inventory["tools/x"], None);
    git(root, &["add", "-f", "tools/x"]);
    assert_eq!(
        read(|_| true).err().unwrap(),
        "candidate contains both tracked tools and a tools release pin"
    );
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn changed_pin_reads_two_releases_and_manifest_rechecks_the_original_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q", "--object-format=sha1"]);
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join(".git/info/exclude"), b"/build/\n/tools/\n").unwrap();
    let (before, archive) = release(
        root,
        &[
            ("tools/z", 0o644, b"gone"),
            ("tools/m", 0o644, b"same"),
            ("tools/x", 0o644, b"old"),
            ("tools/u", 0o644, b"unchanged"),
        ],
    );
    fs::write(root.join(PIN), before).unwrap();
    git(root, &["add", "-f", PIN]);
    let tree = git(root, &["write-tree"]);
    let base = git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit-tree",
            &tree,
            "-m",
            "base",
        ],
    );
    git(root, &["update-ref", "HEAD", &base]);
    let projected =
        snapshot::projected_baseline(root, root, &base, None, |p| p == "tools/z").unwrap();
    assert_eq!(projected.files["tools/z"].bytes(), b"gone");
    assert!(projected.files[PIN].body.is_none());
    assert!(projected.files["tools/m"].body.is_none());
    assert!(projected.files["tools/m"].identity.is_none());
    assert_eq!(projected.inventory["tools/z"], None);
    assert!(projected.inventory.keys().eq(projected.files.keys()));
    let next = &[
        ("tools/a", 0o644, b"new".as_slice()),
        ("tools/m", 0o755, b"same"),
        ("tools/x", 0o644, b"new"),
        ("tools/u", 0o644, b"unchanged"),
    ];
    let (after, _) = release(root, next);
    fs::write(root.join(PIN), after).unwrap();
    fs::create_dir(root.join("tools")).unwrap();
    for &(name, mode, body) in next {
        fs::write(root.join(name), body).unwrap();
        fs::set_permissions(root.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }
    let compare = || compare_archive(root, root, &base);
    assert_eq!(
        compare().unwrap().into_iter().collect::<Vec<_>>(),
        [
            ("tools/m".into(), 1),
            ("tools/x".into(), 1),
            ("tools/z".into(), 2),
            ("tools/a".into(), 0)
        ]
    );
    let manifest = root.join(".git/paths");
    fs::write(&manifest, b"Meta/tools-release.json\0tools/ignored\0").unwrap();
    let args = [
        "check-current",
        "--scope-base",
        &base,
        "--changed-paths-from",
        manifest.to_str().unwrap(),
    ]
    .map(OsString::from);
    let options = scoped::parse(&args).unwrap();
    let success = options
        .read_repository(root, root)
        .unwrap_or_else(|o| panic!("{}", o.stderr));
    // RawChangeSet preserves the old union order, followed by additions.
    assert_eq!(success.paths, ["tools/m", "tools/x", "tools/z", "tools/a"]);
    let bytes = fs::read(&archive).unwrap();
    let error = options
        .read(root, root, |rev| {
            fs::write(&archive, b"corrupt").unwrap();
            Ok(compare_archive(root, root, rev)?.into_keys().collect())
        })
        .err()
        .unwrap();
    assert_eq!(error.exit, 2);
    assert!(error.stderr.contains("tools release digest mismatch"));
    fs::write(&archive, bytes).unwrap();
    assert!(options.read_repository(root, root).is_ok());
    assert_eq!(
        compare_archive(root, root, "HEAD").unwrap_err(),
        "a tools release change requires the full base commit SHA"
    );
}
