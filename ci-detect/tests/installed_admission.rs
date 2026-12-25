use std::{env, path::Path, process::Command};

fn check_dispatch(binary: &Path) {
    let host = tempfile::tempdir().unwrap();
    for args in [
        &["selftest"][..],
        &["selftest", "--observations"],
        &["selftest", "--changed-paths-from", "changed"],
        &["selftest-source-inventory", "."],
        &["selftest-source-inventory"],
        &[
            "check-current",
            "--changed-paths-from",
            "changed",
            "selftest",
        ],
    ] {
        let result = Command::new(binary)
            .args(args)
            .current_dir(host.path())
            .env_clear()
            .env("PATH", host.path())
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{args:?}: {result:?}");
        assert!(result.stdout.is_empty(), "{args:?}: {result:?}");
        assert_eq!(
            String::from_utf8(result.stderr).unwrap(),
            "INFRASTRUCTURE_FAILURE USAGE: check-current [--scope-base SHA] | check-delta --protected-base SHA. Supply --changed-paths-from FILE [--scoped-reports-from FILE]\n",
            "{args:?}"
        );
    }
}

#[test]
fn rejects_selftest_before_managed_dispatch() {
    check_dispatch(Path::new(env!("CARGO_BIN_EXE_trureturing-admission")));
}

#[test]
#[ignore = "requires the unpacked Admission release under RUNNER_TEMP"]
fn installed_admission_rejects_selftest_without_inventories() {
    let root = env::var_os("RUNNER_TEMP").expect("RUNNER_TEMP");
    let install = Path::new(&root).join("installed");
    assert!(!install.join("selftest-sources").try_exists().unwrap());
    check_dispatch(&install.join("trureturing-admission"));
}
