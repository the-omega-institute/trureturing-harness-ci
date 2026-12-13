use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn proxy(dir: &Path) {
    let timeout = dir.join("timeout");
    fs::write(
        &timeout,
        "#!/bin/sh\n[ \"$1\" = 60 ] || exit 1\nshift\nexec \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(&timeout, fs::Permissions::from_mode(0o700)).unwrap();
    let bin = dir.join("nyxid");
    fs::write(
        &bin,
        r#"#!/bin/sh
set -eu
[ "$1 $2 $3 $4 $5" = "ssh exec --principal tester fixture" ]
[ "$#" = 6 ] && [ -z "${NYXID_ACCESS_TOKEN+x}" ] || exit 9
case "$FAIL" in
    offline) exit 23 ;;
    discard) case "$6" in *'>>'*) exit 0 ;; esac ;;
    interrupted) case "$6" in *'>>'*) exit 3 ;; esac ;;
    corrupt) case "$6" in *'cut -c'*) printf 'AAAA'; exit 0 ;; esac ;;
esac
exec /bin/sh -c "$6"
"#,
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
}

fn invoke(root: &Path, args: &[&str], fail: &str, code: i32, label: &str) {
    let result = Command::new(env!("CARGO_BIN_EXE_trureturing-operator-transfer"))
        .current_dir(root)
        .args(args)
        .env("PATH", format!("{}:/bin:/usr/bin", root.display()))
        .env("OP_SSH_PRINCIPAL", "tester")
        .env("OP_SSH_SERVICE", "fixture")
        .env("OP_TRANSFER_CHUNK", "13")
        .env("FAIL", fail)
        .env("NYXID_ACCESS_TOKEN", "fixture-should-not-be-forwarded")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(code), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout).starts_with(label),
        "{result:?}"
    );
}

#[test]
fn transfer_a_brief_and_a_binary_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    proxy(root);
    let remote = "lane's files/brief $(touch unexpected)";
    for input in [b"hi\n".to_vec(), (0..=255).collect::<Vec<u8>>()] {
        fs::write(root.join("in"), &input).unwrap();
        invoke(root, &["push", "in", remote], "", 0, "PUSH_OK ");
        invoke(root, &["pull", remote, "out"], "", 0, "PULL_OK ");
        assert_eq!(fs::read(root.join("out")).unwrap(), input);
        assert!(!root.join("unexpected").exists());
    }
}

#[test]
fn reject_missing_files_and_incomplete_transfers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    proxy(root);
    fs::write(root.join("old"), b"keep").unwrap();
    fs::write(root.join("source"), b"replace").unwrap();
    invoke(root, &["push"], "", 1, "");
    invoke(root, &["push", "missing", "old"], "", 5, "PUSH_NO_SOURCE ");
    invoke(
        root,
        &["push", "source", "old"],
        "interrupted",
        3,
        "PUSH_CHUNK_FAIL ",
    );
    invoke(
        root,
        &["push", "source", "old"],
        "discard",
        4,
        "PUSH_SHA_MISMATCH ",
    );
    invoke(
        root,
        &["push", "source", "old"],
        "offline",
        2,
        "PUSH_INIT_FAIL ",
    );
    invoke(root, &["pull", "missing", "old"], "", 2, "PULL_NO_SOURCE ");
    invoke(
        root,
        &["pull", "source", "old"],
        "offline",
        2,
        "PULL_NO_SOURCE ",
    );
    invoke(
        root,
        &["pull", "source", "old"],
        "corrupt",
        5,
        "PULL_SHA_MISMATCH ",
    );
    assert_eq!(fs::read(root.join("old")).unwrap(), b"keep");
}

#[test]
fn rejects_invalid_chunk_lengths_before_contacting_the_host() {
    for size in ["0", "6001", "-1", "abc"] {
        let output = Command::new(env!("CARGO_BIN_EXE_trureturing-operator-transfer"))
            .args(["push", "unused", "remote"])
            .env("OP_TRANSFER_CHUNK", size)
            .env("PATH", "")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stderr, b"invalid transfer settings\n");
    }
}
