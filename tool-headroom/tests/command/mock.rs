//! Rust substitutes for Git and the historical cache installer. Only the
//! forms requested by src/git.rs and src/input.rs may read this snapshot.
use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process::exit,
};

fn main() {
    let root = env::var_os("SURVEY_ROOT").unwrap();
    let root = Path::new(&root);
    let snapshot = root.join("snapshots");
    let commits = snapshot.join("commits");
    let trees = snapshot.join("trees");
    let blobs = snapshot.join("blobs");
    // Each fixture runs its surveys serially. Discovery starts a fresh selection.
    let selected = snapshot.join("selected-tree");
    let cwd = env::current_dir().unwrap();
    let mut stdin = Vec::new();
    io::stdin().read_to_end(&mut stdin).unwrap();
    let mut args = env::args();
    let program = args.next().unwrap();
    let args: Vec<_> = args.collect();
    let a: Vec<_> = args.iter().map(String::as_str).collect();
    assert_eq!(env::var("GIT_NO_REPLACE_OBJECTS").as_deref(), Ok("1"));

    if Path::new(&program).ends_with("python3") {
        assert_eq!(cwd, root);
        assert!(stdin.is_empty());
        let script = root.join(".github/scripts/install-tools.py");
        let binding = fs::read_to_string(&script).unwrap();
        let (tree, digest) = binding.split_once('\n').unwrap();
        assert_eq!(tree, fs::read_to_string(&selected).unwrap());
        assert!(trees.join(tree).is_file());
        assert_eq!(a, [script.to_str().unwrap(), "--cache-revision", tree]);
        assert!(digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()));
        let cached = root.join(format!("build/tools-releases/{digest}.tar.gz"));
        assert!(!cached.exists());
        fs::copy(root.join("provided.tar.gz"), cached).unwrap();
        return;
    }

    assert!(Path::new(&program).ends_with("git"));
    assert_eq!(a[0], "--literal-pathspecs");
    if a[1..] == ["rev-parse", "--show-toplevel"] {
        assert!(cwd.starts_with(root) && stdin.is_empty());
        fs::write(&selected, []).unwrap();
        println!("{}", root.display());
        return;
    }
    assert_eq!(cwd, root);
    if a[1..] != ["cat-file", "--batch"] {
        assert!(stdin.is_empty());
    }
    let mut out = io::stdout().lock();
    match &a[1..] {
        [
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            object,
        ] => {
            let (name, kind) = object.split_once("^{").unwrap();
            assert!(matches!(kind, "tree}" | "commit}"));
            let rev = match name {
                "HEAD" | "origin/dev" => fs::read_to_string(snapshot.join(name)).unwrap(),
                "refs/heads/__no_such_ref__" | "refs/heads/unknown-test-revision" | "--output" => {
                    exit(1)
                }
                s if s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()) => s.to_string(),
                _ => panic!("unexpected revision {name}"),
            };
            let commit = commits.join(&rev);
            if kind == "commit}" {
                if trees.join(&rev).is_file() {
                    exit(1);
                }
                assert!(commit.is_file());
                writeln!(out, "{rev}").unwrap();
            } else {
                let tree = if trees.join(&rev).is_file() {
                    rev
                } else {
                    fs::read_to_string(commit).unwrap()
                };
                assert!(trees.join(&tree).is_file());
                fs::write(&selected, &tree).unwrap();
                writeln!(out, "{tree}").unwrap();
            }
        }
        ["ls-tree", flags, "--full-tree", tree, "--", path] => {
            assert_eq!(*flags, if *path == "tools" { "-rz" } else { "-z" });
            assert!(matches!(
                *path,
                "Meta/headroom-input.json"
                    | "Meta/headroom-input.json.gz"
                    | "Meta/headroom-input.rows.json"
                    | "Meta/tools-release.json"
                    | "LICENSE"
                    | "tools"
            ));
            assert_eq!(*tree, fs::read_to_string(&selected).unwrap());
            for row in fs::read_to_string(trees.join(tree)).unwrap().lines() {
                let (_, file) = row.split_once('\t').unwrap();
                if file == *path || (*path == "tools" && file.starts_with("tools/")) {
                    write!(out, "{row}\0").unwrap();
                }
            }
        }
        ["cat-file", "blob", oid] => {
            assert!(oid.len() == 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()));
            out.write_all(&fs::read(blobs.join(oid)).unwrap()).unwrap();
        }
        ["cat-file", "--batch"] => {
            let requests = String::from_utf8(stdin).unwrap();
            let tree = fs::read_to_string(&selected).unwrap();
            let mut expected = String::new();
            for row in fs::read_to_string(trees.join(tree)).unwrap().lines() {
                let (meta, path) = row.split_once('\t').unwrap();
                if path.starts_with("tools/")
                    && (path.ends_with(".cs") || path.ends_with(".sh"))
                    && !meta.starts_with("120000 ")
                {
                    expected.push_str(meta.split_whitespace().last().unwrap());
                    expected.push('\n');
                }
            }
            assert_eq!(requests, expected);
            for oid in requests.lines() {
                let bytes = fs::read(blobs.join(oid)).unwrap();
                writeln!(out, "{oid} blob {}", bytes.len()).unwrap();
                out.write_all(&bytes).unwrap();
                out.write_all(b"\n").unwrap();
            }
        }
        _ => panic!("unexpected git {a:?}"),
    }
}
