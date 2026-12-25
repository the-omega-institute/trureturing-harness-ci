//! Exercise the provider binary. Only Git, mise and the SDK are test doubles.
use flate2::{write::GzEncoder, Compression};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{exit, Command, Output, Stdio};

const PROFILE: &str = "Meta/worktree-allocator/restore";
const TOOL: &str = "http:trureturing-restore-archive";
const ARCHIVE: &str = "stratalint-restore-inputs.tar.gz";
const PROJECTS: usize = 52;

fn main() {
    let args: Vec<_> = env::args().collect();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    match Path::new(args[0]).file_name().unwrap().to_str().unwrap() {
        "git" => match &args[1..] {
            ["cat-file", "-e", "HEAD:Meta/worktree-allocator/restore/mise.toml"] => {
                if !Path::new("committed").exists() {
                    exit(1);
                }
            }
            ["show", "HEAD:Meta/worktree-allocator/restore/mise.toml"] => {
                print!("{}", fs::read_to_string("committed").unwrap());
            }
            ["show", "HEAD:.gitignore"] => {
                println!(".caller-review-prompt.md\n.echo-review.md\n.sshx-*")
            }
            ["show", "HEAD:lake-manifest.json"] => println!(
                "{}",
                json!({"packages":[{"name":"mathlib","rev":"a".repeat(40)}]})
            ),
            ["rev-list", "--count", "--end-of-options", "HEAD..refs/heads/dev"] => println!("0"),
            args => panic!("unexpected git arguments: {args:?}"),
        },
        "mise" => {
            let root = env::current_dir().unwrap();
            let profile = root.join(PROFILE);
            assert_eq!(&args[1..3], ["-C", profile.to_str().unwrap()]);
            match &args[3..] {
                ["install", TOOL] => fs::create_dir_all("installed").unwrap(),
                ["where", TOOL] => {
                    assert!(root.join("installed").is_dir());
                    println!("{}", root.display());
                }
                args => panic!("unexpected mise arguments: {args:?}"),
            }
        }
        "dotnet" => {
            assert_eq!(
                &args[1..],
                [
                    "restore",
                    "tools/StrataLint.sln",
                    "--locked-mode",
                    "--disable-build-servers"
                ]
            );
            restore();
        }
        _ => exercise(),
    }
}

fn archive() -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut add = |name: &str, data: &[u8]| {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, name, data).unwrap();
    };
    add("tools/StrataLint.sln", b"solution");
    add("tools/Directory.Build.props", b"props");
    for i in 0..PROJECTS {
        add(
            &format!("tools/p{i}/p{i}.csproj"),
            format!("project {i}").as_bytes(),
        );
        add(
            &format!("tools/p{i}/packages.lock.json"),
            format!("lock {i}").as_bytes(),
        );
    }
    tar.into_inner().unwrap().finish().unwrap()
}

fn restore() {
    assert_eq!(fs::read("tools/StrataLint.sln").unwrap(), b"solution");
    assert_eq!(fs::read("tools/Directory.Build.props").unwrap(), b"props");
    for i in 0..PROJECTS {
        let dir = format!("tools/p{i}");
        assert_eq!(
            fs::read_to_string(format!("{dir}/p{i}.csproj")).unwrap(),
            format!("project {i}")
        );
        assert_eq!(
            fs::read_to_string(format!("{dir}/packages.lock.json")).unwrap(),
            format!("lock {i}")
        );
    }
    let count = match fs::read_to_string("Directory.Build.props")
        .unwrap()
        .as_str()
    {
        "invalid" => {
            fs::write("tools/p0/packages.lock.json", "SDK changes").unwrap();
            eprintln!("invalid props");
            exit(17);
        }
        "incomplete" => PROJECTS - 1,
        "valid" => PROJECTS,
        _ => panic!("unexpected restore"),
    };
    for i in 0..count {
        let obj = format!("tools/p{i}/obj");
        fs::create_dir_all(&obj).unwrap();
        fs::copy(
            format!("tools/p{i}/packages.lock.json"),
            format!("{obj}/project.assets.json"),
        )
        .unwrap();
    }
    println!("SDK output");
}

fn provider(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_trureturing-contributor-restore"));
    cmd.current_dir(root).env("PATH", root);
    cmd
}

fn rejected(output: Output, reason: &str) {
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains(reason), "{error}");
}

fn present(root: &Path, receipt: &Value) -> Output {
    let mut child = provider(root)
        .arg("present")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{receipt}").unwrap();
    child.wait_with_output().unwrap()
}

fn exercise() {
    let temp = tempfile::Builder::new()
        .prefix("restore workspace ")
        .tempdir()
        .unwrap();
    let root = temp.path().canonicalize().unwrap();
    for name in ["git", "mise", "dotnet"] {
        symlink(env::current_exe().unwrap(), root.join(name)).unwrap();
    }
    let run = |phase: &str| {
        provider(&root)
            .arg(phase)
            .arg(&root)
            .arg(&root)
            .args(["HEAD", "refs/heads/dev"])
            .output()
            .unwrap()
    };
    let absent = run("check");
    assert_eq!(absent.status.code(), Some(78));
    assert!(absent.stdout.is_empty());

    let data = archive();
    let pin = format!(
        "[tools.\"{TOOL}\"]\nchecksum = \"sha256:{:x}\"\n",
        Sha256::digest(&data)
    );
    fs::create_dir_all(root.join(PROFILE)).unwrap();
    fs::write(root.join("committed"), &pin).unwrap();
    let check = run("check");
    assert!(check.status.success(), "{check:?}");
    let facts: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(
        facts["pin_sha256"],
        format!("sha256:{:x}", Sha256::digest(b"a".repeat(40)))
    );
    assert_eq!(facts["donor_cache_pin"], "absent");
    assert_eq!(facts["donor_behind_base"], 0);
    assert!(facts["warning"]
        .as_str()
        .unwrap()
        .contains("has no Lean build cache"));

    let profile = root.join(PROFILE).join("mise.toml");
    fs::write(&profile, "changed").unwrap();
    rejected(
        run("prepare"),
        "restore profile differs from selected commit",
    );
    assert!(!root.join("installed").exists());
    fs::write(&profile, pin).unwrap();
    fs::write(root.join(ARCHIVE), b"bad digest").unwrap();
    rejected(
        run("prepare"),
        "installed archive differs from committed pin",
    );
    assert!(!root.join("tools").exists());
    fs::write(root.join(ARCHIVE), data).unwrap();

    let props = root.join("Directory.Build.props");
    let project = root.join("tools/p0");
    let lock = project.join("packages.lock.json");
    fs::write(&props, "invalid").unwrap();
    let failure = run("prepare");
    assert!(String::from_utf8_lossy(&failure.stderr).contains("invalid props"));
    rejected(failure, "locked restore failed (exit status: 17)");
    assert_eq!(fs::read(&lock).unwrap(), b"lock 0");
    let saved = fs::read_dir(&project)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    assert_eq!(
        fs::read(saved.join("packages.lock.json")).unwrap(),
        b"SDK changes"
    );
    fs::write(&props, "incomplete").unwrap();
    rejected(
        run("prepare"),
        "locked restore did not produce all project assets",
    );
    assert!(!root.join("tools/p51/obj/project.assets.json").exists());

    fs::write(&props, "valid").unwrap();
    let user = root.join("contributor.txt");
    fs::write(&user, "preserve this").unwrap();
    let restored = run("prepare");
    assert!(restored.status.success(), "{restored:?}");
    assert_eq!(restored.stderr, b"SDK output\n");
    let preparation: Value = serde_json::from_slice(&restored.stdout).unwrap();
    assert_eq!(preparation, json!({"dotnet_restore":"restored"}));
    for i in 0..PROJECTS {
        assert_eq!(
            fs::read_to_string(root.join(format!("tools/p{i}/obj/project.assets.json"))).unwrap(),
            format!("lock {i}")
        );
    }
    fs::write(&lock, "user lock").unwrap();
    rejected(
        run("prepare"),
        "contributor file differs from restore input packages.lock.json",
    );
    assert_eq!(fs::read(lock).unwrap(), b"user lock");
    assert_eq!(fs::read(user).unwrap(), b"preserve this");
    receipts(&root, facts, preparation);
    println!("Locked restore and receipts passed for {PROJECTS} synthetic projects");
}

fn receipts(root: &Path, facts: Value, preparation: Value) {
    let fresh = json!({"event":"worktree_init","validation":facts,"preparation":preparation,"base_revision":"HEAD"});
    let view = present(root, &fresh);
    assert!(view.status.success());
    assert_eq!(view.stderr, facts["warning"].as_str().unwrap().as_bytes());
    assert_eq!(
        serde_json::from_slice::<Value>(&view.stdout).unwrap(),
        json!({
            "event":"worktree_init","base_revision":"HEAD","halfbuilt_recovered":false,
            "pin_sha256":facts["pin_sha256"],"donor_cache_pin":"absent","donor_behind_base":0,"dotnet_restore":"restored"
        })
    );

    let claimed = json!({"event":"worktree_init","status":"claimed","branch":"lane/governance/selected",
        "path":root,"base_revision":"b".repeat(40),"previous_branch":"lane/governance/prior",
        "previous_head":"c".repeat(40),"reuse_reason":"stale","removed_worktrees":[],
        "candidate_refusals":[],"maintenance":{"status":"queued","service_installed":false}});
    let mut expected = claimed.clone();
    expected["dotnet_restore"] = json!("restored");
    for validation in [None, Some(json!({})), Some(facts)] {
        let mut receipt = claimed.clone();
        if let Some(value) = validation {
            receipt["validation"] = value;
        }
        receipt["preparation"] = preparation.clone();
        let view = present(root, &receipt);
        assert!(view.status.success() && view.stderr.is_empty(), "{view:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&view.stdout).unwrap(),
            expected
        );
    }
    rejected(present(root, &claimed), "missing preparation");
    let mut incomplete = claimed;
    incomplete["preparation"] = json!({});
    rejected(present(root, &incomplete), "missing claimed restore result");
}
