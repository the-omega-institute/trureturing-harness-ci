use super::*;
use std::os::unix::process::ExitStatusExt;

fn tar(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (name, bytes) in entries {
        let mut header = tar::Header::new_ustar();
        header.set_mode(0o644);
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        tar.append_data(&mut header, name, *bytes).unwrap();
    }
    tar.into_inner().unwrap()
}

fn gzip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&tar(entries)).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn only_single_authenticated_inventories_are_read() {
    let path = "selftest-sources/a/inventory.json";
    let pins = BTreeMap::from([("a".into(), digest(b"inventory"))]);
    let entry = (path, b"inventory".as_slice());
    let mut bytes = gzip(&[("trureturing-admission", b"unused"), entry]);
    assert_eq!(inventories(&bytes[..], &pins).unwrap()["a"], entry.1);
    bytes.pop();
    assert!(inventories(&bytes[..], &pins).is_err());
    for (archive, error) in [
        (gzip(&[]), "missing inventory"),
        (gzip(&[entry, entry]), "single regular inventory"),
        (gzip(&[(path, b"other")]), "SHA-256 mismatch"),
    ] {
        assert!(
            inventories(&archive[..], &pins)
                .unwrap_err()
                .to_string()
                .contains(error)
        );
    }
}

#[test]
fn source_pack_pins_are_bound_to_the_distributed_bytes() {
    for (path, pin) in PACKS {
        let mut data = fs::read(path).unwrap();
        authenticate(path, pin, &data).unwrap();
        data[0] ^= 1;
        assert!(authenticate(path, pin, &data).is_err());
        assert!(authenticate(path, &pin[..63], &data).is_err());
    }
}

const PROJECT: &str = "tools/Example.csproj";
const CODE: &str = "tools/Example.cs";

fn inventory(rev: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "source":rev, "projects":[PROJECT],
        "policy":{(DETERMINISM):digest(b"rules")},
        "sources":{(CODE):{"sha256":digest(b"code")}}
    }))
    .unwrap()
}

fn members() -> [(&'static str, &'static [u8]); 4] {
    [
        (PROJECT, b"project"),
        (SOLUTION, b"solution"),
        (CODE, b"code"),
        (DETERMINISM, b"rules"),
    ]
}

fn catalog() -> String {
    format!(
        r#"{{"tools/Architecture/BannedSymbols.Determinism.txt": "{}", "tools/Example.cs": "{}", "tools/Example.csproj": "{}", "tools/StrataLint.sln": "{}"}}"#,
        digest(b"rules"),
        digest(b"code"),
        digest(b"project"),
        digest(b"solution")
    )
}

fn pin() -> Catalog {
    Catalog {
        entries: 4,
        sha256: digest(catalog().as_bytes()),
    }
}

#[test]
fn missing_duplicate_unknown_and_modified_members_fail_closed() {
    let data = serde_json::from_slice(&inventory("a")).unwrap();
    let check = |items: &[(&str, &[u8])]| {
        add_catalog("a", &data, &pin(), &tar(items), &mut Files::new())
            .unwrap_err()
            .to_string()
    };
    let mut items = members();
    assert!(check(&items[..3]).contains("missing architecture member"));
    items[0] = items[1];
    assert!(check(&items).contains("unexpected architecture member"));
    items[0] = ("tools/other", b"extra");
    assert!(check(&items).contains("unexpected architecture member"));
    for i in 0..4 {
        let mut items = members();
        items[i].1 = b"changed";
        let error = if i < 2 {
            "catalog mismatch"
        } else {
            "inventory mismatch"
        };
        assert!(check(&items).contains(error));
    }
}

#[test]
fn count_digest_and_existing_payload_must_all_agree() {
    let data = serde_json::from_slice(&inventory("a")).unwrap();
    let bytes = tar(&members());
    let mut wrong_count = pin();
    wrong_count.entries -= 1;
    assert!(add_catalog("a", &data, &wrong_count, &bytes, &mut Files::new()).is_err());
    assert!(!policy::accept_catalog(
        0,
        0,
        pin().sha256.as_bytes(),
        pin().sha256.as_bytes()
    ));
    let key = format!("architecture-sources/{}", digest(b"project"));
    let mut files = Files::from([(key.clone(), b"other".to_vec())]);
    assert!(
        add_catalog("a", &data, &pin(), &bytes, &mut files)
            .unwrap_err()
            .to_string()
            .contains("conflicting payload")
    );
    assert_eq!(files[&key], b"other");
}

fn response(status: i32, stdout: Vec<u8>, stderr: &[u8]) -> io::Result<Output> {
    Ok(Output {
        status: std::process::ExitStatus::from_raw(status << 8),
        stdout,
        stderr: stderr.into(),
    })
}

fn assemble(output: &Path, failure: Option<usize>) -> Result<()> {
    let sources = Files::from([("a".into(), inventory("a")), ("b".into(), inventory("b"))]);
    let catalogs = BTreeMap::from([("a".into(), pin()), ("b".into(), pin())]);
    let mut calls = 0;
    let result = build(
        sources,
        &catalogs,
        &[b"base".to_vec(), b"extra".to_vec()],
        output,
        |cmd, input| {
            calls += 1;
            assert_eq!(cmd.get_program(), "git");
            let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
            let mut stdout = Vec::new();
            match calls {
                1 => {
                    assert_eq!(
                        args,
                        [
                            "init",
                            "--bare",
                            "--quiet",
                            "--template=",
                            "--object-format=sha1"
                        ]
                    );
                    assert!(input.is_empty());
                }
                2 | 3 => {
                    assert_eq!(args, ["index-pack", "--stdin"]);
                    assert_eq!(
                        input,
                        if calls == 2 {
                            b"base".as_slice()
                        } else {
                            b"extra"
                        }
                    );
                }
                4 | 5 => {
                    let tree = if calls == 4 { "a:tools" } else { "b:tools" };
                    assert_eq!(
                        args,
                        [
                            "archive",
                            "--worktree-attributes",
                            "--prefix=tools/",
                            tree,
                            "--",
                            ":(glob)**/*.cs",
                            ":(glob)**/*.csproj",
                            "StrataLint.sln",
                            "Architecture/BannedSymbols.Determinism.txt"
                        ]
                    );
                    assert!(input.is_empty());
                    stdout = tar(&members());
                }
                _ => panic!("unexpected Git invocation"),
            }
            if failure == Some(calls) {
                response(31, stdout, b"object unavailable")
            } else {
                response(0, stdout, b"")
            }
        },
    );
    assert_eq!(calls, failure.unwrap_or(5));
    result
}

#[test]
fn failed_git_preserves_previous_package_until_successful_retry() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("package.tar.gz");
    fs::write(&output, b"previous").unwrap();
    for call in 1..=5 {
        let error = assemble(&output, Some(call)).unwrap_err().to_string();
        assert!(error.contains("31") && error.contains("object unavailable"));
        assert_eq!(fs::read(&output).unwrap(), b"previous");
    }
    assemble(&output, None).unwrap();
    let bytes = fs::read(&output).unwrap();
    assemble(&output, None).unwrap();
    assert_eq!(fs::read(&output).unwrap(), bytes);
    let mut contents = Files::new();
    let mut archive = tar::Archive::new(GzDecoder::new(&bytes[..]));
    for member in archive.entries().unwrap() {
        let mut file = member.unwrap();
        let name = file.path().unwrap().to_str().unwrap().to_string();
        assert_eq!(file.header().mode().unwrap(), 0o644);
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        assert!(contents.insert(name, data).is_none());
    }
    for rev in ["a", "b"] {
        assert_eq!(
            contents[&format!("selftest-sources/{rev}/inventory.json")],
            inventory(rev)
        );
        assert_eq!(
            contents[&format!("selftest-sources/{rev}/architecture.json")],
            catalog().as_bytes()
        );
    }
    for (_, data) in members() {
        assert_eq!(
            contents[&format!("architecture-sources/{}", digest(data))],
            data
        );
    }
    for name in ["LICENSE", "NOTICE"] {
        assert!(contents.contains_key(&format!("licenses/architecture-inputs/{name}")));
    }
    assert_eq!(contents.len(), 10);
}

#[test]
fn git_diagnostics_and_process_failures_cannot_silently_pass() {
    let args = ["archive"];
    let root = Path::new(".");
    let warning = git(root, &args, &[], &mut |_, _| {
        response(0, vec![], b"invalid object")
    });
    assert!(warning.unwrap_err().to_string().contains("invalid object"));
    let timeout = git(root, &args, &[], &mut |_, _| {
        Err(io::ErrorKind::TimedOut.into())
    });
    assert!(timeout.unwrap_err().to_string().contains("timed out"));
}

#[test]
fn wrong_revision_and_output_failure_do_not_publish() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("output");
    for source in ["a", "b"] {
        let files = Files::from([(source.to_owned(), inventory("b"))]);
        let pins = BTreeMap::from([("a".into(), pin())]);
        let error = build(files, &pins, &[], &dest, |cmd, _| {
            assert_eq!(cmd.get_args().next().unwrap(), "init");
            response(0, vec![], b"")
        })
        .unwrap_err();
        assert!(error.to_string().contains("revision"));
        assert!(!dest.exists());
    }
    fs::create_dir(&dest).unwrap();
    assert!(assemble(&dest, None).is_err());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    assert!(dest.is_dir());
}
