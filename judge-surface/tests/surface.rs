//! Drive the release CLI with a Rust stand-in for the external dotnet bridge.
use serde_json::json;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const BINARY: &str = env!("CARGO_BIN_EXE_trureturing-judge-surface");
const DLL: &str = "StrataLint.Engine.dll";

fn main() {
    let program = env::args_os().next().unwrap();
    if Path::new(&program).file_name().unwrap() == "dotnet" {
        bridge();
    } else {
        exercise();
    }
}

// The candidate owns inventory and scanning. Each selected Engine supplies
// its own stream, including any diagnostics emitted before a scan failure.
fn bridge() {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    assert_eq!(args.len(), 3);
    let binary = Path::new(BINARY).canonicalize().unwrap();
    assert_eq!(args[0], binary.with_file_name("bridge").join("Scan.dll"));
    assert_eq!(args[1], args[1].canonicalize().unwrap());
    assert_eq!(
        args[2],
        PathBuf::from(env::var_os("EXPECTED_ROOT").unwrap())
    );
    io::stdout()
        .write_all(&fs::read(&args[1]).unwrap())
        .unwrap();
    if env::var_os("SCAN_ERROR").is_some() {
        eprintln!("inventory unavailable");
        process::exit(17);
    }
}

struct Workspace(PathBuf);

impl Drop for Workspace {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn scan(tree: &Path) -> Command {
    let mut command = Command::new(BINARY);
    command
        .current_dir(tree)
        .env("PATH", tree.parent().unwrap())
        .env("PWD", tree)
        .env("EXPECTED_ROOT", tree)
        .env_remove("SCAN_ERROR")
        .arg(".");
    command
}

fn expect(output: Output, code: i32, stdout: &str, stderr: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert_eq!(output.stdout, stdout.as_bytes(), "{output:?}");
    assert_eq!(output.stderr, stderr.as_bytes(), "{output:?}");
}

fn explicit(tree: &Path, engine: &Path) -> Output {
    scan(tree).arg("--engine").arg(engine).output().unwrap()
}

fn exercise() {
    let dir = env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("judge surface {}", process::id()));
    fs::create_dir(&dir).unwrap();
    let workspace = Workspace(dir);
    let root = &workspace.0;
    symlink(env::current_exe().unwrap(), root.join("dotnet")).unwrap();
    let tree = root.join("candidate tree");
    fs::create_dir(&tree).unwrap();
    let alias = root.join("linked");
    symlink(&tree, &alias).unwrap();

    for path in [&tree, &alias] {
        expect(scan(path).output().unwrap(), 64, "", &format!(
            "sl030-real-surface: no built StrataLint.Engine.dll under the CLI output of {} (run make -C tools dotnet)\n",
            path.display()
        ));
    }
    let detached = root.join("installed engine").join(DLL);
    fs::create_dir(detached.parent().unwrap()).unwrap();
    let clean: String = (0..12)
        .map(|i| format!("{}\n", json!({"path":format!("input-{i}"), "messages":[]})))
        .collect();
    fs::write(&detached, &clean).unwrap();
    let summary = "REAL_SURFACE_RESULT files=12 findings=0\n";
    expect(explicit(&tree, &detached), 0, summary, "");

    let release = tree.join("tools/StrataLint.Cli/bin/Release");
    let built = release.join("net10.0").join(DLL);
    fs::create_dir_all(built.parent().unwrap()).unwrap();
    fs::write(&built, &clean).unwrap();
    let other = release.join("net11.0").join(DLL);
    fs::create_dir(other.parent().unwrap()).unwrap();
    fs::write(&other, "invalid record").unwrap();
    expect(scan(&tree).output().unwrap(), 0, summary, "");
    expect(explicit(&tree, &built), 0, summary, "");

    let missing = root.join("missing.dll");
    expect(
        explicit(&tree, &missing),
        64,
        "",
        &format!(
            "sl030-real-surface: selected StrataLint.Engine.dll is missing: {}\n",
            missing.display()
        ),
    );

    // The command must count only rows returned by the selected inventory.
    fs::write(tree.join("extra file"), "untracked").unwrap();
    expect(scan(&tree).output().unwrap(), 0, summary, "");
    let clean_extra = json!({"path":"extra file","messages":[]});
    fs::write(&built, format!("{clean}{clean_extra}\n")).unwrap();
    expect(
        scan(&tree).output().unwrap(),
        0,
        "REAL_SURFACE_RESULT files=13 findings=0\n",
        "",
    );
    let rejected = json!({"path":"extra file","messages":["historical read"]});
    fs::write(&built, format!("{clean}{rejected}\n")).unwrap();
    expect(
        scan(&alias).output().unwrap(),
        1,
        "SL-030 extra file: historical read\nREAL_SURFACE_RESULT files=13 findings=1\n",
        "",
    );
    expect(explicit(&tree, &detached), 0, summary, "");
    fs::write(&built, &clean).unwrap();
    expect(scan(&tree).output().unwrap(), 0, summary, "");

    expect(scan(&tree).env("SCAN_ERROR", "1").output().unwrap(), 1, "",
        "inventory unavailable\nsl030-real-surface: candidate Engine scan failed (exit status: 17)\n");
    for (row, reason) in [
        (json!({"messages":[]}), "missing candidate path"),
        (json!({"path":"p"}), "missing candidate findings"),
        (
            json!({"path":"p","messages":[7]}),
            "invalid candidate finding",
        ),
    ] {
        fs::write(&detached, format!("{clean}{row}\n")).unwrap();
        expect(
            explicit(&tree, &detached),
            1,
            "",
            &format!("sl030-real-surface: {reason}\n"),
        );
    }
    fs::write(&detached, &clean).unwrap();
    expect(explicit(&tree, &detached), 0, summary, "");
    println!("Candidate selection, scan results, failures and recovery passed");
}
