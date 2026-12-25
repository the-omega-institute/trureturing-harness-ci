use super::*;
use fixtures::{Fault, Git};
use index::{Access, Entry, File};
use std::{collections::BTreeMap, fs, path::PathBuf};

// Capture the actual fixture files once, at the add boundary. Later reads
// can see only the snapshot, including duplicate objects at distinct paths.
#[derive(Default)]
struct Snapshot {
    root: Option<PathBuf>,
    calls: Vec<String>,
    staged: BTreeMap<String, String>,
    objects: Vec<Vec<u8>>,
    fault: &'static str,
}

impl Snapshot {
    fn stage(&mut self, dir: &Path) {
        for child in fs::read_dir(dir).unwrap() {
            let path = child.unwrap().path();
            if path.is_dir() {
                self.stage(&path);
                continue;
            }
            let contents = fs::read(&path).unwrap();
            let ordinal = if let Some(i) = self.objects.iter().position(|o| o == &contents) {
                i
            } else {
                self.objects.push(contents);
                self.objects.len() - 1
            };
            let name = path.strip_prefix(self.root.as_ref().unwrap()).unwrap();
            self.staged
                .insert(name.to_str().unwrap().into(), format!("{ordinal:040x}"));
        }
    }
}

impl Git for Snapshot {
    fn setup(&mut self, root: &Path, argv: &[&str]) -> std::result::Result<(), Fault> {
        self.calls.push(argv.join(" "));
        match argv {
            ["init"] => {
                assert!(root.is_dir());
                self.root = Some(root.to_owned());
            }
            ["add", "--all"] => {
                assert_eq!(self.root.as_deref(), Some(root));
                self.stage(root);
            }
            _ => panic!("unexpected setup {argv:?}"),
        }
        if self.fault == argv[0] {
            return Err(Fault::Assertion(format!(
                "git {} failed: injected {} failure\n",
                argv.join(" "),
                argv[0]
            )));
        }
        Ok(())
    }
    fn batch(
        &mut self,
        root: &Path,
        arg: &str,
        limit: usize,
        input: &[u8],
    ) -> Result<process::Output<Vec<u8>>> {
        assert_eq!(Some(root), self.root.as_deref());
        let body = match arg {
            "--batch-check" => false,
            "--batch" => true,
            _ => panic!("unexpected batch {arg}"),
        };
        self.calls.push(format!("cat-file {arg}"));
        assert_eq!(
            limit,
            if !body {
                64 * 1024 * 1024
            } else if self.staged.contains_key("file0.cs") {
                700
            } else {
                512 * 1024 * 1024
            }
        );
        let request = std::str::from_utf8(input).unwrap();
        assert!(request.ends_with('\n'));
        if !body {
            let expected = self
                .staged
                .values()
                .map(|v| format!("{v}\n"))
                .collect::<String>();
            assert_eq!(request, expected);
        }
        let mut data = vec![];
        if self.fault == if body { "body" } else { "metadata" } {
            return Ok(process::Output {
                data,
                error: format!("injected {} failure\n", self.fault).into_bytes(),
                code: 37,
            });
        }
        for oid in request.lines() {
            assert_eq!(oid.len(), 40);
            let id = usize::from_str_radix(oid, 16).unwrap();
            let bytes = &self.objects[id];
            data.extend_from_slice(format!("{oid} blob {}\n", bytes.len()).as_bytes());
            if body {
                if self.fault == "last" && bytes.starts_with(b"omega") {
                    data.extend_from_slice("gamma\n".repeat(80).as_bytes());
                } else {
                    data.extend_from_slice(bytes);
                }
                data.push(b'\n');
            }
        }
        if body && self.fault == "truncated" {
            data.pop();
        }
        if self.fault == if body { "body-utf" } else { "metadata-utf" } {
            data[0] = 0xff;
        }
        assert!(data.len() <= limit);
        Ok(process::Output {
            data,
            error: vec![],
            code: 0,
        })
    }
}

impl Access for Snapshot {
    fn enumerate(&mut self, root: &Path) -> Result<Vec<Entry>> {
        assert_eq!(self.root.as_deref(), Some(root));
        self.calls.push("ls-files --stage -z".into());
        if self.fault == "list" {
            return Err("injected list failure".into());
        }
        if self.fault == "path-utf" {
            return index::parse_entries(&b"100644 x 0\t\xff.cs\0"[..]);
        }
        if self.fault == "stderr-utf" || self.fault == "ordinary-error" {
            let error = if self.fault == "stderr-utf" {
                vec![0xff]
            } else {
                DECODE.as_bytes().to_vec()
            };
            return process::Output {
                code: 1,
                data: vec![],
                error,
            }
            .success("git ls-files --stage failed");
        }
        if self.fault == "empty" {
            return Ok(vec![]);
        }
        if self.staged.contains_key("file0.cs") {
            assert!(!root.join("file0.cs").exists());
            assert_eq!(
                fs::read_to_string(root.join("file1.cs")).unwrap(),
                "unstaged replacement"
            );
        }
        let rows = self
            .staged
            .iter()
            .map(|(p, id)| format!("100644 {id} 0\t{p}\0"))
            .collect::<String>();
        index::parse_entries(rows.as_bytes())
    }
    fn read(&mut self, root: &Path, entries: &[Entry]) -> Result<Vec<File>> {
        index::read_files(entries, index::MAX_BATCH, |arg, limit, input| {
            index::process_reply(arg, self.batch(root, arg, limit, input)?)
        })
    }
}

#[test]
fn all_original_identities_execute_in_order_and_read_staged_objects() {
    let mut identities = String::new();
    let mut commands = 0;
    for (i, case) in CASES.iter().enumerate() {
        let mut git = Snapshot::default();
        let row = case.execute_with(&mut git);
        assert_eq!(row.outcome, Outcome::Passed, "{row:?}");
        identities += &format!(
            "{}\t{}\t{}\t{}\t{}\n",
            row.assembly, row.class_name, row.method_name, row.display_name, row.test_id
        );
        if let Some(root) = git.root {
            assert!(!root.exists());
        }
        let calls = [
            "init",
            "add --all",
            "ls-files --stage -z",
            "cat-file --batch-check",
            "cat-file --batch",
            "cat-file --batch",
            "cat-file --batch",
        ];
        let count = match i {
            9 | 11 | 12 | 15 | 19 | 20 => 5,
            13 => 7,
            16 => 2,
            _ => 0,
        };
        assert_eq!(git.calls, &calls[..count]);
        commands += count;
    }
    assert_eq!(identities, include_str!("../data/identities.tsv"));
    assert_eq!(commands, 39);
}

#[test]
fn failed_batches_are_observed_before_process_status_and_recover() {
    for (fault, kind, expected) in [
        (
            "body",
            FailureKind::Assertion,
            "Assert.InRange() Failure: Value not in range\nRange:  (1 - 700)\nActual: 0",
        ),
        (
            "metadata",
            FailureKind::InvalidOperation,
            "System.InvalidOperationException : injected metadata failure",
        ),
        (
            "empty",
            FailureKind::ArgumentOutOfRange,
            "System.ArgumentOutOfRangeException : Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'index')",
        ),
        (
            "truncated",
            FailureKind::InvalidOperation,
            "System.InvalidOperationException : git cat-file emitted truncated content for file0.cs",
        ),
        (
            "init",
            FailureKind::Assertion,
            "git init failed: injected init failure\n",
        ),
        (
            "add",
            FailureKind::Assertion,
            "git add --all failed: injected add failure\n",
        ),
    ] {
        let mut git = Snapshot {
            fault,
            ..Default::default()
        };
        assert_eq!(
            CASES[13].execute_with(&mut git).outcome,
            Outcome::Failed {
                kind,
                message: expected.to_owned()
            }
        );
        assert!(!git.root.unwrap().exists());
        assert_eq!(
            CASES[13].execute_with(&mut Snapshot::default()).outcome,
            Outcome::Passed
        );
    }
}

#[test]
fn changed_indexed_contents_fail_even_when_lengths_match() {
    let mut git = Snapshot {
        fault: "last",
        ..Default::default()
    };
    let Outcome::Failed {
        kind: FailureKind::Assertion,
        message,
    } = CASES[13].execute_with(&mut git).outcome
    else {
        panic!("undetected changed content")
    };
    assert_eq!(
        message.lines().nth(1).unwrap(),
        format!("{}↓ (pos 2)", " ".repeat(180))
    );
    assert!(message.contains("omega\\nomega"));
    assert!(message.contains("gamma\\ngamma"));
    assert!(message.ends_with("↑ (pos 2)"));
}

#[test]
fn command_exit_and_streams_remain_distinct() {
    let root = Path::new("/unused");
    for (args, fault, expected) in [
        (
            &["capacity-audit", "--unknown"][..],
            "",
            "USAGE: StrataLint capacity-audit\n",
        ),
        (
            &["capacity-audit"][..],
            "list",
            "INFRASTRUCTURE_FAILURE capacity-audit: stage=index-enumeration injected list failure\n",
        ),
    ] {
        let mut git = Snapshot {
            root: Some(root.into()),
            fault,
            ..Default::default()
        };
        let (mut out, mut err) = (vec![], vec![]);
        assert_eq!(
            audit::dispatch(root, args, &mut git, &mut out, &mut err),
            Some(2)
        );
        assert!(out.is_empty());
        assert_eq!(err, expected.as_bytes());
        assert_eq!(git.calls.len(), usize::from(!fault.is_empty()));
    }
    assert_eq!(
        audit::dispatch(
            root,
            &["other"],
            &mut Snapshot::default(),
            &mut vec![],
            &mut vec![]
        ),
        None
    );
    for (codes, expected) in [
        ((false, false, false), 1),
        ((true, false, false), 2),
        ((true, true, false), 3),
        ((true, true, true), 0),
    ] {
        assert_eq!(policy::compare_streams(codes.0, codes.1, codes.2), expected);
    }
}

#[test]
fn index_inventory_requires_stage_zero_unique_utf8_and_a_terminator() {
    let raw = "100644 abc 0\t\u{e000}\0".to_owned() + "100755 def 0\t😀\tname\n.cs\0";
    let rows = index::parse_entries(raw.as_bytes()).unwrap();
    assert_eq!(rows[0].path, "😀\tname\n.cs");
    assert_eq!(rows[1].oid, "abc");
    for (bytes, reason) in [
        (&b"100644 abc 0\tfoo"[..], "unterminated entry"),
        (&b"invalid\0"[..], "invalid metadata"),
        (
            &b"100644 abc 2\tfile\0"[..],
            "unmerged or duplicate repository entry: file",
        ),
        (
            &b"100644 x 0\tf\x00100644 y 0\tf\0"[..],
            "unmerged or duplicate repository entry: f",
        ),
        (&b"100644 x 0\t\xff\0"[..], "Unable to translate bytes [FF]"),
    ] {
        assert!(
            index::parse_entries(bytes)
                .unwrap_err()
                .message()
                .contains(reason)
        );
    }
}

fn read_one(bytes: &[u8], length: usize, limit: usize) -> Result<Vec<File>> {
    let rows = [Entry {
        path: "one.cs".into(),
        oid: "x".into(),
    }];
    index::read_files(&rows, limit, |opt, _, input| {
        assert_eq!(input, b"x\n");
        Ok(if opt == "--batch-check" {
            format!("x blob {length}\n").into_bytes()
        } else {
            bytes.to_vec()
        })
    })
}

#[test]
fn sized_batches_require_full_frames_and_report_the_first_fault() {
    assert_eq!(
        read_one(b"x blob 1\na\n", 1, 11).unwrap(),
        [("one.cs".into(), "a".into())]
    );
    for (bytes, limit, reason) in [
        (
            &b"x blob 1\na\n"[..],
            10,
            "indexed blob exceeds the supported batch size: one.cs",
        ),
        (b"x blob 1", 100, "git cat-file omitted metadata for one.cs"),
        (b"x blob 2\n", 100, "indexed blob size changed for one.cs"),
        (
            b"x tree 1\na\n",
            100,
            "git cat-file emitted invalid metadata for one.cs",
        ),
        (
            b"x blob 1\na",
            100,
            "git cat-file emitted truncated content for one.cs",
        ),
        (
            b"x blob 1\na\nx",
            100,
            "git cat-file emitted unexpected trailing content",
        ),
    ] {
        assert_eq!(read_one(bytes, 1, limit).unwrap_err().message(), reason);
    }
    assert!(
        index::read_files(&[], 100, |_, _, _| panic!("empty index must skip Git"))
            .unwrap()
            .is_empty()
    );
    let row = [Entry {
        path: "one.cs".into(),
        oid: "x".into(),
    }];
    for bad in [
        "",
        "x blob 1",
        "x blob 1\nextra\n",
        "x blob -1\n",
        "x blob +1\n",
        "x blob 2147483648\n",
        "y blob 1\n",
        "x tree 1\n",
        "x blob 1 \n",
    ] {
        let result = index::read_files(&row, 100, |arg, _, _| {
            assert_eq!(arg, "--batch-check");
            Ok(bad.as_bytes().to_owned())
        });
        let err = result.unwrap_err();
        assert!(
            err.message().contains("invalid metadata") || err.message().contains("size inventory")
        );
    }
}

#[test]
fn indexed_bodies_decode_boms_without_losing_final_newlines() {
    for (bytes, expected) in [
        (&b"\xef\xbb\xbfx\n"[..], "x\n"),
        (b"\xff\xfex\0\n\0", "x\n"),
        (b"\xfe\xff\0x\0\n", "x\n"),
        (b"\xff\xfe\0\0x\0\0\0", "x"),
        (b"\0\0\xfe\xff\0\0\0x", "x"),
        (b"x\xff", "x�"),
    ] {
        let mut output = format!("x blob {}\n", bytes.len()).into_bytes();
        output.extend_from_slice(bytes);
        output.push(b'\n');
        assert_eq!(read_one(&output, bytes.len(), 100).unwrap()[0].1, expected);
    }
}

#[test]
fn directory_and_artifact_limits_have_different_exclusions() {
    let long = "x\n".repeat(1001);
    for (path, excluded) in [
        ("Library/a.MD", true),
        ("Blueprint/a.md", true),
        ("CLAUDE.md", true),
        ("docs/develop/a.rs", true),
        ("Meta/Digestion/atoms/sha256/a", true),
        ("Golden/Frozen/state/file", true),
        ("file.TrX", true),
        ("Problems/one-two.md", false),
        ("Library/a.cs", false),
        ("ordinary", false),
    ] {
        let found = audit::inspect(&[(path.into(), long.clone())]);
        assert_eq!(found.is_empty(), excluded, "{path}");
    }
    let rows = |dir: &str, ext: &str| {
        (0..193)
            .map(|i| (format!("{dir}/file-{i}.{ext}"), String::new()))
            .collect::<Vec<_>>()
    };
    assert!(audit::inspect(&rows("Problems", "md")).is_empty());
    assert!(
        audit::inspect(&rows("Problems", "MD"))[0]
            .1
            .contains("193 files")
    );
    assert_eq!(audit::inspect(&rows("dir", "json"))[0].0, "dir");
    assert!(audit::inspect(&rows("dir", "json")[..192]).is_empty());
    let allowed = "x\n".repeat(1000);
    assert!(audit::inspect(&[("file".into(), allowed.clone())]).is_empty());
    assert_eq!(
        audit::inspect(&[("file".into(), allowed + "x")])[0].1,
        "artifact spans 1001 lines (hard limit 1000)"
    );
}

#[test]
fn git_blob_lengths_preserve_int32_boundaries_and_reject_invalid_prefixes() {
    for (raw, result) in [
        ("", None),
        ("0", Some(0)),
        ("0012", Some(12)),
        ("+3", None),
        ("123\0", None),
        ("0\x01", None),
        ("1x0", None),
        ("2147483647", Some(2_147_483_647)),
        ("2147483648", None),
        ("21474836480", None),
        ("9999999999999999999999999", None),
    ] {
        assert_eq!(policy::byte_count(raw.as_bytes()), result, "{raw:?}");
    }
}

const DECODE: &str =
    "Unable to translate bytes [FF] at index 0 from specified code page to Unicode.";

#[test]
fn direct_reads_preserve_decoder_errors_even_with_identical_process_diagnostics() {
    for fault in [
        "path-utf",
        "stderr-utf",
        "metadata-utf",
        "body-utf",
        "ordinary-error",
    ] {
        let mut git = Snapshot {
            fault,
            ..Default::default()
        };
        let (kind, name) = if fault == "ordinary-error" {
            (
                FailureKind::InvalidOperation,
                "System.InvalidOperationException",
            )
        } else {
            (
                FailureKind::DecoderFallback,
                "System.Text.DecoderFallbackException",
            )
        };
        assert_eq!(
            CASES[13].execute_with(&mut git).outcome,
            Outcome::Failed {
                kind,
                message: format!("{name} : {DECODE}")
            },
            "{fault}"
        );
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let mut git = Snapshot {
            fault,
            ..Default::default()
        };
        git.root = Some(root.to_owned());
        git.staged.insert("path".into(), "0".repeat(40));
        git.objects.push(vec![1]);
        let stage = if matches!(fault, "body-utf" | "metadata-utf") {
            "file-read"
        } else {
            "index-enumeration"
        };
        let (mut out, mut err) = (vec![], vec![]);
        assert_eq!(
            audit::dispatch(root, &["capacity-audit"], &mut git, &mut out, &mut err),
            Some(2)
        );
        assert!(out.is_empty());
        assert_eq!(
            err,
            format!("INFRASTRUCTURE_FAILURE capacity-audit: stage={stage} {DECODE}\n").as_bytes()
        );
    }
}

#[test]
fn metadata_is_strict_and_process_error_content_uses_replacement_decoding() {
    assert_eq!(
        process::strict(b"abc\xe2\x82a"),
        Err(ReadError::Decoder(
            "Unable to translate bytes [E2][82] at index 3 from specified code page to Unicode."
                .into()
        ))
    );
    let cmd = process::Output {
        code: 24,
        data: vec![1],
        error: b"oops\xff".to_vec(),
    };
    assert_eq!(
        index::process_reply("--batch", cmd),
        Err(ReadError::Invalid("oops�".into()))
    );
}
