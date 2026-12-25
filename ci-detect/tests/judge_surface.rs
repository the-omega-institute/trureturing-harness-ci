//! Exercise the candidate executable with an out-of-tree Git double.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Output, Stdio, exit},
    time::Duration,
};
use wait_timeout::ChildExt;

const SCRIPT: &str = "tools/scripts/workflow/file name.yaml";
const YAML: &str = ".github/workflows/check.yml";
const MESSAGE: &str = "line 1: git show operand 'OLD:p' materializes another revision's file; only HEAD may be materialized on the judge surface (SL-030, CLAUDE.md rule 19: base data enters the candidate judge through its snapshot reader)";

fn git() {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["rev-parse", "--show-toplevel"] {
        println!("{}", env::var("MOCK_TOP").unwrap());
        return;
    }
    assert_eq!(args, ["ls-files", "--stage", "-z"]);
    if Path::new("fail").is_file() {
        eprintln!("index unavailable");
        exit(42);
    }
    io::stdout().write_all(&fs::read("index").unwrap()).unwrap();
}

fn entry(path: &str) -> String {
    format!("100644 {} 0\t{path}\0", "1".repeat(40))
}

fn expect(output: Output, code: i32, rows: &[Value], error: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert_eq!(output.stderr.is_empty(), error.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(error),
        "{output:?}"
    );
    if !rows.is_empty() {
        assert_eq!(output.stdout.last(), Some(&b'\n'));
    }
    let actual: Vec<Value> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(actual, rows);
}

fn main() {
    if Path::new(&env::args_os().next().unwrap())
        .file_name()
        .unwrap()
        == "git"
    {
        return git();
    }
    let bin = tempfile::tempdir().unwrap();
    symlink(env::current_exe().unwrap(), bin.path().join("git")).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("working tree");
    let index = root.join("index");
    for path in [YAML, SCRIPT] {
        fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
    }
    let command = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_trureturing-judge-surface-engine"));
        cmd.env("PATH", bin.path()).env("MOCK_TOP", &root);
        cmd
    };
    let run = || command().arg(&root).output().unwrap();
    expect(command().output().unwrap(), 64, &[], "usage:");
    expect(
        command().arg(root.join(".github")).output().unwrap(),
        1,
        &[],
        "root of the Git worktree",
    );
    fs::write(&index, "").unwrap();
    let empty = json!({"files":0, "findings":0});
    expect(run(), 0, &[empty], "");
    fs::write(root.join("fail"), "").unwrap();
    expect(run(), 1, &[], "index unavailable");
    fs::remove_file(root.join("fail")).unwrap();
    for (bytes, error) in [
        (
            entry(YAML).repeat(2).into_bytes(),
            "duplicate repository entry",
        ),
        (entry(YAML).replace(" 0\t", " 2\t").into_bytes(), "unmerged"),
        (
            entry(YAML).trim_end_matches('\0').as_bytes().to_owned(),
            "unterminated entry",
        ),
        (b"100644 a 0\t\xff\0".to_vec(), "invalid UTF-8"),
        (b"not metadata\0".to_vec(), "invalid metadata"),
    ] {
        fs::write(&index, bytes).unwrap();
        expect(run(), 1, &[], error);
    }
    fs::write(&index, entry(".github/../other")).unwrap();
    expect(run(), 1, &[], "invalid tracked path");
    fs::write(root.join(".github/untracked"), "git show OLD:p").unwrap();
    // The unrelated tracked entry is deliberately absent from the worktree.
    fs::write(&index, entry(SCRIPT) + &entry("README") + &entry(YAML)).unwrap();
    fs::write(root.join(YAML), "run: git show OLD:p").unwrap();
    let first = json!({"path": YAML, "messages":[MESSAGE]});
    expect(run(), 1, std::slice::from_ref(&first), "file name.yaml");
    let script = root.join(SCRIPT);
    let fifo = std::ffi::CString::new(script.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: the private fixture path is NUL-terminated and lives through the call.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let mut child = command()
        .arg(&root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(10))
        .unwrap()
        .is_none()
    {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("candidate blocked on FIFO");
    }
    expect(
        child.wait_with_output().unwrap(),
        1,
        std::slice::from_ref(&first),
        "regular file",
    );
    fs::remove_file(&script).unwrap();
    fs::write(&script, "git show OLD:p").unwrap();
    expect(
        run(),
        0,
        &[
            first,
            json!({"path":SCRIPT,"messages":[MESSAGE]}),
            json!({"files":2,"findings":2}),
        ],
        "",
    );
    // The same index must see edits without any restaging.
    fs::write(root.join(YAML), "run: git show HEAD:p").unwrap();
    fs::write(&script, "echo ok").unwrap();
    let clean = [
        json!({"path":YAML,"messages":[]}),
        json!({"path":SCRIPT,"messages":[]}),
        json!({"files":2,"findings":0}),
    ];
    expect(run(), 0, &clean, "");
    fs::create_dir(root.join("Meta")).unwrap();
    let pin = root.join("Meta/tools-release.json");
    fs::write(&pin, "{}").unwrap();
    expect(run(), 1, &[], "Meta/tools-release.json");
    let before_pin = fs::read_to_string(&index).unwrap();
    fs::write(
        &index,
        before_pin.clone() + &entry("Meta/tools-release.json"),
    )
    .unwrap();
    expect(run(), 1, &[], "Meta/tools-release.json");
    fs::remove_file(pin).unwrap();
    expect(run(), 1, &[], "Meta/tools-release.json");
    fs::write(&index, before_pin).unwrap();
    expect(run(), 0, &clean, "");
    expect(
        command()
            .arg(&root)
            .stdout(fs::File::open(&index).unwrap())
            .output()
            .unwrap(),
        1,
        &[],
        "sl030-real-surface",
    );
    expect(run(), 0, &clean, "");

    let early = ".github/\u{10000}";
    let late = ".github/\u{e000}";
    fs::write(&index, entry(late) + &entry(early)).unwrap();
    fs::write(root.join(early), b"\xef\xbb\xbfgit show OLD:p\n#\xff").unwrap();
    let words = "\u{feff}git show OLD:p";
    for body in [
        words
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
        words.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        words
            .chars()
            .flat_map(|c| (c as u32).to_le_bytes())
            .collect(),
        words
            .chars()
            .flat_map(|c| (c as u32).to_be_bytes())
            .collect(),
    ] {
        fs::write(root.join(late), body).unwrap();
        expect(
            run(),
            0,
            &[
                json!({"path":early,"messages":[MESSAGE]}),
                json!({"path":late,"messages":[MESSAGE]}),
                json!({"files":2,"findings":2}),
            ],
            "",
        );
    }
}
