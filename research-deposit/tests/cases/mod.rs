use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Read},
    os::{
        fd::AsFd,
        unix::fs::{symlink, MetadataExt},
    },
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
};

pub mod collect;
pub mod lane_status;

// Only a mock that received the newly created file can mark it for cleanup.
fn remember_log(root: &Path, stage: &str, file: impl AsFd) {
    let file = fs::File::from(file.as_fd().try_clone_to_owned().unwrap());
    let meta = file.metadata().unwrap();
    assert!(meta.is_file());
    fs::write(root.join(stage), format!("{}:{}", meta.dev(), meta.ino())).unwrap();
}

fn remove_log(root: &Path, stage: &str, path: &Path) -> bool {
    let witness = root.join(stage);
    if !witness.exists() {
        return false;
    }
    let id = fs::read_to_string(&witness).unwrap();
    fs::remove_file(witness).unwrap();
    let meta = fs::symlink_metadata(path).unwrap();
    if !meta.is_file() || id != format!("{}:{}", meta.dev(), meta.ino()) {
        return false;
    }
    fs::remove_file(path).unwrap();
    true
}

pub fn stale_log(root: &Path) {
    let path = root.join("op-land-emit1-1.log");
    fs::write(&path, "stale").unwrap();
    assert!(!remove_log(root, "emit1", &path));
    let other = fs::File::create_new(root.join("other.log")).unwrap();
    remember_log(root, "emit1", other);
    assert!(!remove_log(root, "emit1", &path));
    assert_eq!(fs::read_to_string(path).unwrap(), "stale");
    println!("land: stale log preserved with absent and mismatched file identity");
}

pub struct Fixture(pub PathBuf);

impl Fixture {
    pub fn new() -> Self {
        let root =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("deposit cases {}", process::id()));
        fs::create_dir(&root).unwrap();
        let bin = root.join("commands");
        fs::create_dir(&bin).unwrap();
        for tool in ["git", "make", "mise", "df", "ls", "date", "gh"] {
            symlink(env::current_exe().unwrap(), bin.join(tool)).unwrap();
        }
        Self(root.canonicalize().unwrap())
    }

    pub fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_trureturing-research-deposit"));
        cmd.current_dir(&self.0)
            .env_clear()
            .env("PATH", self.0.join("commands"))
            .env("HOME", &self.0)
            .env("TMPDIR", &self.0)
            .env("DEPOSIT_FIXTURE", &self.0);
        cmd
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[derive(Default)]
pub struct Plan(Vec<Value>);

impl Plan {
    pub fn step(&mut self, argv: &[&str], stdout: &str, code: i32) {
        self.0.push(json!([argv, stdout, code]));
    }

    pub fn run(&self, root: &Path, cmd: &mut Command, code: i32, stdout: &str, stderr: &str) {
        let script = root.join("steps");
        fs::write(&script, serde_json::to_vec(&self.0).unwrap()).unwrap();
        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let output = child.wait_with_output().unwrap();
        let remaining = fs::read_to_string(script).unwrap();
        assert!(
            !root.join("unexpected").exists() && remaining == "[]",
            "unexpected {:?}, remaining {remaining}, {output:?}",
            fs::read_to_string(root.join("unexpected"))
        );
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert_eq!(String::from_utf8(output.stderr).unwrap(), stderr);
        let actual = String::from_utf8(output.stdout).unwrap();
        assert_eq!(actual, stdout.replace("{pid}", &pid.to_string()));
        if actual.contains("COMMIT_EXIT=") {
            let message = format!("/tmp/op-land-message-{pid}.log");
            assert_eq!(
                fs::read_to_string(root.join("message-path")).unwrap(),
                message
            );
            assert_eq!(
                fs::read_to_string(root.join("message-at-commit")).unwrap(),
                "Deposit changes\n\nResearch-Input: controlled\n"
            );
        }
        for (marker, stage) in [
            ("LEAN_REPORT_EXIT=", "report"),
            ("LEDGER_ALIGN_EXIT=", "align"),
            ("EMIT1_EXIT=", "emit1"),
            ("EMIT2_EXIT=", "emit2"),
            ("SCRIBE_TEST_EXIT=", "scribe"),
            ("COMMIT_EXIT=", "message"),
            ("PUSH_EXIT=", "push"),
        ] {
            if actual.lines().any(|line| line.starts_with(marker)) {
                let path = format!("/tmp/op-land-{stage}-{pid}.log");
                assert!(
                    remove_log(root, stage, Path::new(&path)),
                    "{stage} log ownership"
                );
            } else {
                assert!(!root.join(stage).exists());
            }
        }
        let stages = actual
            .lines()
            .filter(|line| line.contains("_EXIT="))
            .collect::<Vec<_>>();
        if !stages.is_empty() {
            println!("deposit stages {stages:?}");
        }
    }
}

// The test executable also implements every command visible on the child's PATH.
pub fn mock(root: &Path) -> ! {
    let mut args = env::args();
    let program = args.next().unwrap();
    let name = Path::new(&program).file_name().unwrap().to_str().unwrap();
    let mut argv = vec![name.to_owned()];
    argv.extend(args);
    let unexpected = root.join("unexpected");
    assert!(!unexpected.exists());
    fs::write(&unexpected, format!("{argv:?}")).unwrap();
    let script = root.join("steps");
    let mut steps: Vec<Value> = serde_json::from_slice(&fs::read(&script).unwrap()).unwrap();
    let first = steps.remove(0);
    assert_eq!(
        env::current_dir().unwrap(),
        root.join(env::var("MOCK_CWD").as_deref().unwrap_or(""))
    );
    assert_eq!(io::stdin().read(&mut [0]).unwrap(), 0);
    if name == "git" && argv.get(1).is_some_and(|s| s == "commit") {
        fs::write(root.join("message-path"), &argv[4]).unwrap();
        let mut file = fs::File::open(&argv[4]).unwrap();
        remember_log(root, "message", &file);
        io::copy(
            &mut file,
            &mut fs::File::create(root.join("message-at-commit")).unwrap(),
        )
        .unwrap();
        argv[4] = "<message-file>".into();
    }
    assert_eq!(json!(argv), first[0]);
    let code = first[2].as_i64().unwrap() as i32;
    if name == "mise" && argv[1] == "--quiet" && argv[2] == "-C" {
        assert_eq!(env::var("MISE_ACTIVATE_AGGRESSIVE").as_deref(), Ok("1"));
    }
    if name == "gh" && argv.iter().any(|arg| arg == "--repo") {
        assert!(env::var_os("GH_TOKEN").is_none() && env::var_os("GITHUB_TOKEN").is_none());
    }
    let mut reply = first[1].as_str().unwrap().to_owned();
    if env::var_os("CASE").is_some() {
        let stage = match (name, argv[1].as_str()) {
            ("make", "lean-report-prepare") => Some("report"),
            ("make", "--no-print-directory") => Some("align"),
            ("make", "emit") if root.join("emit1").exists() => Some("emit2"),
            ("make", "emit") => Some("emit1"),
            ("mise", "--quiet") if argv.last().unwrap() == "renderer-corpus" => Some("scribe"),
            ("git", "-c") => Some("push"),
            _ => None,
        };
        if let Some(stage) = stage {
            remember_log(root, stage, io::stdout());
        }
        if let Some(value) = super::apply(root, &argv, code) {
            reply = value;
        }
    }
    fs::write(script, serde_json::to_vec(&steps).unwrap()).unwrap();
    fs::remove_file(unexpected).unwrap();
    if name == "gh" && code != 0 {
        eprintln!("unavailable");
    }
    print!("{reply}");
    process::exit(code)
}
