use super::*;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    managed: PathBuf,
    sdk: PathBuf,
    fxr: PathBuf,
}

fn file(path: &Path, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"fixture").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("repo");
    let managed = base.join("installed/managed");
    let sdk = base.join("repo sibling/dotnet root");
    let fxr = sdk.join("host/fxr/10.0.3").join(HOSTFXR);
    fs::create_dir(&root).unwrap();
    file(&sdk.join("dotnet"), 0o700);
    file(&managed.join(NETHOST), 0o600);
    file(&fxr, 0o600);
    Fixture {
        _dir: dir,
        root,
        managed,
        sdk,
        fxr,
    }
}

fn unexpected(_: &Path, _: &Path) -> Result<PathBuf, String> {
    panic!("must reject before loading nethost")
}

#[test]
fn only_an_entirely_missing_search_has_the_launch_diagnostic() {
    let f = fixture();
    let first = f.managed.join("bin");
    let absent = f.managed.join("absent");
    let paths = env::join_paths([&first, &absent]).unwrap();
    let locate = |path| locate_with(&f.root, &f.managed, path, unexpected).unwrap_err();
    let missing = std::io::Error::from_raw_os_error(libc::ENOENT);
    assert_eq!(
        locate(Some(&paths)),
        format!("cannot start current admission: {missing}")
    );
    let no_executable = "Cannot find executable dotnet on PATH";
    assert_eq!(locate(None), no_executable);
    file(&first.join("dotnet"), 0o600);
    assert_eq!(locate(Some(&paths)), no_executable);
    let reverse = env::join_paths([&absent, &first]).unwrap();
    assert_eq!(locate(Some(&reverse)), no_executable);
    let recovered = env::join_paths([&first, &f.sdk]).unwrap();
    assert_eq!(dotnet(&f.root, Some(&recovered)).unwrap(), f.sdk);
}

#[test]
fn non_candidates_and_a_system_symlink_preserve_the_selected_installation() {
    let f = fixture();
    let bin = f.managed.parent().unwrap().join("bin");
    fs::create_dir(&bin).unwrap();
    symlink(f.sdk.join("dotnet"), bin.join("dotnet")).unwrap();
    file(&f.root.join("dotnet"), 0o600);
    fs::create_dir_all(f.root.join("bin/dotnet")).unwrap();
    let paths = env::join_paths([
        Path::new(""),
        Path::new("bin"),
        &f.root,
        &f.root.join("absent"),
        &bin,
    ])
    .unwrap();
    let found = locate_with(&f.root, &f.managed, Some(&paths), |lib, root| {
        assert_eq!(lib, f.managed.join(NETHOST));
        assert_eq!(root, f.sdk);
        Ok(f.fxr.clone())
    })
    .unwrap();
    assert_eq!(found, f.fxr);
}

#[test]
fn an_untrusted_first_executable_blocks_later_hosts() {
    let f = fixture();
    file(&f.root.join("dotnet"), 0o700);
    let base = f.sdk.parent().unwrap();
    let repo_alias = base.join("alias");
    symlink(&f.root, &repo_alias).unwrap();
    symlink(f.root.join("dotnet"), base.join("dotnet")).unwrap();
    symlink(&f.sdk, f.root.join("outside")).unwrap();
    for first in [
        Path::new(""),
        Path::new("."),
        Path::new("outside"),
        &f.root,
        &repo_alias,
        base,
        &f.root.join("outside"),
    ] {
        let paths = env::join_paths([first, &f.sdk]).unwrap();
        assert!(
            locate_with(&f.root, &f.managed, Some(&paths), unexpected).is_err(),
            "{first:?}"
        );
    }
    assert!(locate_with(&f.root, &f.managed, None, unexpected).is_err());
    assert!(locate_with(&f.root, &f.managed, Some(OsStr::new("")), unexpected).is_err());
}

#[test]
fn an_intermediate_repository_link_cannot_select_an_external_host() {
    let f = fixture();
    let bin = f.sdk.parent().unwrap().join("bin");
    fs::create_dir(&bin).unwrap();
    symlink(&f.sdk, f.root.join("redirect")).unwrap();
    symlink("../../repo/redirect/dotnet", bin.join("dotnet")).unwrap();
    assert_eq!(real(&bin.join("dotnet")).unwrap(), f.sdk.join("dotnet"));
    let search = env::join_paths([&bin, &f.sdk]).unwrap();
    assert!(locate_with(&f.root, &f.managed, Some(&search), unexpected).is_err());
}

#[test]
fn selected_host_failure_does_not_fall_through_and_next_call_can_recover() {
    let f = fixture();
    let other = f.sdk.parent().unwrap().join("second");
    file(&other.join("dotnet"), 0o700);
    let search = env::join_paths([&f.sdk, &other]).unwrap();
    let err = locate_with(&f.root, &f.managed, Some(&search), |_, root| {
        assert_eq!(root, f.sdk);
        Err("first host failed".into())
    })
    .unwrap_err();
    assert_eq!(err, "first host failed");
    let result = locate_with(&f.root, &f.managed, Some(&search), |_, root| {
        assert_eq!(root, f.sdk);
        Ok(f.fxr.clone())
    });
    assert_eq!(result.unwrap(), f.fxr);
}

#[test]
fn managed_library_must_be_installed_outside_the_repository() {
    let f = fixture();
    let path = Some(f.sdk.as_os_str());
    let local = f.root.join("managed");
    file(&local.join(NETHOST), 0o600);
    let alias = f.sdk.join("alias");
    symlink(&local, &alias).unwrap();
    for dir in [&local, &alias, Path::new("managed")] {
        assert!(locate_with(&f.root, dir, path, unexpected).is_err());
    }
    assert!(locate_with(Path::new("."), &f.managed, path, unexpected).is_err());
    let lib = f.managed.join(NETHOST);
    fs::remove_file(&lib).unwrap();
    assert!(locate_with(&f.root, &f.managed, path, unexpected).is_err());
    symlink(local.join(NETHOST), &lib).unwrap();
    assert!(locate_with(&f.root, &f.managed, path, unexpected).is_err());
}

#[test]
fn returned_host_must_be_a_regular_member_of_the_same_installation() {
    let f = fixture();
    let foreign = f
        .sdk
        .parent()
        .unwrap()
        .join("other/host/fxr/10.0.3")
        .join(HOSTFXR);
    file(&foreign, 0o600);
    let check = |file: &Path| {
        locate_with(&f.root, &f.managed, Some(f.sdk.as_os_str()), |_, _| {
            Ok(file.to_owned())
        })
    };
    let alternate = f.sdk.join("host/fxr/next");
    symlink(foreign.parent().unwrap(), &alternate).unwrap();
    for invalid in [
        Path::new(HOSTFXR),
        &foreign,
        &alternate.join(HOSTFXR),
        &f.sdk.join("dotnet"),
        &f.sdk.join("host/fxr/10.0.3/../10.0.3").join(HOSTFXR),
    ] {
        assert!(check(invalid).is_err(), "{invalid:?}");
    }
    fs::remove_file(&f.fxr).unwrap();
    assert!(check(&f.fxr).is_err());
    fs::create_dir(&f.fxr).unwrap();
    assert!(check(&f.fxr).is_err());
    fs::remove_dir(&f.fxr).unwrap();
    let local = f.root.join(HOSTFXR);
    file(&local, 0o600);
    symlink(local, &f.fxr).unwrap();
    assert!(check(&f.fxr).is_err());
}

#[test]
fn nethost_receives_only_the_explicit_root_and_preserves_unix_bytes() {
    let root = Path::new(OsStr::from_bytes(b"/sdk-\xff"));
    let name = b"/sdk-\xff/host/fxr/10.0.3/library\0";
    let found = query(root, |buf, len, params| {
        assert_eq!(*len, buf.len());
        assert_eq!(params.size, 3 * size_of::<usize>());
        assert!(params.assembly_path.is_null());
        // SAFETY: query owns the root CString for the entire callback.
        let actual = unsafe { CStr::from_ptr(params.dotnet_root) };
        assert_eq!(actual.to_bytes(), root.as_os_str().as_bytes());
        buf[..name.len()].copy_from_slice(name);
        *len = name.len();
        0
    })
    .unwrap();
    assert_eq!(found.as_os_str().as_bytes(), &name[..name.len() - 1]);
}

#[test]
fn nethost_errors_and_inconsistent_lengths_are_never_paths() {
    let root = Path::new("/sdk");
    for bytes in [b"".as_slice(), b"\0", b"/sdk", b"/sdk\0x\0"] {
        assert!(
            query(root, |buf, len, _| {
                buf[..bytes.len()].copy_from_slice(bytes);
                *len = bytes.len();
                0
            })
            .is_err()
        );
    }
    assert!(
        query(root, |_, len, _| {
            *len = usize::MAX;
            0
        })
        .is_err()
    );
    let error = query(root, |_, len, _| {
        *len = usize::MAX;
        0x80008098u32 as i32
    })
    .unwrap_err();
    assert!(error.contains("0x80008098"));
}
