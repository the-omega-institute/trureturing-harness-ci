use super::*;
use crate::{git_projection, source_entry::scoped};
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    process::Command,
};

fn store(root: &Path, bytes: &[u8]) -> (Vec<u8>, PathBuf) {
    let hash: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let dir = root.join("build/tools-releases");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{hash}.tar.gz"));
    fs::write(&path, bytes).unwrap();
    (
        serde_json::to_vec(&serde_json::json!({"sha256":hash})).unwrap(),
        path,
    )
}

fn release(root: &Path, files: &[(&str, u32, &[u8])]) -> (Vec<u8>, PathBuf) {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for &(path, mode, body) in files {
        let mut h = tar::Header::new_ustar();
        h.set_size(body.len() as u64);
        h.set_mode(mode);
        h.set_cksum();
        tar.append_data(&mut h, path, body).unwrap();
    }
    store(root, &tar.into_inner().unwrap().finish().unwrap())
}

#[test]
#[ignore = "requires the standalone Git gateway mock"]
fn release_members_command_contract() {
    use crate::source_entry::read_changed_paths;
    use serde_json::{Value, json};
    use std::env;

    const CHILD: &str = "release-members-child";
    const BASE: &str = "1111111111111111111111111111111111111111";
    let runner = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap());
    let bin = runner.join("mock-gateway");
    assert!(bin.is_absolute() && bin.join("git").is_file());
    if env::args().next_back().as_deref() != Some(CHILD) {
        let dir = tempfile::tempdir_in(runner).unwrap();
        let out = Command::new(env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                std::thread::current().name().unwrap(),
                CHILD,
            ])
            .current_dir(dir.path())
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(
            out.status.success() && dir.path().join("done").is_file(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    assert_eq!(env::var_os("PATH").unwrap(), bin.as_os_str());

    fn replay<T>(root: &Path, steps: &[Value], call: impl FnOnce() -> Result<T>) -> Result<T> {
        let file = root.join("steps.json");
        fs::write(&file, serde_json::to_vec(steps).unwrap()).unwrap();
        let result = call();
        assert_eq!(
            fs::read_to_string(file).unwrap(),
            "[]",
            "unconsumed Git requests, error: {:?}",
            result.as_ref().err()
        );
        result
    }
    fn scope(spec: &str) -> [Value; 2] {
        [
            json!({"args":["ls-files","--stage","-z","--",spec]}),
            json!({"args":["ls-files","--others","--exclude-standard","-z","--",spec]}),
        ]
    }

    for path in [
        "tools/notes.txt",
        "tools/report-producer.py",
        "tools/lean-inspector/Inspector.lean",
    ] {
        let dir = tempfile::tempdir_in(env::current_dir().unwrap()).unwrap();
        let root = dir.path();
        let member = root.join(path);
        fs::create_dir_all(member.parent().unwrap()).unwrap();
        fs::create_dir(root.join("Meta")).unwrap();
        let install = |body: &[u8]| {
            let (pin, archive) = release(root, &[(path, 0o600, body)]);
            let pin = json!({"version":"v1.0.0","sha256":digest(&pin).unwrap()}).to_string();
            fs::write(root.join(PIN), &pin).unwrap();
            fs::write(&member, body).unwrap();
            (pin, archive)
        };
        let (old, _) = install(b"old");
        let (_, archive) = install(b"new");
        let oid = "2".repeat(40);
        let size = old.len();
        let history = [
            json!({"args":["ls-tree","-r","-l","-z",BASE],
                "stdout":format!("100644 blob {oid} {size}\t{PIN}\0").as_bytes()}),
            json!({"args":["cat-file","--batch"],"input":format!("{oid}\n").as_bytes(),
                "stdout":format!("{oid} blob {size}\n{old}\n").as_bytes()}),
        ];
        let revision = || {
            replay(root, &history, || {
                let mut old = git::release_entries(git::ReleaseRead::Gateway, root, root, BASE)?;
                old.expand_release(root, false, |_| true)?;
                Ok(old)
            })
            .unwrap()
        };
        let current = |spec: &str| {
            replay(root, &scope(spec), || {
                snapshot::selected(root, root, vec![spec.into()], |_| true)
            })
        };
        let previous = revision();
        assert_eq!(previous.files.len(), 1);
        assert_eq!(previous.files[path].bytes(), b"old");
        let trailing = format!("{path}/");
        for spec in [path, "tools", "tools/", ":(literal)tools/", &trailing] {
            let paths = previous.files.keys().cloned().collect();
            let selected = git_projection::select_members(paths, vec![spec.into()]).unwrap();
            let now = current(spec).unwrap();
            assert!(now.files.keys().eq(selected.iter()), "{spec}");
            if spec == trailing {
                assert!(selected.is_empty());
            } else {
                assert_eq!(selected, [path]);
                assert_eq!(now.files[path].bytes(), b"new");
                assert_eq!(now.inventory[path], None);
            }
        }

        // Only the pin changed in Git. Prepare and the manifest each read both releases.
        let mut compare = history.to_vec();
        compare.extend(scope("tools"));
        let mut steps = vec![
            json!({"args":["ls-files","--stage","-z"],
                "stdout":format!("100644 {oid} 0\t{PIN}\0").as_bytes()}),
            json!({"args":["ls-files","--others","--exclude-standard","-z"]}),
            json!({"args":["rev-parse","--verify",format!("{BASE}^{{commit}}")],"stdout":BASE.as_bytes()}),
            json!({"args":["rev-parse","HEAD"],"stdout":BASE.as_bytes()}),
            json!({"args":["diff","--cached","--quiet","--no-ext-diff","--no-textconv",BASE,"--"]}),
            json!({"args":["diff","--quiet","--no-ext-diff","--no-textconv",BASE,"--"],"code":1}),
            json!({"args":["diff","--name-status","-z","-M","-C","--find-copies-harder",BASE,"--"],
                "stdout":format!("M\0{PIN}\0").as_bytes()}),
            json!({"args":["ls-files","--others","--exclude-standard","-z"]}),
        ];
        steps.extend_from_slice(&compare);
        let prepared = replay(root, &steps, || {
            git::prepare_source(root, root, BASE, &snapshot::current(root, root)?)
        })
        .unwrap();
        assert_eq!(prepared.revision, BASE);
        assert!(prepared.retired.is_none());
        assert_eq!(prepared.changes.len(), 2);
        assert_eq!(prepared.changes[PIN], 1);
        assert_eq!(prepared.changes[path], 1);

        let manifest = root.join("build/tools-releases/changed-paths");
        let changed = |text: &str, base: Option<&git::Prepared>, commands: &[Value]| {
            fs::write(&manifest, text).unwrap();
            replay(root, commands, || {
                read_changed_paths(&manifest, base, |rev| {
                    Ok(compare_archive(root, root, rev)?.into_keys().collect())
                })
            })
        };
        let pin = format!("{PIN}\0");
        assert_eq!(changed(&pin, Some(&prepared), &compare).unwrap(), [path]);
        assert_eq!(
            changed(&pin, None, &[]).unwrap_err(),
            "a tools release change requires a base commit"
        );
        for text in [format!("{path}\0"), String::new()] {
            assert_eq!(
                changed(&text, Some(&prepared), &[]).unwrap_err(),
                "changed-path manifest differs from the protected-base delta"
            );
        }

        fs::write(&member, b"modified").unwrap();
        assert_eq!(
            current(path).err().unwrap(),
            format!("installed file differs from pinned tools release: {path}")
        );
        let bytes = fs::read(&archive).unwrap();
        fs::write(&archive, b"tampered after cache fill").unwrap();
        assert_eq!(
            current(path).err().unwrap(),
            format!("tools release digest mismatch: {}", archive.display())
        );
        assert_eq!(revision().files[path].bytes(), b"old");
        fs::write(&archive, bytes).unwrap();
        fs::write(&member, b"new").unwrap();
        assert_eq!(current(path).unwrap().files[path].bytes(), b"new");
        assert_eq!(changed(&pin, Some(&prepared), &compare).unwrap(), [path]);
    }
    fs::write("done", []).unwrap();
}

#[test]
fn every_hit_authenticates_the_local_archive_and_failed_reads_do_not_evict() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let cache = Cache::default();
    let read = |pin: &[u8]| read_cached(root, pin, &cache);
    let make = |byte| release(root, &[("tools/x", 0o644, &[byte])]);
    let (a, path) = make(1);
    let bytes = fs::read(&path).unwrap();
    let first = read(&a).unwrap();
    let (b, _) = make(2);
    let second = read(&b).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(read(&a).unwrap_err().starts_with("Could not find file"));
    fs::write(&path, b"wrong").unwrap();
    assert_eq!(
        read(&a).unwrap_err(),
        format!("tools release digest mismatch: {}", path.display())
    );
    fs::write(&path, bytes).unwrap();
    let (bad, _) = store(root, b"broken");
    assert!(read(&bad).is_err());
    assert!(Arc::ptr_eq(&first, &read(&a).unwrap()));
    read(&make(3).0).unwrap();
    read(&make(4).0).unwrap();
    assert!(Arc::ptr_eq(&second, &read(&b).unwrap()));
    assert!(!Arc::ptr_eq(&first, &read(&a).unwrap()));
    assert_eq!(cache.lock().unwrap().len(), 2);
}

#[test]
fn installation_compares_only_observed_content_and_never_substitutes_missing_members() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (pin, _) = release(
        root,
        &[
            ("tools/x", 0o700, b"expected"),
            ("tools/xx", 0o600, b"unused"),
        ],
    );
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join(PIN), &pin).unwrap();
    let files = load_pin(root, &pin).unwrap();
    let m = &files["tools/x"];
    assert!(m.matches(5, None, Some(&m.hash)));
    assert!(!m.matches(5, None, Some(&[0; 32])));
    assert!(!m.matches(4, Some(b"expected"), None));
    let paths = || files.keys().cloned().collect();
    assert_eq!(
        git_projection::select_members(paths(), vec![":(literal)tools/x".into()]).unwrap(),
        ["tools/x"]
    );
    assert_eq!(
        git_projection::select_members(paths(), vec!["tools/".into()]).unwrap(),
        ["tools/x", "tools/xx"]
    );
    git(root, &["init", "-q"]);
    let read = |body| snapshot::selected(root, root, vec![":(literal)tools/x".into()], body);
    let mismatch = "installed file differs from pinned tools release: tools/x";
    assert_eq!(read(|_| false).err().unwrap(), mismatch);
    fs::create_dir(root.join("tools")).unwrap();
    let path = root.join("tools/x");
    symlink("missing", &path).unwrap();
    assert_eq!(read(|_| true).err().unwrap(), mismatch);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(read(|_| true).err().unwrap(), mismatch);
    fs::remove_dir(&path).unwrap();
    fs::write(&path, b"different").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o651)).unwrap();
    assert!(read(|_| false).unwrap().files["tools/x"].body.is_none());
    assert_eq!(read(|_| true).err().unwrap(), mismatch);
    fs::write(&path, b"expected").unwrap();
    let s = read(|_| true).unwrap();
    assert_eq!(s.files.len(), 1);
    assert_eq!(s.files["tools/x"].mode, "100755");
    assert_eq!(s.inventory["tools/x"], None);
    git(root, &["add", "-f", "tools/x"]);
    assert_eq!(
        read(|_| true).err().unwrap(),
        "candidate contains both tracked tools and a tools release pin"
    );
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn changed_pin_reads_two_releases_and_manifest_rechecks_the_original_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q", "--object-format=sha1"]);
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join(".git/info/exclude"), b"/build/\n/tools/\n").unwrap();
    let (before, archive) = release(
        root,
        &[
            ("tools/z", 0o644, b"gone"),
            ("tools/m", 0o644, b"same"),
            ("tools/x", 0o644, b"old"),
            ("tools/u", 0o644, b"unchanged"),
        ],
    );
    fs::write(root.join(PIN), before).unwrap();
    git(root, &["add", "-f", PIN]);
    let tree = git(root, &["write-tree"]);
    let base = git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit-tree",
            &tree,
            "-m",
            "base",
        ],
    );
    git(root, &["update-ref", "HEAD", &base]);
    let projected =
        snapshot::projected_baseline(root, root, &base, None, |p| p == "tools/z").unwrap();
    assert_eq!(projected.files["tools/z"].bytes(), b"gone");
    assert!(projected.files[PIN].body.is_none());
    assert!(projected.files["tools/m"].body.is_none());
    assert!(projected.files["tools/m"].identity.is_none());
    assert_eq!(projected.inventory["tools/z"], None);
    assert!(projected.inventory.keys().eq(projected.files.keys()));
    let next = &[
        ("tools/a", 0o644, b"new".as_slice()),
        ("tools/m", 0o755, b"same"),
        ("tools/x", 0o644, b"new"),
        ("tools/u", 0o644, b"unchanged"),
    ];
    let (after, _) = release(root, next);
    fs::write(root.join(PIN), after).unwrap();
    fs::create_dir(root.join("tools")).unwrap();
    for &(name, mode, body) in next {
        fs::write(root.join(name), body).unwrap();
        fs::set_permissions(root.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }
    let compare = || compare_archive(root, root, &base);
    assert_eq!(
        compare().unwrap().into_iter().collect::<Vec<_>>(),
        [
            ("tools/m".into(), 1),
            ("tools/x".into(), 1),
            ("tools/z".into(), 2),
            ("tools/a".into(), 0)
        ]
    );
    let manifest = root.join(".git/paths");
    fs::write(&manifest, b"Meta/tools-release.json\0tools/ignored\0").unwrap();
    let args = [
        "check-current",
        "--scope-base",
        &base,
        "--changed-paths-from",
        manifest.to_str().unwrap(),
    ]
    .map(OsString::from);
    let options = scoped::parse(&args).unwrap();
    let success = options
        .read_repository(root, root)
        .unwrap_or_else(|o| panic!("{}", o.stderr));
    // RawChangeSet preserves the old union order, followed by additions.
    assert_eq!(success.paths, ["tools/m", "tools/x", "tools/z", "tools/a"]);
    let bytes = fs::read(&archive).unwrap();
    let error = options
        .read(root, root, |rev| {
            fs::write(&archive, b"corrupt").unwrap();
            Ok(compare_archive(root, root, rev)?.into_keys().collect())
        })
        .err()
        .unwrap();
    assert_eq!(error.exit, 2);
    assert!(error.stderr.contains("tools release digest mismatch"));
    fs::write(&archive, bytes).unwrap();
    assert!(options.read_repository(root, root).is_ok());
    assert_eq!(
        compare_archive(root, root, "HEAD").unwrap_err(),
        "a tools release change requires the full base commit SHA"
    );
}

// Replay both sides of the historical selector boundary. The test controls
// external responses, but prepare_delta must choose and recheck the inputs.
#[test]
#[ignore = "requires isolated Git and historical selector commands"]
fn historical_delta_command_contract() {
    use crate::source_entry::{changed, delta::MAP};
    use serde_json::{Value, json};
    use std::env;
    const CHILD: &str = "historical-delta-child";
    const BASE: &str = "aaaaaaaabbbbbbbbccccccccddddddddeeeeeeee";
    const SOURCE: &str =
        "tools/lean-inspector-interface/LeanInformationAuditInterface/Contract/Core.lean";
    const PROJECT: &str = "tools/Fixture.csproj";
    const PROJECT_HASH: &str = "17284cb74605517cbec8a8153505da71a685b28694b67b5ef80608cd79b1c0ea";
    const OTHER: &str = "tools/old.txt";
    const FRAGMENT: &str = "Meta/FILEMAP.fragment.toml";
    const POLICY: &str = "schema_version = 6\nfiles = [\n  { pattern = 'Meta/tools-release.json' },\n  { pattern = 'Reg.lean' },\n]\n";
    let runner = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap());
    let bin = runner.join("mock-gateway");
    if env::args().next_back().as_deref() != Some(CHILD) {
        let dir = tempfile::tempdir_in(runner).unwrap();
        let out = Command::new(env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                std::thread::current().name().unwrap(),
                CHILD,
            ])
            .env("PATH", &bin)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            out.status.success() && dir.path().join("done").is_file(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    assert_eq!(env::var_os("PATH").unwrap(), bin.as_os_str());
    let managed = env::current_dir().unwrap().join("managed");
    fs::create_dir(&managed).unwrap();
    fs::copy(
        bin.join("git"),
        managed.with_file_name("trureturing-admission"),
    )
    .unwrap();

    fn answer(args: &[&str], data: &str) -> Value {
        json!({"args":args,"stdout":data.as_bytes()})
    }
    fn lookup(rows: &[(&str, &str)], read: impl Fn(&str) -> bool) -> [Value; 2] {
        let mut tree = String::new();
        let mut input = String::new();
        let mut output = String::new();
        for (i, &(name, body)) in rows.iter().enumerate() {
            let oid = format!("{:040x}", i + 1);
            tree.push_str(&format!("100644 blob {oid} {}\t{name}\0", body.len()));
            if read(name) {
                input.push_str(&format!("{oid}\n"));
                output.push_str(&format!("{oid} blob {}\n{body}\n", body.len()));
            }
        }
        [
            answer(&["ls-tree", "-r", "-l", "-z", BASE], &tree),
            json!({"args":["cat-file","--batch"],"input":input.as_bytes(),"stdout":output.as_bytes()}),
        ]
    }
    fn inventory(scope: &[&str], tracked: &str) -> [Value; 2] {
        [
            answer(
                &[&["ls-files", "--stage", "-z", "--"][..], scope].concat(),
                tracked,
            ),
            answer(
                &[
                    &["ls-files", "--others", "--exclude-standard", "-z", "--"][..],
                    scope,
                ]
                .concat(),
                "",
            ),
        ]
    }

    for case in [
        "retirement",
        "generated workspace",
        "empty tools directory",
        "corrupt archive",
        "unsupported history",
        "indexed absent pin",
        "concurrent change",
        "live tools",
        "indexed absent tool",
        "ignored legacy marker",
        "tools file obstruction",
        "ignored tools directory link",
        "ignored nested link",
        "late indexed absent tool",
        "late legacy marker",
        "pin and registration",
        "pin and other registration",
        "pin and edited policy",
        "pin registration and third path",
        "pin and late FILEMAP edit",
        "unavailable Reg body",
    ] {
        let root = &env::current_dir().unwrap().join(case);
        fs::create_dir_all(root.join("Meta")).unwrap();
        let (pin, archive) = release(
            root,
            &[
                (SOURCE, 0o644, b"import Lean\n"),
                (PROJECT, 0o644, b"<Project />\n"),
                (OTHER, 0o644, b"old body\n"),
            ],
        );
        let hash = digest(&pin).unwrap();
        let payload = fs::read(&archive).unwrap();
        if case == "corrupt archive" {
            load_pin(root, &pin).unwrap();
            fs::write(&archive, "damaged").unwrap();
        } else {
            fs::remove_file(&archive).unwrap();
        }
        let mut rows = vec![
            (FRAGMENT, "original Git fragment\n"),
            (
                "Meta/engineering-projects.json",
                r#"{"version":1,"projects":[{"path":"tools/Fixture.csproj"}]}"#,
            ),
            (PIN, std::str::from_utf8(&pin).unwrap()),
            (
                "Reg.lean",
                "import LeanInformationAuditInterface.Contract.Core\n",
            ),
            (
                "Reg/lakefile.toml",
                "[[lean_lib]]\nname = \"Reg\"\nsrcDir = \"..\"\n",
            ),
        ];
        let mut current = Snapshot::default();
        let mut status = format!("D\0{PIN}\0");
        let mut count = 1;
        let with_policy = case.starts_with("pin ");
        if with_policy {
            rows.insert(1, (MAP, POLICY));
            let row = if case == "pin and other registration" {
                "Reg.lean"
            } else {
                PIN
            };
            let mut body = POLICY.replace(&format!("  {{ pattern = '{row}' }},\n"), "");
            if case == "pin and edited policy" {
                body.insert_str(0, "# additional change\n");
            }
            fs::write(root.join(MAP), &body).unwrap();
            current.inventory.insert(MAP.into(), Some("100644".into()));
            current.files.insert(
                MAP.into(),
                snapshot::Entry {
                    mode: "100644",
                    body: Some(body.as_bytes().into()),
                    identity: None,
                },
            );
            status.push_str(&format!("M\0{MAP}\0"));
            count += 1;
        }
        if matches!(
            case,
            "concurrent change" | "pin registration and third path"
        ) {
            status.push_str("A\0extra.txt\0");
            count += 1;
        }
        let tools = root.join("tools");
        let obstruction = matches!(
            case,
            "indexed absent pin"
                | "indexed absent tool"
                | "live tools"
                | "ignored legacy marker"
                | "tools file obstruction"
                | "ignored tools directory link"
                | "ignored nested link"
        );
        match case {
            "tools file obstruction" => fs::write(&tools, "blocked").unwrap(),
            "ignored tools directory link" => symlink(root.join("Meta"), &tools).unwrap(),
            "indexed absent pin" | "indexed absent tool" => {
                let key = if case == "indexed absent pin" {
                    PIN
                } else {
                    OTHER
                };
                current.inventory.insert(key.into(), Some("100644".into()));
            }
            "empty tools directory"
            | "generated workspace"
            | "live tools"
            | "ignored legacy marker"
            | "ignored nested link" => {
                fs::create_dir(&tools).unwrap();
                match case {
                    "generated workspace" => {
                        fs::write(tools.join("generated"), "generated\n").unwrap()
                    }
                    "ignored legacy marker" => {
                        fs::write(tools.join(".release-sha256"), &hash).unwrap()
                    }
                    "ignored nested link" => symlink("missing", tools.join("link")).unwrap(),
                    "live tools" => {
                        fs::write(root.join(OTHER), "live").unwrap();
                        current.files.insert(
                            OTHER.into(),
                            snapshot::Entry {
                                body: Some(b"live".as_slice().into()),
                                mode: "100644",
                                identity: None,
                            },
                        );
                    }
                    _ => (),
                }
            }
            _ => (),
        }
        let prepare = || {
            let mut commands = vec![
                answer(
                    &["rev-parse", "--verify", &format!("{BASE}^{{commit}}")],
                    BASE,
                ),
                answer(&["rev-parse", "HEAD"], BASE),
                json!({"args":["diff","--cached","--quiet","--no-ext-diff","--no-textconv",BASE,"--"],"code":1}),
                answer(
                    &[
                        "diff",
                        "--name-status",
                        "-z",
                        "-M",
                        "-C",
                        "--find-copies-harder",
                        BASE,
                        "--",
                    ],
                    &status,
                ),
                answer(&["ls-files", "--others", "--exclude-standard", "-z"], ""),
            ];
            commands.extend(lookup(&rows, |name| {
                name == PIN || (count == 2 && with_policy && name == MAP)
            }));
            commands
        };
        let run = |steps: Vec<Value>| {
            let path = root.join("steps.json");
            fs::write(&path, serde_json::to_vec(&steps).unwrap()).unwrap();
            let result = git::prepare_delta(root, &managed, BASE, &current);
            if fs::read(&path).unwrap() != b"[]" {
                panic!("{case} left unconsumed commands, error {:?}", result.err());
            }
            result
        };
        let pin_only = || lookup(&rows, |p| p == PIN);
        let mut steps = prepare();
        let success = matches!(
            case,
            "retirement" | "empty tools directory" | "generated workspace" | "pin and registration"
        );
        if case != "corrupt archive" {
            let mut request = json!({"digest":hash,"change_count":count,"pin_deleted":true,"candidate_has_release_paths":obstruction});
            if matches!(case, "pin and registration" | "pin and late FILEMAP edit") {
                request["registration_removed"] = json!(true);
            }
            let selected = success
                || matches!(
                    case,
                    "late indexed absent tool"
                        | "late legacy marker"
                        | "pin and late FILEMAP edit"
                        | "unavailable Reg body"
                );
            let mut response = Value::Null;
            if selected {
                response = json!({"paths":[SOURCE,PROJECT,OTHER],"projects":{(PROJECT):PROJECT_HASH},"sources":{}});
                if case != "unavailable Reg body" {
                    response["sources"][SOURCE] = json!("import Lean\n");
                }
            }
            let mut command = json!({"args":["protected-delta-inputs"], "input":serde_json::to_vec(&request).unwrap(),"stdout":serde_json::to_vec(&response).unwrap()});
            if case == "late legacy marker" {
                command["after"] = json!("stamp");
            }
            if case == "pin and late FILEMAP edit" {
                command["after"] = json!("policy");
                command["original"] = json!(POLICY.as_bytes());
            }
            steps.push(command);
            if selected {
                steps.extend(lookup(&rows, |_| true));
                if !matches!(case, "late legacy marker" | "unavailable Reg body") {
                    let mut scope = vec!["tools", PIN];
                    if with_policy {
                        scope.push(MAP);
                    }
                    let tracked = match case {
                        "late indexed absent tool" => format!("100644 {BASE} 0\t{OTHER}\0"),
                        _ if with_policy => format!("100644 {BASE} 0\t{MAP}\0"),
                        _ => String::new(),
                    };
                    steps.extend(inventory(&scope, &tracked));
                }
            }
        }
        // Either an independent Inspector digest read, or the archive fallback.
        steps.extend(pin_only());
        let result = run(steps);
        if !success {
            let error = result.err().unwrap_or_else(|| panic!("accepted {case}"));
            if case == "corrupt archive" {
                assert_eq!(
                    error,
                    format!("tools release digest mismatch: {}", archive.display())
                );
            } else {
                assert!(error.contains(archive.to_str().unwrap()), "{case}: {error}");
            }
            continue;
        }
        let (projected, baseline) = result.unwrap();
        let baseline = baseline.unwrap();
        assert_eq!(projected.retired_archive.as_deref(), Some(hash.as_str()));
        assert_eq!(baseline.projects[PROJECT], PROJECT_HASH);
        let snapshot = baseline.snapshot;
        assert_eq!(snapshot.text(SOURCE).unwrap(), "import Lean\n");
        assert_eq!(snapshot.text(FRAGMENT).unwrap(), "original Git fragment\n");
        assert!(snapshot.files[OTHER].body.is_none());
        for path in [PIN, SOURCE, PROJECT, OTHER] {
            assert_eq!(projected.changes[path], 2);
        }
        if with_policy {
            assert_eq!(snapshot.text(MAP).unwrap(), POLICY);
            assert_eq!(projected.changes[MAP], 1);
        } else {
            let manifest = root.join("changed");
            let read = || {
                changed::read_changed_paths(&manifest, Some(&projected), |_| {
                    panic!("unexpected archive access")
                })
            };
            fs::write(&manifest, format!("{PIN}\0")).unwrap();
            assert_eq!(read().unwrap(), [SOURCE, PROJECT, OTHER]);
            for data in [format!("{PIN}\0extra.txt\0"), String::new()] {
                fs::write(&manifest, data).unwrap();
                assert_eq!(
                    read().unwrap_err(),
                    "changed-path manifest differs from the protected-base delta"
                );
            }
        }
        fs::write(&archive, &payload).unwrap();
        let mut steps = prepare();
        steps.extend(pin_only());
        steps.extend(inventory(&["tools"], ""));
        steps.extend(pin_only());
        let (historical, real) = run(steps).unwrap();
        assert!(real.is_none());
        assert_eq!(historical.retired_archive, projected.retired_archive);
        assert!(historical.changes.iter().eq(projected.changes.iter()));
        let path = root.join("steps.json");
        fs::write(&path, serde_json::to_vec(&lookup(&rows, |_| true)).unwrap()).unwrap();
        let full = snapshot::baseline(root, &managed, BASE, None).unwrap();
        assert!(full.files.keys().eq(snapshot.files.keys()));
        assert_eq!(fs::read(path).unwrap(), b"[]");
    }
    fs::write("done", b"").unwrap();
}

#[test]
#[ignore = "requires the installed Scribe command and isolated Git"]
fn installed_scribe_plans() {
    use serde_json::{Value, json};
    use std::env;
    const BASE: &str = "1111111111111111111111111111111111111111";
    let runner = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap());
    let dotnet = PathBuf::from(env::var_os("TEST_DOTNET").unwrap());
    assert!(dotnet.is_absolute() && dotnet.is_file());
    let cli = runner.join("installed/managed/StrataLint.Scribe.dll");
    let bin = runner.join("mock-gateway");
    for (member, targets, programs) in [
        ("tools/notes.txt", json!([]), json!([])),
        ("tools/report-producer.py", json!(["D5.Probe"]), json!([])),
        (
            "tools/lean-inspector/Inspector.lean",
            json!(["D5.Probe"]),
            json!(["Inspector"]),
        ),
    ] {
        let dir = tempfile::tempdir_in(&runner).unwrap();
        let root = dir.path();
        fs::create_dir(root.join("Blueprint")).unwrap();
        let mut tracked = String::new();
        let oid = "2".repeat(40);
        let (before, _) = release(root, &[(member, 0o600, b"old")]);
        let (after, _) = release(root, &[(member, 0o600, b"new")]);
        let version =
            |pin: &[u8]| json!({"version":"v1.0.0","sha256":digest(pin).unwrap()}).to_string();
        let old = version(&before);
        let new = version(&after);
        for (path, body) in [
            ("global.json", "{}"),
            (
                "Meta/ReportProducers/scribe-content.json",
                r#"{"schema":"report-producer-scope-v2","registration":"lean-report-inputs.json","scope":"scribe-content","projects":[]}"#,
            ),
            (
                "lean-report-inputs.json",
                r#"{
                "inspector_sources":{"include":[{"pattern":"tools/lean-inspector/**/*.lean","optional":true}],"exclude":[]},
                "producer_scopes":{
                  "lean-report":{"include":[{"pattern":"Meta/tools-release.json","optional":false},{"pattern":"tools/report-producer.py","optional":true}],"exclude":[]},
                  "scribe-content":{"include":[],"exclude":[]}}}"#,
            ),
            (
                "Meta/engineering-projects.json",
                r#"{"version":1,"rule_build_inputs":[],"projects":[],"historical_projects":[]}"#,
            ),
            (
                "Golden/Projection/statement-projection-pilot-v1.json",
                r#"{"schema":"statement-projection-pilot-fixture-v1","declarations":[{"name":"D5.Probe.theorem","source_path":"D5/Probe.lean","kind":"theorem","type":"statement-v1(uparams=[],type=es(l0))"}]}"#,
            ),
            (
                "Golden/Projection/statement-projection-expansion-v1.json",
                r#"{"schema":"statement-projection-expansion-fixture-v1","declarations":[]}"#,
            ),
            (PIN, &new),
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, body).unwrap();
            tracked.push_str(&format!("100644 {oid} 0\t{path}\0"));
        }
        fs::create_dir_all(root.join(member).parent().unwrap()).unwrap();
        fs::write(root.join(member), "new").unwrap();
        let plan = |pinned: bool| {
            let mut steps = Vec::new();
            let mut cmd = Command::new(&dotnet);
            cmd.current_dir(root).env("PATH", &bin).arg(&cli).args([
                "lean-inputs",
                "--affected",
                "--paths-from",
                "changed",
            ]);
            if pinned {
                cmd.args(["--base", BASE]);
                let size = old.len();
                steps.extend([
                    json!({"args":["ls-tree","-r","-l","-z",BASE],"stdout":format!("100644 blob {oid} {size}\t{PIN}\0").as_bytes()}),
                    json!({"args":["cat-file","--batch"],"input":format!("{oid}\n").as_bytes(),"stdout":format!("{oid} blob {size}\n{old}\n").as_bytes()}),
                    json!({"args":["ls-files","--stage","-z","--","tools"]}),
                    json!({"args":["ls-files","--others","--exclude-standard","-z","--","tools"]}),
                ]);
            }
            steps.extend([
                json!({"args":["ls-files","--stage","-z"],"stdout":tracked.as_bytes()}),
                json!({"args":["ls-files","--others","--exclude-standard","-z"]}),
            ]);
            let file = root.join("steps.json");
            fs::write(&file, serde_json::to_vec(&steps).unwrap()).unwrap();
            fs::write(
                root.join("changed"),
                format!("{}\0", if pinned { PIN } else { member }),
            )
            .unwrap();
            let output = cmd.output().unwrap();
            assert!(
                output.status.success() && output.stderr.is_empty(),
                "{member} pin={pinned}: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(fs::read(&file).unwrap(), b"[]");
            output.stdout
        };
        let output = plan(true);
        assert_eq!(output, plan(false));
        let actual: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(actual["targets"], targets);
        assert_eq!(actual["programs"], programs);
    }
}
