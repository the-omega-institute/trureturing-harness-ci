//! Execute the original repository, command and injected-fault assertions.
use crate::{
    ReadError, Result,
    audit::{self, HARD, LIMIT, Output, TOLERANCE},
    cases::Kind::{self, *},
    diagnostics,
    index::{self, Access, Entry, File, Index},
    policy,
};
use std::{fs, io, path::Path, process::Command};

pub(crate) enum Fault {
    Assertion(String),
    Read(ReadError),
    ArgumentOutOfRange,
    Error(String),
}
type Check = std::result::Result<(), Fault>;

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::Error(error.to_string())
    }
}
impl From<ReadError> for Fault {
    fn from(error: ReadError) -> Self {
        Self::Read(error)
    }
}

pub(crate) trait Git: Access {
    fn setup(&mut self, root: &Path, argv: &[&str]) -> Check;
    fn batch(
        &mut self,
        root: &Path,
        arg: &str,
        limit: usize,
        input: &[u8],
    ) -> Result<crate::process::Output<Vec<u8>>>;
}
impl Git for Index {
    fn setup(&mut self, root: &Path, argv: &[&str]) -> Check {
        // An inherited index or worktree would redirect writes outside this
        // case's private repository. Do not run a fixture against that state.
        if [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some())
        {
            return Err(Fault::Error(
                "capacity fixture requires an isolated Git directory and index".into(),
            ));
        }
        let result = Command::new("git").current_dir(root).args(argv).output()?;
        if !result.status.success() {
            return Err(Fault::Assertion(format!(
                "git {} failed: {}",
                argv.join(" "),
                String::from_utf8_lossy(&result.stderr)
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
    ) -> Result<crate::process::Output<Vec<u8>>> {
        index::invoke(root, arg, limit, input)
    }
}

fn assertion(message: impl Into<String>) -> Fault {
    Fault::Assertion(message.into())
}
fn equal(expected: impl std::fmt::Display, actual: impl std::fmt::Display) -> Fault {
    assertion(format!(
        "Assert.Equal() Failure: Values differ\nExpected: {expected}\nActual:   {actual}"
    ))
}

enum Expected<'a> {
    Empty,
    Exact(&'a str),
    Contains(&'a str),
}
impl Expected<'_> {
    fn matches(&self, actual: &str) -> bool {
        match self {
            Self::Empty => actual.is_empty(),
            Self::Exact(s) => *s == actual,
            Self::Contains(s) => actual.contains(s),
        }
    }
    fn failure(&self, actual: &str) -> Fault {
        match self {
            Self::Empty => assertion(format!(
                "Assert.Empty() Failure: String was not empty\nString: {actual:?}"
            )),
            Self::Exact(s) => assertion(diagnostics::strings(s, actual)),
            Self::Contains(s) => assertion(format!(
                "Assert.Contains() Failure: Sub-string not found\nString:    {actual:?}\nNot found: {s:?}"
            )),
        }
    }
}
use Expected::*;

fn verify(result: Output, exit: i32, out: Expected<'_>, err: Expected<'_>) -> Check {
    match policy::compare_streams(
        result.exit == exit,
        out.matches(&result.stdout),
        err.matches(&result.stderr),
    ) {
        0 => Ok(()),
        1 => Err(equal(exit, result.exit)),
        2 => Err(out.failure(&result.stdout)),
        _ => Err(err.failure(&result.stderr)),
    }
}

fn tolerance(past: bool) -> Check {
    let files = (0..TOLERANCE + u32::from(past))
        .map(|i| (format!("Synthetic/Bucket/File{i}.cs"), String::from("x")))
        .collect::<Vec<_>>();
    let found = audit::inspect(&files);
    if !past {
        return if found.is_empty() {
            Ok(())
        } else {
            Err(assertion(format!(
                "Assert.Empty() Failure: Collection was not empty\nCollection: {found:?}"
            )))
        };
    }
    let [(path, msg)] = found.as_slice() else {
        return Err(if found.is_empty() {
            assertion("Assert.Single() Failure: The collection was empty")
        } else {
            assertion(format!(
                "Assert.Single() Failure: The collection contained {} items\nCollection: {found:?}",
                found.len()
            ))
        });
    };
    for (expected, actual) in [
        (Exact("Synthetic/Bucket"), path),
        (Contains("tolerance"), msg),
    ] {
        if !expected.matches(actual) {
            return Err(expected.failure(actual));
        }
    }
    Ok(())
}

struct Broken {
    enumeration: bool,
}
impl Access for Broken {
    fn enumerate(&mut self, _: &Path) -> Result<Vec<Entry>> {
        if self.enumeration {
            Err("synthetic index failure".into())
        } else {
            Ok(vec![Entry {
                path: "Synthetic/Bucket/File.cs".into(),
                oid: "object-id".into(),
            }])
        }
    }
    fn read(&mut self, _: &Path, _: &[Entry]) -> Result<Vec<File>> {
        Err(if self.enumeration {
            "unexpected read"
        } else {
            "synthetic read failure"
        }
        .into())
    }
}
fn attribution(enumeration: bool) -> Check {
    let expected = if enumeration {
        "INFRASTRUCTURE_FAILURE capacity-audit: stage=index-enumeration synthetic index failure\n"
    } else {
        "INFRASTRUCTURE_FAILURE capacity-audit: stage=file-read synthetic read failure\n"
    };
    verify(
        audit::run(Path::new("/synthetic"), &[], &mut Broken { enumeration }),
        2,
        Empty,
        Exact(expected),
    )
}

fn fault_probe(kind: Kind) -> Check {
    let entry = |path: &str, letter: &str| Entry {
        path: path.into(),
        oid: letter.repeat(40),
    };
    let rows = match kind {
        Corruption => vec![entry("first.cs", "a"), entry("second.cs", "b")],
        Oversized => vec![entry("oversize.cs", "a")],
        _ => vec![entry("input.cs", "a")],
    };
    let oid = &rows[0].oid;
    let line = format!("{oid} blob 1\n");
    let mut bodies = 0;
    let mut requests = 0;
    let result = index::read_files(&rows, 100, |arg, _, input| {
        requests += 1;
        let check = arg == "--batch-check";
        if !check {
            bodies += 1;
        }
        let reply = match kind {
            Oversized => format!("{oid} blob 100\n"),
            Invalid(name) => match name {
                "missing" => String::new(),
                "extra" => line.repeat(2),
                "wrong-object" => format!("{} blob 1\n", "b".repeat(40)),
                "wrong-type" => format!("{oid} tree 1\n"),
                "negative-size" => format!("{oid} blob -1\n"),
                _ => return Err(format!("unknown size fault {name}").into()),
            },
            Changed(_) if check => line.clone(),
            Changed(size) => format!("{oid} blob {size}\n{}\n", "x".repeat(size)),
            Corruption if check => rows
                .iter()
                .map(|r| format!("{} blob 50\n", r.oid))
                .collect(),
            Corruption => {
                let object = if bodies == 2 {
                    "c".repeat(40)
                } else {
                    String::from_utf8_lossy(input)
                        .trim_end_matches('\n')
                        .to_string()
                };
                format!("{object} blob 50\n{}\n", "x".repeat(50))
            }
            _ => unreachable!(),
        };
        Ok(reply.into_bytes())
    });
    if matches!(kind, Invalid(_) | Oversized) && bodies != 0 {
        return Err(assertion(
            "Assert.Contains() Failure: Item not found in collection\nCollection: [\"cat-file\", \"--batch\"]\nNot found:  \"--batch-check\"",
        ));
    }
    let Err(error) = result else {
        return Err(assertion(
            "Assert.Throws() Failure: No exception was thrown\nExpected: typeof(System.InvalidOperationException)",
        ));
    };
    let error = match error {
        ReadError::Invalid(message) => message,
        other => return Err(other.into()),
    };
    let expected = match kind {
        Oversized if requests != 1 => return Err(equal(1, requests)),
        Oversized => "indexed blob exceeds",
        Invalid(_) => return Ok(()),
        Corruption if bodies != 2 => return Err(equal(2, bodies)),
        Corruption => "invalid metadata for second.cs",
        Changed(_) => "indexed blob size changed for input.cs",
        _ => unreachable!(),
    };
    if !error.contains(expected) {
        return Err(Contains(expected).failure(&error));
    }
    Ok(())
}

fn bounded(root: &Path, git: &mut impl Git) -> Check {
    let contents = [
        "alpha\n".repeat(80),
        "alpha\n".repeat(80),
        "omega\n".repeat(80),
    ];
    for (i, text) in contents.iter().enumerate() {
        fs::write(root.join(format!("file{i}.cs")), text)?;
    }
    git.setup(root, &["add", "--all"])?;
    fs::remove_file(root.join("file0.cs"))?;
    fs::write(root.join("file1.cs"), "unstaged replacement")?;
    let indexed = git.enumerate(root)?;
    let [a, b, ..] = indexed.as_slice() else {
        return Err(Fault::ArgumentOutOfRange);
    };
    if a.oid != b.oid {
        return Err(Exact(&a.oid).failure(&b.oid));
    }
    let mut batches = 0;
    let mut total = 0;
    let mut fault = None;
    let files = index::read_files(&indexed, 700, |arg, limit, input| {
        let result = git.batch(root, arg, limit, input)?;
        let body = arg == "--batch";
        fault = match policy::interaction(body, limit, result.data.len(), 700) {
            0 => None,
            1 => Some(equal(700, limit)),
            _ => Some(assertion(format!(
                "Assert.InRange() Failure: Value not in range\nRange:  (1 - {limit})\nActual: {}",
                result.data.len()
            ))),
        };
        if fault.is_some() {
            return Err("batch assertion failed".into());
        }
        if body {
            batches += 1;
            total += result.data.len();
        }
        index::process_reply(arg, result)
    });
    if let Some(error) = fault {
        return Err(error);
    }
    let files = files?;
    match policy::batch_checks(batches, total, 3, 700) {
        0 => {}
        1 => return Err(equal(3, batches)),
        _ => {
            return Err(assertion(
                "Assert.True() Failure\nExpected: True\nActual:   False",
            ));
        }
    }
    let names = indexed
        .iter()
        .map(|file| file.path.as_str())
        .collect::<Vec<_>>();
    let (paths, bodies): (Vec<_>, Vec<_>) =
        files.iter().map(|(p, s)| (p.as_str(), s.as_str())).unzip();
    if let Some(reason) = diagnostics::collection(
        &names,
        &paths,
        "ArraySelectIterator<CapacityAuditIndexEntry, string>",
    ) {
        return Err(assertion(reason));
    }
    if let Some(reason) = diagnostics::collection(
        &contents.each_ref().map(String::as_str),
        &bodies,
        "string[]",
    ) {
        return Err(assertion(reason));
    }
    Ok(())
}

fn repository(kind: Kind, root: &Path, git: &mut impl Git) -> Check {
    git.setup(root, &["init"])?;
    if matches!(kind, Batches) {
        return bounded(root, git);
    }
    if matches!(kind, Shortened) {
        let path = root.join("Synthetic/Oversize.cs");
        fs::create_dir(root.join("Synthetic"))?;
        let data = (0..=HARD)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&path, data)?;
        git.setup(root, &["add", "--all"])?;
        fs::write(path, "short\n")?;
        let expected = format!(
            "CAPACITY_AUDIT Synthetic/Oversize.cs: artifact spans {} lines (hard limit {HARD})\n",
            HARD + 1
        );
        return verify(audit::run(root, &[], git), 1, Exact(&expected), Empty);
    }
    let count = match kind {
        Arguments => 0,
        DispatchClean | RunClean => TOLERANCE,
        _ => TOLERANCE + 1,
    };
    let dir = root.join("Synthetic/Bucket");
    for i in 0..count {
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(format!("File{i}.cs")), "x\n")?;
    }
    git.setup(root, &["add", "--all"])?;
    if matches!(kind, Arguments) {
        for arg in [
            "--event=push",
            "--tier=repository",
            "--branch=dev",
            "--revision=HEAD",
            "--base=HEAD^1",
        ] {
            verify(
                audit::run(root, &[arg], git),
                2,
                Empty,
                Exact("USAGE: StrataLint capacity-audit\n"),
            )?;
        }
        return Ok(());
    }
    if matches!(kind, Missing) {
        fs::remove_file(dir.join("File0.cs"))?;
    }
    let result = if matches!(kind, DispatchPast | DispatchClean) {
        let (mut out, mut err) = (vec![], vec![]);
        let exit = audit::dispatch(root, &["capacity-audit"], git, &mut out, &mut err)
            .ok_or_else(|| Fault::Error("capacity-audit was not dispatched".into()))?;
        Output {
            exit,
            stdout: String::from_utf8_lossy(&out).into(),
            stderr: String::from_utf8_lossy(&err).into(),
        }
    } else {
        audit::run(root, &[], git)
    };
    match kind {
        RunClean | DispatchClean => verify(result, 0, Empty, Empty),
        RunPast => verify(
            result,
            1,
            Contains("CAPACITY_AUDIT Synthetic/Bucket"),
            Empty,
        ),
        Missing | DispatchPast => verify(
            result,
            1,
            Exact(&format!(
                "CAPACITY_AUDIT Synthetic/Bucket: directory contains {} files (admission limit {LIMIT}, repository tolerance {TOLERANCE}; split per CLAUDE.md 8)\n",
                TOLERANCE + 1
            )),
            Empty,
        ),
        _ => unreachable!(),
    }
}

pub(crate) fn execute(kind: Kind, git: &mut impl Git) -> Check {
    match kind {
        Past | Allowed => tolerance(matches!(kind, Past)),
        EnumerationError | ReadError => attribution(matches!(kind, EnumerationError)),
        Corruption | Changed(_) | Invalid(_) | Oversized => fault_probe(kind),
        DispatchPast | Missing | RunPast | Batches | DispatchClean | Arguments | Shortened
        | RunClean => {
            let temp = tempfile::tempdir()?;
            let result = repository(kind, temp.path(), git);
            let cleanup = temp.close();
            result?;
            cleanup?;
            Ok(())
        }
    }
}
