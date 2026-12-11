mod comparison;
mod policy;

use regex::Regex;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::LazyLock;

const TARGET: &str = "tools/StrataLint.Engine/Rules/Trust/JudgeSurfaceGitOptionTables.cs";
static LONG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^--(\[no-\])?([A-Za-z0-9][A-Za-z0-9-]*)(.*)$").unwrap());
static SHORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-([A-Za-z0-9])(.*)$").unwrap());
static COLUMN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").unwrap());
static HEADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^       --?[A-Za-z0-9]").unwrap());
static PROSE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(is|are|will|option|used|without|with)\b| or ").unwrap());
static OVERSTRIKE: LazyLock<Regex> = LazyLock::new(|| Regex::new(".\x08").unwrap());
#[derive(Default)]
struct Options {
    longs: BTreeMap<String, (u8, bool)>,
    shorts: BTreeMap<String, u8>,
    numeric: bool,
}
fn arity(rest: &str) -> u8 {
    let has = ["[", "=", "<", " <", " (", " [", " blob|tree"]
        .iter()
        .any(|p| rest.starts_with(p));
    policy::value_arity(has, rest.starts_with('['))
}
fn suffix(part: &str) -> Option<&str> {
    LONG.captures(part)
        .and_then(|c| c.get(3))
        .or_else(|| SHORT.captures(part).and_then(|c| c.get(2)))
        .map(|m| m.as_str())
}
fn parse_help(text: &str) -> io::Result<Options> {
    let mut result = Options::default();
    for line in text.lines().filter(|s| s.starts_with("    -")) {
        let spec = COLUMN.splitn(line.trim(), 2).next().unwrap_or("");
        let parts = spec
            .split(", ")
            .take_while(|p| p.starts_with('-'))
            .map(|part| {
                if let Some((name, remaining)) = part.split_once(' ') {
                    if !["<", "(", "[", "blob|tree"]
                        .iter()
                        .any(|prefix| remaining.starts_with(prefix))
                    {
                        return name;
                    }
                }
                part
            })
            .collect::<Vec<_>>();
        let value = parts
            .last()
            .filter(|p| **p != "-NUM")
            .and_then(|p| suffix(p))
            .map(arity)
            .unwrap_or(0);
        for p in parts {
            if p == "-NUM" {
                result.numeric = true;
            } else if let Some(c) = LONG.captures(p) {
                let name = &c[2];
                result.longs.insert(
                    name.to_owned(),
                    (value, c.get(1).is_some() && !name.starts_with("no-")),
                );
            } else if let Some(c) = SHORT.captures(p) {
                result.shorts.insert(c[1].to_owned(), value);
            } else {
                return Err(io::Error::other(format!("unrecognised option spec {p:?}")));
            }
        }
    }
    Ok(result)
}
fn merge(old: Option<u8>, new: u8) -> u8 {
    if old.is_some_and(|v| v != new) {
        2
    } else {
        new
    }
}
fn manual(text: &str) -> Options {
    let mut result = Options::default();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if !HEADER.is_match(line) {
            continue;
        }
        let mut header = line.trim().to_owned();
        while header.ends_with(',') {
            let Some(next) = lines.next() else { break };
            header.push(' ');
            header.push_str(next.trim());
        }
        if PROSE.is_match(&header) || !header.split(", ").all(|part| part.trim().starts_with('-')) {
            continue;
        }
        for p in header.split(", ").map(str::trim) {
            let spelling = match p.split_once(' ') {
                Some((name, rest)) if p.starts_with("--") && !rest.starts_with('<') => name,
                _ => p,
            };
            if let Some(c) = LONG.captures(spelling) {
                if c.get(1).is_some() {
                    continue;
                }
                let value = merge(result.longs.get(&c[2]).map(|p| p.0), arity(&c[3]));
                result.longs.insert(c[2].to_owned(), (value, false));
            } else if let Some(c) = SHORT.captures(spelling) {
                let value = merge(result.shorts.get(&c[1]).copied(), arity(&c[2]));
                result.shorts.insert(c[1].to_owned(), value);
            }
        }
    }
    result
}
fn arity_name(code: u8) -> &'static str {
    ["Flag", "Required", "OptionalAttached"][usize::from(code)]
}
fn emit(name: &str, source: &str, options: &Options, unknown: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    writeln!(out,"    // Derived from {source}; regenerate with tools/scripts/agent/gen-judge-surface-git-options.py.").unwrap();
    writeln!(out, "    private static readonly OptionModel {name} = new(").unwrap();
    out += "        new Dictionary<string, OptionSpec>(StringComparer.Ordinal)\n        {\n";
    for (key, (value, negatable)) in &options.longs {
        writeln!(
            out,
            "            [\"{key}\"] = new(OptionArity.{}, {negatable}),",
            arity_name(*value)
        )
        .unwrap();
    }
    out += "        },\n        new Dictionary<char, OptionArity>()\n        {\n";
    for (key, val) in &options.shorts {
        writeln!(
            out,
            "            ['{key}'] = OptionArity.{},",
            arity_name(*val)
        )
        .unwrap();
    }
    writeln!(out,"        }},\n        NumericShort: {},\n        UnknownLongIsFlag: {unknown},\n        UnknownShortIsFlag: {unknown});",options.numeric).unwrap();
    out
}
fn help(root: &Path, argv: &[&str]) -> io::Result<String> {
    let result = Command::new("git").current_dir(root).args(argv).output()?;
    Ok(String::from_utf8_lossy(&[result.stdout, result.stderr].concat()).replace("\r\n", "\n"))
}
fn generate(root: &Path) -> io::Result<String> {
    let version = help(root, &["--version"])?;
    let version = version.trim();
    let mut models = Vec::new();
    for (verb, name) in [
        ("cat-file", "CatFileOptions"),
        ("archive", "ArchiveOptions"),
        ("worktree add", "WorktreeAddOptions"),
        ("checkout", "CheckoutOptions"),
        ("restore", "RestoreOptions"),
        ("read-tree", "ReadTreeOptions"),
    ] {
        let mut args = verb.split(' ').collect::<Vec<_>>();
        args.push("-h");
        models.push(emit(
            name,
            &format!("`git {verb} -h` ({version})"),
            &parse_help(&help(root, &args)?)?,
            false,
        ));
    }
    let manuals = Command::new("man")
        .current_dir(root)
        .args(["-P", "cat", "git-log"])
        .output()?;
    let mut show = manual(&OVERSTRIKE.replace_all(&String::from_utf8_lossy(&manuals.stdout), ""));
    show.shorts.insert("n".to_owned(), 1);
    show.longs.insert("max-count".to_owned(), (1, false));
    show.numeric = true;
    let temp = tempfile::tempdir()?;
    for text in [
        help(root, &["show", "-h"])?,
        help(temp.path(), &["diff", "-h"])?,
    ] {
        let parsed = parse_help(&text)?;
        show.longs.extend(parsed.longs);
        show.shorts.extend(parsed.shorts);
    }
    models.push(emit(
        "ShowOptions",
        &format!(
            "`git show -h`, `git diff -h` and the option headers of `man git-log` ({version})"
        ),
        &show,
        true,
    ));
    Ok(format!(
        "{}{}{}",
        include_str!("header.cs.txt"),
        models.join("\n"),
        "}\n"
    ))
}
fn run() -> io::Result<u8> {
    let mut root = std::env::current_dir()?;
    let mut args = std::env::args_os().skip(1);
    let mut check = false;
    while let Some(arg) = args.next() {
        if arg == "--check" {
            check = true;
        } else if arg == "--repository" {
            root = PathBuf::from(
                args.next()
                    .ok_or_else(|| io::Error::other("expected repository path"))?,
            );
        } else {
            return Err(io::Error::other(
                "usage: trureturing-git-option-tables [--repository PATH] [--check]",
            ));
        }
    }
    let generated = generate(&root)?;
    let target = root.join(TARGET);
    if check {
        let committed = match fs::read_to_string(&target) {
            Ok(s) => s.replace("\r\n", "\n"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        if generated == committed {
            println!("JudgeSurfaceGitOptionTables.cs is up to date");
            return Ok(0);
        }
        print!("{}", comparison::unified(&committed, &generated));
        return Ok(1);
    }
    let mut temporary = tempfile::NamedTempFile::new_in(target.parent().unwrap())?;
    if let Ok(meta) = fs::metadata(&target) {
        fs::set_permissions(temporary.path(), meta.permissions())?;
    }
    temporary.write_all(generated.as_bytes())?;
    temporary.persist(target)?;
    println!("wrote {TARGET} ({} lines)", generated.lines().count());
    Ok(0)
}
fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
