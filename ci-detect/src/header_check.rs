//! Pre-deposit checks for Lean module headers and filesystem capacity.
use crate::Result;
use crate::policy::{header_capacity_allows, header_extent_allows};
use regex::Regex;
use std::collections::{HashSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

const OWNER: &str = "tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs";
static DIRECTORY_LIMIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"DirectoryFileLimit[ \t]*=[ \t]*([0-9]+)").unwrap());
static LINE_LIMIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*internal[ \t]+const[ \t]+int[ \t]+ArtifactHardLineLimit[ \t]*=[ \t]*([0-9]+)[ \t]*;[ \t]*$").unwrap()
});
static IMPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^import\s+(D5\.[A-Za-z0-9_.]+)").unwrap());
static DECLARATION: [&str; 5] = ["theorem", "def", "namespace", "lemma", "structure"];
static GENERALITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"generality: ([A-Za-z]+)").unwrap());
static IMPORT_GENERALITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"generality:\s*([A-Za-z]+)").unwrap());
static DOSSIER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Problems/[a-z0-9]+(-[a-z0-9]+)*\.md$").unwrap());

struct Capacity {
    owner: PathBuf,
    directory: Option<u64>,
    lines: Option<u64>,
}

impl Capacity {
    fn read(owner: PathBuf) -> Self {
        let declarations = fs::read_to_string(&owner).unwrap_or_default();
        let directory = DIRECTORY_LIMIT
            .captures(&declarations)
            .and_then(|m| m[1].parse().ok());
        let mut lines = LINE_LIMIT.captures_iter(&declarations);
        let first = lines.next().and_then(|m| m[1].parse().ok());
        let unique = first.filter(|_| lines.next().is_none());
        Self {
            owner,
            directory,
            lines: unique,
        }
    }
}

fn git_path(dir: &Path, option: &str) -> Option<String> {
    let result = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", option])
        .output()
        .ok()?;
    result.status.success().then(|| {
        String::from_utf8_lossy(&result.stdout)
            .trim_end_matches('\n')
            .to_owned()
    })
}

fn occupies_capacity(path: &str) -> bool {
    !matches!(path, "lake-manifest.json" | "Meta/BACKFILL.yaml")
        && !path.starts_with("docs/develop/")
        && !path.starts_with("Golden/Frozen/state/")
        && !(path.starts_with("Blueprint/") && path.ends_with(".md"))
        && !DOSSIER.is_match(path)
}

fn directory<W: Write>(cwd: &Path, name: &Path, limit: u64, out: &mut W) -> io::Result<bool> {
    let path = cwd.join(name);
    let label = name.display();
    if !path.is_dir() {
        writeln!(out, "  · {label}  <- 目录不存在(新建桶),余量 {limit}")?;
        return Ok(true);
    }
    let prefix = git_path(&path, "--show-prefix").unwrap_or_default();
    let mut count = 0;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && occupies_capacity(&format!("{prefix}{}", entry.file_name().to_string_lossy()))
        {
            count += 1;
        }
    }
    if header_capacity_allows(count, limit, true) {
        writeln!(out, "  ✓ {label}  {count}/{limit}  余量 {}", limit - count)?;
        return Ok(true);
    }
    writeln!(
        out,
        "  ✗ {label}  有 {count} 项,已达/超 SL-003 准入上限 {limit} —— **不要往这里加文件**"
    )?;
    writeln!(
        out,
        "      → 正解:改用有余量的已注册域,或按第 4.8 条 裂子桶"
    )?;
    writeln!(
        out,
        "        (但裂子桶要先验 FILEMAP 是否收:例如 Library 的 pattern 是"
    )?;
    writeln!(
        out,
        "         \"Library/*/*.md\" 恰两段,三段路径不匹配任何 pattern,该桶不能裂)"
    )?;
    Ok(false)
}

fn imports(text: &str) -> impl Iterator<Item = PathBuf> + '_ {
    text.lines()
        .take_while(|line| !DECLARATION.iter().any(|prefix| line.starts_with(prefix)))
        .filter_map(|line| IMPORT.captures(line))
        .map(|m| PathBuf::from(m[1].replace('.', "/") + ".lean"))
}

fn lower_imports(repo: &Path, source: &str) -> Vec<(PathBuf, String)> {
    let mut pending: VecDeque<_> = imports(source).collect();
    let mut visited = HashSet::new();
    let mut violations = Vec::new();
    while let Some(path) = pending.pop_front() {
        if !visited.insert(path.clone()) {
            continue;
        }
        let Ok(text) = fs::read_to_string(repo.join(&path)) else {
            continue;
        };
        if let Some(capture) = text
            .lines()
            .nth(1)
            .and_then(|line| IMPORT_GENERALITY.captures(line))
            && matches!(&capture[1], "I" | "E")
        {
            violations.push((path, capture[1].to_string()));
        }
        pending.extend(imports(&text));
    }
    violations
}

fn file(name: &Path, limits: &Capacity, max_lines: u64, out: &mut impl Write) -> io::Result<bool> {
    let label = name.display();
    if !name.is_file() {
        writeln!(out, "  ✗ {label}  <- 文件不存在")?;
        return Ok(false);
    }
    let data = fs::read(name)?;
    let source = String::from_utf8_lossy(&data);
    let lines: Vec<_> = source.split_terminator('\n').collect();
    let first = lines.first().copied().unwrap_or("");
    if !first.starts_with("/- GID: ") {
        writeln!(
            out,
            "  ✗ {label}  <- 首行不是 '/- GID: …'，实为: {}",
            first.chars().take(60).collect::<String>()
        )?;
        return Ok(false);
    }
    let Some(end) = lines.iter().position(|l| l.contains(" -/")).map(|i| i + 1) else {
        writeln!(out, "  ✗ {label}  <- 头部块没有 ' -/' 收尾")?;
        return Ok(false);
    };
    if !header_extent_allows(
        end,
        lines.get(5).is_some_and(|l| l.starts_with("   utility: ")),
    ) {
        if end == 7 {
            writeln!(
                out,
                "  ✗ {label}  <- 7 行头部的第 6 行必须是 '   utility: '"
            )?;
        } else {
            writeln!(
                out,
                "  ✗ {label}  <- 头部 {end} 行（应为 6，或含 utility 的 7）"
            )?;
            for line in &lines[..end] {
                writeln!(out, "      | {line}")?;
            }
        }
        return Ok(false);
    }
    let mut has_keys = true;
    for key in ["generality", "mirror-B", "mirror-E", "anchors", "digest"] {
        if !lines.iter().any(|l| l.starts_with(&format!("   {key}:"))) {
            writeln!(out, "  ✗ {label}  <- 头部缺键 '{key}:'")?;
            has_keys = false;
        }
    }
    if !has_keys {
        return Ok(false);
    }
    let count = lines.len() as u64;
    if !header_capacity_allows(count, max_lines, false) {
        writeln!(
            out,
            "  ✗ {label}  <- {count} 行，超 SL-003 硬线 {max_lines}(判据 >{max_lines};按 C# CountArtifactLines 口径)"
        )?;
        return Ok(false);
    }
    let parent = name
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let Some(root) = git_path(parent, "--show-toplevel") else {
        writeln!(
            out,
            "  ✗ {label}  <- 该路径不在任何 git 工作树里({}),目录容量判据无意义。",
            parent.display()
        )?;
        writeln!(
            out,
            "      → 正解:在检出该分支的 worktree 里跑,别 `git show > /tmp/x.lean` 再喂进来。"
        )?;
        return Ok(false);
    };
    let entries = fs::read_dir(parent)?.collect::<io::Result<Vec<_>>>()?;
    let lean_count = entries
        .iter()
        .filter(|entry| {
            let n = entry.file_name();
            let n = n.to_string_lossy();
            !n.starts_with('.') && n.ends_with(".lean")
        })
        .count() as u64;
    let Some(max_directory) = limits.directory else {
        writeln!(
            out,
            "  ✗ 无法从 {} 读出 DirectoryFileLimit —— fail closed",
            limits.owner.display()
        )?;
        return Ok(false);
    };
    if !header_capacity_allows(lean_count, max_directory, false) {
        writeln!(
            out,
            "  ✗ {label}  <- 目录 {} 有 {lean_count} 个 .lean，超 SL-003 上限 {max_directory}(>{max_directory} 才违规)",
            parent.display()
        )?;
        return Ok(false);
    }
    let kind = GENERALITY
        .captures(lines[1])
        .map(|m| m[1].to_owned())
        .unwrap_or_else(|| "?".into());
    if kind == "G" {
        let violations = lower_imports(Path::new(&root), &source);
        if !violations.is_empty() {
            writeln!(
                out,
                "  ✗ {label}  <- SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:"
            )?;
            for (path, kind) in violations {
                writeln!(out, "      {} (generality: {kind})", path.display())?;
            }
            return Ok(false);
        }
    }
    writeln!(
        out,
        "  ✓ {label}  ({count} 行 / 目录 {lean_count} 文件 / generality: {kind} 地层合规)"
    )?;
    Ok(true)
}

fn selftest(limit: u64, out: &mut impl Write) -> Result<i32> {
    let temp = tempfile::tempdir()?;
    let base = temp.path();
    if !Command::new("git")
        .args(["init", "-q"])
        .arg(base)
        .status()?
        .success()
    {
        return Err("git init failed".into());
    }
    for folder in ["Blueprint/X/sub", "Library/Y", "D5/S3/Z/sub", "Problems"] {
        fs::create_dir_all(base.join(folder))?;
    }
    for n in 1..=5 {
        fs::write(base.join(format!("Blueprint/X/m{n}.scribe.cs")), [])?;
        fs::write(base.join(format!("Blueprint/X/m{n}.md")), [])?;
    }
    for n in 1..=limit {
        fs::write(base.join(format!("Library/Y/n{n}.md")), [])?;
        fs::write(base.join(format!("Problems/dossier-{n}.md")), [])?;
    }
    for n in 1..=3 {
        fs::write(base.join(format!("D5/S3/Z/a{n}.lean")), [])?;
    }
    fs::write(base.join("Problems/NotCanonical.md"), [])?;
    let absolute = base.join("Blueprint/X");
    let mut passed = true;
    for (label, dir, expected) in [
        ("Blueprint/X", Path::new("Blueprint/X"), "5/"),
        ("Library/Y", Path::new("Library/Y"), "不要往这里加文件"),
        ("D5/S3/Z", Path::new("D5/S3/Z"), "3/"),
        ("Problems", Path::new("Problems"), "1/"),
        ("绝对路径", absolute.as_path(), "5/"),
    ] {
        let mut result = Vec::new();
        directory(base, dir, limit, &mut result)?;
        let output = String::from_utf8(result)?;
        let line = output.lines().next().unwrap_or("");
        if line.contains(expected) {
            writeln!(out, "  ok   {label} -> {line}")?;
        } else {
            writeln!(out, "  FAIL {label} 期望含 [{expected}] 实得 [{line}]")?;
            passed = false;
        }
    }
    writeln!(
        out,
        "header-check --selftest: {}",
        if passed { "全部通过" } else { "有失败" }
    )?;
    Ok(i32::from(!passed))
}

pub fn run(args: &[OsString]) -> Result<i32> {
    let owner = std::env::current_exe()?
        .with_file_name("header-check")
        .join(OWNER);
    let limits = Capacity::read(owner);
    let mut out = io::stdout().lock();
    let dirs = args.first().is_some_and(|s| s == "--dirs");
    let paths = if dirs { &args[1..] } else { args };
    if paths.is_empty() {
        eprintln!(
            "usage: header-check.sh {}",
            if dirs {
                "--dirs <dir>..."
            } else {
                "<lean-file>..."
            }
        );
        return Ok(2);
    }
    let test = args.first().is_some_and(|s| s == "--selftest");
    if dirs || test {
        let Some(limit) = limits.directory else {
            writeln!(
                out,
                "  ✗ 无法从 {} 读出 DirectoryFileLimit —— fail closed",
                limits.owner.display()
            )?;
            return Ok(1);
        };
        if test {
            return selftest(limit, &mut out);
        }
        let mut valid = true;
        for path in paths {
            valid &= directory(Path::new("."), Path::new(path), limit, &mut out)?;
        }
        return Ok(i32::from(!valid));
    }
    let Some(lines) = limits.lines else {
        writeln!(
            out,
            "  ✗ 无法从 {} 读出唯一完整的 ArtifactHardLineLimit 数值声明 —— fail closed",
            limits.owner.display()
        )?;
        return Ok(1);
    };
    let mut valid = true;
    for path in paths {
        valid &= file(Path::new(path), &limits, lines, &mut out)?;
    }
    writeln!(
        out,
        "header-check: {}",
        if valid {
            "全部合规"
        } else {
            "有不合规项，**不要 deposit**"
        }
    )?;
    Ok(i32::from(!valid))
}
