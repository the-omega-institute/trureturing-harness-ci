//! Test the installed command against a literal, NUL-delimited Git listing.
use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, exit};

fn mock_git() {
    let args: Vec<_> = env::args().skip(1).collect();
    let directory = env::var("EXPECTED_DIRECTORY").unwrap();
    assert_eq!(
        args,
        [
            "--literal-pathspecs",
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--deduplicate",
            "-z",
            "--",
            &directory,
            &format!("Blueprint/{directory}"),
        ]
    );
    if Path::new("fail").exists() {
        eprintln!("index unreadable");
        exit(42);
    }
    io::stdout()
        .write_all(&fs::read("listing").unwrap())
        .unwrap();
}

fn main() {
    if Path::new(&env::args_os().next().unwrap())
        .file_name()
        .unwrap()
        == "git"
    {
        return mock_git();
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let installed = env::var_os("CAPACITY_UNDER_TEST");
    let source = installed
        .as_deref()
        .map(Path::new)
        .unwrap_or_else(|| Path::new(env!("CARGO_BIN_EXE_trureturing-formalization-capacity")));
    // The host working directory must never supply the installed limit.
    fs::write(root.join("directory-admission-limit"), "1\n").unwrap();
    let installation = tempfile::tempdir().unwrap();
    let limit = installation.path().join("directory-admission-limit");
    let binary = installation.path().join("trureturing-admission");
    fs::copy(source, &binary).unwrap();
    if installed.is_some() {
        fs::copy(source.with_file_name("directory-admission-limit"), &limit).unwrap();
    } else {
        fs::copy("directory-admission-limit", &limit).unwrap();
    }
    assert_eq!(fs::read(&limit).unwrap(), b"96\n");
    symlink(env::current_exe().unwrap(), root.join("git")).unwrap();
    let bucket = "D5/With spaces";
    let mirror = format!("Blueprint/{bucket}");
    for dir in [bucket, &mirror] {
        fs::create_dir_all(root.join(dir).join("Child")).unwrap();
    }
    let run = |args: &[&str], code: i32, out: &str, err: &str| {
        let result = Command::new(&binary)
            .current_dir(root)
            .env("PATH", root)
            .env("EXPECTED_DIRECTORY", args.first().unwrap_or(&""))
            .arg("formalization-capacity")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{args:?}: {result:?}");
        assert_eq!(result.stdout, out.as_bytes(), "{args:?}");
        assert_eq!(String::from_utf8(result.stderr).unwrap(), err, "{args:?}");
    };
    let invalid = |dir: &str, msg: &str| run(&[dir], 2, "", &format!("CAPACITY_INVALID {msg}\n"));
    let counts = |dir: &str, lean: usize, blueprint: usize, code| {
        run(
            &[dir],
            code,
            &format!("limit 96\n{dir} {lean}\nBlueprint/{dir} {blueprint}\n"),
            "",
        );
    };
    run(
        &[],
        2,
        "",
        "CAPACITY_INVALID usage: trureturing-admission formalization-capacity D5/DIRECTORY\n",
    );
    invalid(bucket, "use a D5 directory from the repository root");
    fs::write(root.join(".git"), "gitdir: mock").unwrap();
    invalid(
        "Blueprint/D5",
        "use a D5 directory from the repository root",
    );
    invalid("D5/../other", "expected a repository-relative D5 directory");
    symlink("Child", root.join(bucket).join("link")).unwrap();
    invalid(
        "D5/With spaces/link",
        "expected a directory at D5/With spaces/link",
    );
    let mut listing = String::new();
    let list = root.join("listing");
    fs::write(&list, "").unwrap();
    counts("D5/New", 0, 0, 0);
    for name in ["Child/nested.lean", "ignored.lean"] {
        fs::write(root.join(bucket).join(name), "").unwrap();
    }
    fs::write(root.join(&mirror).join("rendered.md"), "").unwrap();
    listing.push_str(&format!(
        "{bucket}/link\0{bucket}/Child/nested.lean\0{bucket}/deleted.lean\0{mirror}/rendered.md\0"
    ));
    fs::write(&list, &listing).unwrap();
    counts(bucket, 0, 0, 0);
    for (dir, ext) in [(bucket, "lean"), (&mirror, "scribe.cs")] {
        for n in 1..=97 {
            let file = format!("{dir}/Module{n}.{ext}");
            fs::write(root.join(&file), "").unwrap();
            listing.push_str(&file);
            listing.push('\0');
            if n >= 95 {
                fs::write(&list, &listing).unwrap();
                let (a, b) = if dir == bucket { (n, 0) } else { (95, n) };
                counts(bucket, a, b, if n == 95 { 0 } else { 1 });
            }
        }
        for n in 96..=97 {
            fs::remove_file(root.join(format!("{dir}/Module{n}.{ext}"))).unwrap();
        }
    }
    fs::write(root.join("fail"), "").unwrap();
    invalid(bucket, "git ls-files failed: index unreadable");
    fs::remove_file(root.join("fail")).unwrap();
    fs::remove_file(&limit).unwrap();
    invalid(bucket, &fs::read(&limit).unwrap_err().to_string());
    fs::write(&limit, "0").unwrap();
    invalid(bucket, "empty directory admission limit");
    fs::write(&limit, "bad").unwrap();
    invalid(bucket, "invalid digit found in string");
    fs::write(&limit, "95\n").unwrap();
    run(
        &[bucket],
        1,
        &format!("limit 95\n{bucket} 95\n{mirror} 95\n"),
        "",
    );
    fs::write(&limit, "96\n").unwrap();
    counts(bucket, 95, 95, 0);
}
