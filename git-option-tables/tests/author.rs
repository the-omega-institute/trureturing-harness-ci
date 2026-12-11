use std::fs;
use std::path::Path;
use std::process::Command;

const SCRIPT: &str = "tools/scripts/agent/gen-judge-surface-git-options.py";
const TABLE: &str = "tools/StrataLint.Engine/Rules/Trust/JudgeSurfaceGitOptionTables.cs";

#[test]
fn maintainer_command() {
    let Some(input) = std::env::var_os("GIT_OPTIONS_ORIGINAL") else {
        return;
    };
    let original = Path::new(&input);
    let native = env!("CARGO_BIN_EXE_trureturing-git-option-tables");
    let original_run = tempfile::tempdir().unwrap();
    let new_run = tempfile::tempdir().unwrap();
    for tmp in [original_run.path(), new_run.path()] {
        for path in [SCRIPT, TABLE] {
            fs::create_dir_all(tmp.join(path).parent().unwrap()).unwrap();
            fs::copy(original.join(path), tmp.join(path)).unwrap();
        }
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(tmp)
            .status()
            .unwrap()
            .success());
    }
    for phase in [
        "initial", "generate", "clean", "corrupt", "restore", "restored",
    ] {
        if phase == "corrupt" {
            for tmp in [original_run.path(), new_run.path()] {
                let target = tmp.join(TABLE);
                let bytes = fs::read_to_string(&target).unwrap();
                let changed = bytes.replacen("OptionArity.Required", "OptionArity.Invalid", 1);
                assert_ne!(bytes, changed);
                fs::write(target, changed).unwrap();
            }
        }
        let rewrite = phase == "generate" || phase == "restore";
        let mut author = Command::new("python3");
        author
            .arg("-B")
            .arg(original_run.path().join(SCRIPT))
            .current_dir(original_run.path());
        let mut issued = Command::new(native);
        issued
            .arg("--repository")
            .arg(new_run.path())
            .current_dir(new_run.path());
        for command in [&mut author, &mut issued] {
            command
                .env("LC_ALL", "C")
                .env("PAGER", "cat")
                .env("MANPAGER", "cat");
            if !rewrite {
                command.arg("--check");
            }
        }
        let old = author.output().unwrap();
        let new = issued.output().unwrap();
        assert_eq!(old.status.code(), new.status.code(), "{phase}");
        assert_eq!(old.stdout, new.stdout, "{phase} stdout");
        assert_eq!(old.stderr, new.stderr, "{phase} stderr");
        assert_eq!(
            fs::read(original_run.path().join(TABLE)).unwrap(),
            fs::read(new_run.path().join(TABLE)).unwrap(),
            "{phase} generated model"
        );
        if phase == "corrupt" {
            assert_eq!(new.status.code(), Some(1));
        } else if phase != "initial" {
            assert!(new.status.success(), "{phase}");
        }
    }
}
