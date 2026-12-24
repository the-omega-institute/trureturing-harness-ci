use std::cell::Cell;
use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};
use trureturing_solution_filemap::{STATE, dispatch};

#[test]
fn whole_repository_then_unfiltered_solution_even_when_the_check_fails() {
    let files = [
        ".git/HEAD",
        ".git/trureturing-solution-source",
        "Meta/FILEMAP.toml",
        "Meta/FILEMAP.docs.reports.toml",
        "Meta/engineering-projects.json",
        "Makefile",
        "Meta/filemap-producer/mise.toml",
        "Meta/scribe-fetch/mise.toml",
        "Meta/current-admission/mise.toml",
        "Meta/local-gate/mise.toml",
        "Meta/tool-source-headroom/mise.toml",
        ".config/mise/conf.d/compiled-judge.toml",
        ".config/mise/conf.d/compiled-judge-runtime.toml",
        ".config/mise/conf.d/lean-inspector.toml",
        ".config/mise/conf.d/scribe-filemap.toml",
    ];
    for (check, solution, missing, drift, out, expected) in [
        (0, 0, false, 0, b"".as_slice(), 0),
        (0, 0, false, 0, b"\n", 1),
        (2, 0, false, 0, b"", 2),
        (2, 0, true, 0, b"", 2),
        (0, 0, true, 0, b"", 1),
        (2, 43, true, 0, b"diagnostic\n", 43),
        (0, 0, false, 2, b"", 1),
        (0, 0, false, 3, b"", 1),
        (2, 42, false, 3, b"", 42),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in files {
            if missing && name == "Meta/FILEMAP.docs.reports.toml" {
                continue;
            }
            let p = root.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, name).unwrap();
        }
        let n = Cell::new(0);
        let status = dispatch(
            &root,
            || {
                n.set(n.get() + 1);
                Ok([u8::from(drift == n.get()); 32])
            },
            |cmd| {
                assert_eq!(n.get(), 1);
                assert_eq!(cmd.get_program(), "make");
                assert_eq!(cmd.get_current_dir(), Some(root.as_path()));
                assert!(cmd.get_args().eq([
                    "--no-print-directory",
                    "-f",
                    "Makefile",
                    "filemap-conform"
                ]));
                Ok(Output {
                    status: ExitStatus::from_raw(check << 8),
                    stdout: out.to_vec(),
                    stderr: vec![b'\n'],
                })
            },
            |cmd| {
                assert_ne!(drift, 2, "changed inputs must stop dispatch");
                assert_eq!(n.get(), 2);
                assert_eq!(cmd.get_program(), "make");
                assert_eq!(cmd.get_current_dir(), Some(root.as_path()));
                let tools = root.join("tools");
                assert!(cmd.get_args().eq([
                    "-C",
                    tools.to_str().unwrap(),
                    "-f",
                    "Makefile",
                    "test"
                ]));
                let value = cmd.get_envs().find(|(k, _)| *k == STATE).unwrap().1;
                assert_eq!(value.is_some(), !missing && drift != 2);
                Ok(ExitStatus::from_raw(solution << 8))
            },
        )
        .unwrap();
        assert_eq!(n.get(), if drift == 2 { 2 } else { 3 });
        assert_eq!(status, expected);
        let folder = fs::read_dir(root.join(".git"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|path| path.is_dir())
            .unwrap();
        assert_eq!(fs::read(folder.join("stdout")).unwrap(), out);
        assert_eq!(fs::read(folder.join("stderr")).unwrap(), b"\n");
        assert_eq!(
            fs::read_to_string(folder.join("exit")).unwrap(),
            format!("{check}\n")
        );
    }
}
