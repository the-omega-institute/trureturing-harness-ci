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

fn driver_result(command: &mut Command, code: i32, stdout: &str, stderr: &str) {
    let actual = command.output().unwrap();
    assert_eq!(actual.status.code(), Some(code), "{actual:?}");
    assert_eq!(actual.stdout, stdout.as_bytes(), "{actual:?}");
    assert_eq!(actual.stderr.is_empty(), stderr.is_empty(), "{actual:?}");
    assert!(
        String::from_utf8_lossy(&actual.stderr).contains(stderr),
        "{actual:?}"
    );
}

// A different Rust candidate supplies its own inventory and can stop in
// the middle of a valid stream. Never consult Git or the installed scanner.
fn candidate() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    assert_eq!(args, [env::var_os("EXPECTED_TREE").unwrap()]);
    io::stdout()
        .write_all(&fs::read("records").unwrap())
        .unwrap();
    io::stdout().flush().unwrap();
    match env::var("ENGINE_FAULT").as_deref() {
        Ok("exit") => {
            eprintln!("inventory unavailable");
            exit(17);
        }
        Ok("signal") => {
            rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::TERM)
                .unwrap()
        }
        _ => (),
    }
}

fn selection(driver: &Path, engine: &Path, root: &Path, bin: &Path) {
    let caller = tempfile::tempdir().unwrap();
    let cwd = caller.path();
    let link = cwd.join("linked tree");
    symlink(root, &link).unwrap();
    let auto = || {
        let mut cmd = Command::new(driver);
        cmd.current_dir(cwd)
            .env("PATH", bin)
            .env("MOCK_TOP", root)
            .env("EXPECTED_TREE", &link)
            .env_remove("ENGINE_FAULT")
            .arg(&link);
        cmd
    };
    let selected = |name: &str| {
        let mut cmd = auto();
        cmd.args(["--engine", name]);
        cmd
    };
    let built = root.join("ci-detect/target/release/trureturing-judge-surface-engine");
    let alt = "another scanner";
    symlink(env::current_exe().unwrap(), cwd.join(alt)).unwrap();
    symlink(engine, bin.join(alt)).unwrap();
    symlink(engine, bin.join("trureturing-judge-surface-engine")).unwrap();
    driver_result(&mut auto(), 64, "", link.to_str().unwrap());
    fs::create_dir_all(built.parent().unwrap()).unwrap();
    symlink(engine, &built).unwrap();
    let summary = "REAL_SURFACE_RESULT files=2 findings=0\n";
    driver_result(&mut auto(), 0, summary, "");
    driver_result(auto().arg("--engine").arg(driver), 1, "", "driver itself");
    driver_result(&mut selected("missing"), 64, "", "missing");
    symlink(engine, cwd.join("legacy.dll")).unwrap();
    driver_result(&mut selected("legacy.dll"), 64, "", "DLLs are unsupported");
    let relative = cwd.join("not executable");
    fs::write(&relative, "exit 64\n").unwrap();
    driver_result(
        &mut selected("not executable"),
        1,
        "",
        "sl030-real-surface:",
    );
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&relative, fs::Permissions::from_mode(0o755)).unwrap();
    driver_result(
        &mut selected("not executable"),
        1,
        "",
        "sl030-real-surface:",
    );
    driver_result(
        Command::new(driver)
            .arg(cwd.join("no tree"))
            .args(["--engine", "missing"]),
        1,
        "",
        "directory does not exist",
    );
    driver_result(auto().arg("--engine"), 1, "", "usage:");
    let records = cwd.join("records");
    // A legal filename or diagnostic must never become a second result line.
    let embedded = json!({
        "path":"a\r\nREAL_SURFACE_RESULT files=1 findings=0",
        "messages":["first\nREAL_SURFACE_RESULT files=1 findings=1\r\n"]
    });
    let visible = "SL-030 a\\r\\nREAL_SURFACE_RESULT files=1 findings=0: first\\nREAL_SURFACE_RESULT files=1 findings=1\\r\\n\n";
    fs::write(&records, format!("{embedded}\n")).unwrap();
    driver_result(&mut selected(alt), 1, visible, "final counts");
    let complete = format!("{embedded}\n{{\"files\":1,\"findings\":1}}\n");
    fs::write(&records, complete).unwrap();
    driver_result(
        selected(alt).env("ENGINE_FAULT", "exit"),
        1,
        visible,
        "exit status: 17",
    );
    driver_result(
        &mut selected(alt),
        1,
        &format!("{visible}REAL_SURFACE_RESULT files=1 findings=1\n"),
        "",
    );
    let twelve: String = (0..12)
        .map(|i| format!("{}\n", json!({"path":format!("file-{i:02}"),"messages":[]})))
        .collect();
    let clean = format!("{twelve}{}\n", json!({"files":12,"findings":0}));
    let thirteen = format!(
        "{twelve}{}\n",
        json!({"path":"last","messages":["one","two"]})
    );
    let end = format!("{}\n", json!({"files":13,"findings":2}));
    let prefix = "SL-030 last: one\nSL-030 last: two\n";
    let recovered = "REAL_SURFACE_RESULT files=12 findings=0\n";
    fs::write(&records, &clean).unwrap();
    driver_result(&mut selected(alt), 0, recovered, "");
    fs::write(&records, format!("{thirteen}{end}")).unwrap();
    driver_result(
        &mut selected(alt),
        1,
        &format!("{prefix}REAL_SURFACE_RESULT files=13 findings=2\n"),
        "",
    );
    driver_result(
        selected(alt).env("ENGINE_FAULT", "exit"),
        1,
        prefix,
        "inventory unavailable\nsl030-real-surface: candidate Engine scan failed (exit status: 17)",
    );
    driver_result(
        selected(alt).env("ENGINE_FAULT", "signal"),
        1,
        prefix,
        "candidate Engine scan failed",
    );
    driver_result(&mut auto(), 0, summary, "");
    fs::write(&records, &thirteen).unwrap();
    driver_result(
        selected(alt).env("ENGINE_FAULT", "exit"),
        1,
        prefix,
        "inventory unavailable\nsl030-real-surface: candidate Engine scan failed (exit status: 17)",
    );
    for tail in [
        "",
        "bad\n",
        end.trim_end(),
        "{}\n",
        "{\"files\":13,\"findings\":1}\n",
        "{\"files\":14,\"findings\":2}\n",
        "{\"files\":13,\"findings\":2,\"messages\":[]}\n",
        "{\"files\":13,\"files\":13,\"findings\":2}\n",
        "{\"path\":\"last\",\"messages\":[]}\n",
        "{\"path\":\"a\",\"messages\":[]}\n",
        "{\"path\":\"z\",\"messages\":[7]}\n",
        &format!("{end}{end}"),
        &format!("{end}{{\"path\":\"z\",\"messages\":[]}}\n"),
    ] {
        fs::write(&records, format!("{thirteen}{tail}")).unwrap();
        driver_result(&mut selected(alt), 1, prefix, "sl030-real-surface:");
    }
    for bytes in [
        b"".as_slice(),
        b"\xff\n",
        b"{\"path\":\"\",\"messages\":[]}\n",
    ] {
        fs::write(&records, bytes).unwrap();
        driver_result(&mut selected(alt), 1, "", "sl030-real-surface:");
    }
    fs::write(&records, &clean).unwrap();
    driver_result(
        selected(alt).stdout(fs::File::open(&records).unwrap()),
        1,
        "",
        "sl030-real-surface:",
    );
    driver_result(&mut selected(alt), 0, recovered, "");
}

fn main() {
    if Path::new(&env::args_os().next().unwrap())
        .file_name()
        .unwrap()
        == "git"
    {
        return git();
    }
    if env::var_os("EXPECTED_TREE").is_some() {
        return candidate();
    }
    let driver = env::var_os("JUDGE_DRIVER_UNDER_TEST")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_trureturing-judge-surface").into());
    let engine = env::var_os("JUDGE_ENGINE_UNDER_TEST")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_trureturing-judge-surface-engine").into());
    let bin = tempfile::tempdir().unwrap();
    symlink(env::current_exe().unwrap(), bin.path().join("git")).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("working tree");
    let index = root.join("index");
    for path in [YAML, SCRIPT] {
        fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
    }
    let command = || {
        let mut cmd = Command::new(&engine);
        cmd.env("PATH", bin.path()).env("MOCK_TOP", &root);
        cmd
    };
    let run = || command().arg(&root).output().unwrap();
    let installed = || {
        let mut cmd = Command::new(&driver);
        cmd.env("PATH", bin.path())
            .env("MOCK_TOP", &root)
            .arg(&root)
            .arg("--engine")
            .arg(&engine);
        cmd
    };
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
    driver_result(
        &mut installed(),
        1,
        &format!(
            "SL-030 {YAML}: {MESSAGE}\nSL-030 {SCRIPT}: {MESSAGE}\nREAL_SURFACE_RESULT files=2 findings=2\n"
        ),
        "",
    );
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
    driver_result(&mut installed(), 1, "", "Meta/tools-release.json");
    expect(run(), 1, &[], "Meta/tools-release.json");
    let before_pin = fs::read_to_string(&index).unwrap();
    fs::write(
        &index,
        before_pin.clone() + &entry("Meta/tools-release.json"),
    )
    .unwrap();
    expect(run(), 1, &[], "Meta/tools-release.json");
    fs::remove_file(pin).unwrap();
    driver_result(&mut installed(), 1, "", "Meta/tools-release.json");
    expect(run(), 1, &[], "Meta/tools-release.json");
    fs::write(&index, before_pin).unwrap();
    driver_result(
        &mut installed(),
        0,
        "REAL_SURFACE_RESULT files=2 findings=0\n",
        "",
    );
    selection(Path::new(&driver), Path::new(&engine), &root, bin.path());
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
