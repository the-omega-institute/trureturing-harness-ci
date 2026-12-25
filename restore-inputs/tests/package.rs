use super::*;

const FOLDER: &str =
    r#"Project("{2150e333-8fdc-42a3-9474-1a3956d46de8}") = "Tests", "Tests", "{A}""#;

fn row(path: &str) -> String {
    format!(r#"Project("{{AB-01}}") = "Test", "{path}", "{{F}}""#)
}

#[test]
fn solution_selects_pairs_and_only_inherited_build_files() {
    let listing = listing(&[
        "LICENSE",
        SOLUTION,
        "tools/tests/A/A.csproj",
        "tools/tests/A/packages.lock.json",
        "tools/Directory.Build.targets",
        "tools/tests/Directory.Packages.props",
        "tools/tests/A/Directory.Build.props",
        "tools/tests/B/Directory.Build.props",
        "tools/tests/B/B.csproj",
        "tools/tests/B/packages.lock.json",
        "tools/scripts/run",
    ]);
    let tree = parse_tree(&listing).unwrap();
    let sln = format!(
        "\u{feff}{FOLDER}\r\n{}\r\nEndProject\r\n",
        row(r"tests\A\A.csproj")
    );
    let (count, selected) = select(&tree, &sln).unwrap();
    assert_eq!(count, 1);
    assert_eq!(
        selected.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "tools/Directory.Build.targets",
            "tools/LICENSE",
            SOLUTION,
            "tools/tests/A/A.csproj",
            "tools/tests/A/Directory.Build.props",
            "tools/tests/A/packages.lock.json",
            "tools/tests/Directory.Packages.props",
        ]
    );
    assert!(!policy::complete(count, selected.len()));
    assert!(!policy::complete(51, 107));
    assert!(!policy::complete(52, 106));
}

#[test]
fn reject_missing_material_duplicates_and_unsafe_solution_paths() {
    let paths = [
        "LICENSE",
        SOLUTION,
        "tools/A/A.csproj",
        "tools/A/packages.lock.json",
    ];
    let valid = row("A/A.csproj");
    for missing in paths {
        let entries = listing(
            &paths
                .into_iter()
                .filter(|&p| p != missing)
                .collect::<Vec<_>>(),
        );
        assert!(
            select(&parse_tree(&entries).unwrap(), &valid).is_err(),
            "{missing}"
        );
    }
    let entries = listing(&paths);
    let tree = parse_tree(&entries).unwrap();
    for path in [
        "/A.csproj",
        "../A.csproj",
        "a/./A.csproj",
        "a//A.csproj",
        "a/\0A.csproj",
        "A.cs",
        ".csproj",
        r"C:\A.csproj",
    ] {
        let error = select(&tree, &row(path)).unwrap_err().to_string();
        assert!(error.contains("unsupported"), "{path}: {error}");
    }
    let duplicate = format!("{valid}\n{}", row(r"A\A.csproj"));
    assert!(
        select(&tree, &duplicate)
            .unwrap_err()
            .to_string()
            .contains("duplicate")
    );
    assert!(select(&tree, "Project(broken").is_err());
    assert!(select(&tree, FOLDER).is_err());
}

fn listing(paths: &[&str]) -> String {
    paths
        .iter()
        .enumerate()
        .map(|(i, p)| format!("100644 blob {i:040x}\t{p}\0"))
        .collect()
}

#[test]
fn reject_links_non_blobs_reserved_names_and_corrupt_git_output() {
    let regular = listing(&["LICENSE"]);
    for bad in ["120000 blob", "100600 blob", "160000 commit", "100644 tree"] {
        assert!(parse_tree(&regular.replace("100644 blob", bad)).is_err());
    }
    assert!(parse_tree(&listing(&["tools/LICENSE"])).is_err());
    assert!(parse_tree(&listing(&["LICENSE", "LICENSE"])).is_err());
    assert!(parse_tree(regular.trim_end_matches('\0')).is_err());
    for bytes in [
        "wrong blob 1\nx\n",
        "abc tree 1\nx\n",
        "abc blob 2\nx\n",
        "abc blob 1\nx",
        "abc blob x\n",
        "abc missing\n",
    ] {
        assert!(blob(&mut bytes.as_bytes(), "abc").is_err(), "{bytes:?}");
    }
    let mut bytes = b"abc blob 3\nx\0\n\nnext".as_slice();
    assert_eq!(blob(&mut bytes, "abc").unwrap(), b"x\0\n");
    assert_eq!(bytes, b"next");
}

#[test]
fn bad_pack_never_reaches_git_or_replaces_output() {
    let root = tempfile::tempdir().unwrap();
    let pack = root.path().join("input");
    let output = root.path().join(ASSET);
    fs::write(&output, b"preserve").unwrap();
    let reject = || {
        package(&pack, root.path(), PACK_SHA256, |_, _| {
            panic!("unexpected Git")
        })
    };
    assert!(reject().is_err());
    fs::create_dir(&pack).unwrap();
    assert!(reject().unwrap_err().to_string().contains("regular"));
    fs::remove_dir(&pack).unwrap();
    fs::write(&pack, b"PACK").unwrap();
    assert!(reject().unwrap_err().to_string().contains("SHA-256"));
    assert_eq!(fs::read(output).unwrap(), b"preserve");
}

#[test]
fn mock_git_recovery_and_exact_ordered_archive() {
    use flate2::read::GzDecoder;
    use std::{io::Read, os::unix::process::ExitStatusExt, process::ExitStatus};

    let root = tempfile::tempdir().unwrap();
    let pack = root.path().join("source");
    let target = root.path().join(ASSET);
    fs::write(&pack, b"PACK").unwrap();
    fs::write(&target, b"previous").unwrap();

    // Generate the expected set independently of the production parser.
    let mut files = BTreeMap::from([
        (LICENSE.to_owned(), b"license".to_vec()),
        (
            "tools/tests/Directory.Build.props".into(),
            b"props".to_vec(),
        ),
    ]);
    let mut solution = String::from(FOLDER);
    for n in (0..52).rev() {
        let name = if n == 0 {
            "Long".repeat(24)
        } else {
            format!("P{n}")
        };
        let path = format!("tests/{name}/Test.csproj");
        solution.push_str(&format!("\n{}", row(&path)));
        files.insert(format!("tools/{path}"), vec![n, 0, b'\n']);
        files.insert(
            format!("tools/tests/{name}/packages.lock.json"),
            vec![n, 255],
        );
    }
    files.insert(SOLUTION.into(), solution.as_bytes().to_vec());
    assert_eq!(files.len(), 107);

    let mut listing = String::new();
    let mut ids = Vec::new();
    let mut batch = Vec::new();
    let mut sln_oid = String::new();
    for (i, (name, data)) in files.iter().enumerate() {
        let oid = format!("{i:040x}");
        if name == SOLUTION {
            sln_oid = oid.clone();
        }
        let path = if name == LICENSE { "LICENSE" } else { name };
        let mode = if name == SOLUTION { "100755" } else { "100644" };
        listing.push_str(&format!("{mode} blob {oid}\t{path}\0"));
        writeln!(ids, "{oid}").unwrap();
        writeln!(batch, "{oid} blob {}", data.len()).unwrap();
        batch.extend_from_slice(data);
        batch.push(b'\n');
    }
    listing.push_str(&format!(
        "100755 blob {:040x}\ttools/unselected\nfile\0",
        999
    ));
    let commands = [
        vec![
            "init",
            "--quiet",
            "--bare",
            "--template=",
            "--object-format=sha1",
        ],
        vec!["index-pack", "--stdin"],
        vec![
            "ls-tree",
            "-rz",
            "9f4354443e8c3688fbbcc0266b1744ca8f4c9030",
            "--",
            "LICENSE",
            "tools",
        ],
        vec!["cat-file", "blob", &sln_oid],
        vec!["cat-file", "--batch"],
    ];
    let build = |fail: Option<usize>, response: &[u8]| {
        let mut calls = 0;
        let result = package(&pack, root.path(), &digest(b"PACK"), |cmd, input| {
            let index = calls;
            calls += 1;
            assert_eq!(cmd.get_program(), "git");
            assert!(cmd.get_current_dir().unwrap().is_dir());
            let args: Vec<_> = cmd.get_args().collect();
            assert_eq!(args[..2], ["--no-replace-objects", "--git-dir=."]);
            assert_eq!(args[2..], commands[index]);
            assert_eq!(
                input,
                match index {
                    1 => b"PACK".as_slice(),
                    4 => ids.as_slice(),
                    _ => &[],
                }
            );
            let failed = fail == Some(index);
            Ok(Output {
                status: ExitStatus::from_raw(if failed { 7 << 8 } else { 0 }),
                stderr: if failed { b"fault".to_vec() } else { vec![] },
                stdout: match index {
                    2 => listing.as_bytes().to_vec(),
                    3 => solution.as_bytes().to_vec(),
                    4 => response.to_vec(),
                    _ => vec![],
                },
            })
        });
        assert_eq!(calls, fail.map_or(commands.len(), |i| i + 1));
        result
    };
    for i in 0..commands.len() {
        let message = build(Some(i), &batch).unwrap_err().to_string();
        assert!(
            message.contains("7") && message.contains("fault"),
            "{message}"
        );
        assert_eq!(fs::read(&target).unwrap(), b"previous");
    }
    assert!(build(None, &batch[..batch.len() - 1]).is_err());
    assert!(build(None, &[&batch[..], b"extra"].concat()).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"previous");

    let sha = build(None, &batch).unwrap();
    let data = fs::read(&target).unwrap();
    assert_eq!(sha, digest(&data));
    assert_eq!(build(None, &batch).unwrap(), sha);
    let mut tar = tar::Archive::new(GzDecoder::new(data.as_slice()));
    let mut entries = tar.entries().unwrap();
    for (path, bytes) in files {
        let mut entry = entries.next().unwrap().unwrap();
        assert_eq!(entry.path_bytes(), path.as_bytes());
        assert!(entry.header().entry_type().is_file());
        let mode = if path == SOLUTION { 0o755 } else { 0o644 };
        assert_eq!(entry.header().mode().unwrap(), mode);
        assert_eq!(entry.header().mtime().unwrap(), 0);
        let mut actual = Vec::new();
        entry.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, bytes, "{path}");
    }
    assert!(entries.next().is_none());
}
