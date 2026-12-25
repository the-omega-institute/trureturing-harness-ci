//! Pre-deposit checks for Lean module headers and filesystem capacity.
use regex_lite::Regex;
use std::collections::{HashSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use trureturing_ci_detect::Result;
use trureturing_ci_detect::policy::{header_capacity_allows, header_extent_allows};

const OWNER: &str = "tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs";
static LINE_LIMIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*internal[ \t]+const[ \t]+int[ \t]+ArtifactHardLineLimit[ \t]*=[ \t]*([0-9]+)[ \t]*;[ \t]*$").unwrap()
});
static DECLARATION: [&str; 5] = ["theorem", "def", "namespace", "lemma", "structure"];
static GENERALITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"generality: ([A-Za-z]+)").unwrap());
static DOSSIER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Problems/[a-z0-9]+(-[a-z0-9]+)*\.md$").unwrap());

// The line declaration must occur exactly once. The directory check uses
// the first assignment, and file mode reads it again after Git and enumeration.
fn artifact_limit(owner: &Path) -> Option<String> {
    let text = fs::read_to_string(owner).ok()?;
    let mut lines = LINE_LIMIT.captures_iter(&text);
    let first = lines.next()?[1].to_owned();
    lines.next().is_none().then_some(first)
}

fn byte_locale() -> bool {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|v| !v.is_empty());
    matches!(locale.as_deref(), None | Some("C" | "POSIX"))
}

fn directory_limits(owner: &Path) -> io::Result<Vec<String>> {
    let bytes = fs::read(owner)?;
    // The directory declaration follows the installed POSIX space class.
    let c_locale = byte_locale();
    let whitespace = |c: char| match c {
        ' ' | '\t' | '\r' | '\u{b}' | '\u{c}' => true,
        '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}' => false,
        _ => !c_locale && c.is_whitespace(),
    };
    Ok(String::from_utf8_lossy(&bytes)
        .lines()
        .flat_map(|line| {
            line.split("DirectoryFileLimit")
                .skip(1)
                .filter_map(|suffix| {
                    let digits = suffix
                        .trim_start_matches(whitespace)
                        .strip_prefix('=')?
                        .trim_start_matches(whitespace);
                    let end = digits.bytes().take_while(u8::is_ascii_digit).count();
                    (end > 0).then(|| digits[..end].to_owned())
                })
        })
        .collect())
}

fn directory_limit(owner: &Path) -> Option<u64> {
    // An invalid first value must never select a later assignment.
    directory_limits(owner).ok()?.first()?.parse().ok()
}

fn git_path(dir: &Path, option: &str) -> Option<OsString> {
    let result = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", option])
        .output()
        .ok()?;
    if !result.status.success() {
        return None;
    }
    let mut path = result.stdout;
    while path.last() == Some(&b'\n') {
        path.pop();
    }
    Some(OsString::from_vec(path))
}

fn occupies_capacity(path: &str) -> bool {
    !matches!(path, "lake-manifest.json" | "Meta/BACKFILL.yaml")
        && !path.starts_with("docs/develop/")
        && !path.starts_with("Golden/Frozen/state/")
        && !(path.starts_with("Blueprint/") && path.ends_with(".md"))
        && !DOSSIER.is_match(path)
}

// The published listing commands suppress enumeration diagnostics and
// count only the entries emitted before an error. Keep that behavior for
// both the reservation count and the existing module's directory count.
fn listed_entries(path: &Path) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(io::Result::ok)
}

fn directory<W: Write>(cwd: &Path, name: &Path, limit: u64, out: &mut W) -> io::Result<bool> {
    let path = cwd.join(name);
    let label = name.display();
    if !path.is_dir() {
        writeln!(out, "  · {label}  <- 目录不存在(新建桶),余量 {limit}")?;
        return Ok(true);
    }
    let prefix = git_path(&path, "--show-prefix").unwrap_or_default();
    let prefix = prefix.to_string_lossy();
    let mut count = 0;
    // The directory walk does not follow a command-line symlink. Its
    // original line-oriented listing also splits filenames containing LF.
    if !path.is_symlink() {
        for entry in listed_entries(&path) {
            if !entry.file_type()?.is_file() {
                continue;
            }
            for part in entry.file_name().to_string_lossy().split('\n') {
                count += u64::from(occupies_capacity(&format!("{prefix}{part}")));
            }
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

fn space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

// The import reader uses universal newlines, unlike the physical SL-003
// line count. Keep module spelling in the queue, even for repeated dots.
fn import_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| line.split('\r'))
}

fn imports(text: &str) -> impl Iterator<Item = String> + '_ {
    import_lines(text)
        .take_while(|line| !DECLARATION.iter().any(|prefix| line.starts_with(prefix)))
        .filter_map(|line| {
            let tail = line.strip_prefix("import")?;
            let module = tail.trim_start_matches(space);
            if tail.len() == module.len() || !module.starts_with("D5.") {
                return None;
            }
            let end = module
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_'))
                .count();
            (end > 3).then(|| module[..end].replace('.', "/") + ".lean")
        })
}

fn import_kind(line: &str) -> Option<&str> {
    line.split("generality:").skip(1).find_map(|tail| {
        let kind = tail.trim_start_matches(space);
        let end = kind.bytes().take_while(u8::is_ascii_alphabetic).count();
        (end > 0).then_some(&kind[..end])
    })
}

fn lower_imports(repo: &Path, source: &str) -> Vec<(PathBuf, String)> {
    let mut pending: VecDeque<_> = imports(source).collect();
    let mut visited = HashSet::new();
    let mut violations = Vec::new();
    while let Some(module) = pending.pop_front() {
        if !visited.insert(module.clone()) {
            continue;
        }
        let path: PathBuf = Path::new(&module).components().collect();
        let Ok(data) = fs::read(repo.join(&path)) else {
            continue;
        };
        let text = String::from_utf8_lossy(&data);
        if let Some(kind @ ("I" | "E")) = import_lines(&text).nth(1).and_then(import_kind) {
            violations.push((path, kind.to_owned()));
        }
        pending.extend(imports(&text));
    }
    violations
}

fn listing_lines(name: &Path) -> u64 {
    1 + name
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .filter(|&&b| b == b'\n')
        .count() as u64
}

// Count the lines in the single-column expansion of DIR/*.lean. With
// multiple arguments, directory operands have a label and a separator.
fn lean_entries(dir: &Path) -> u64 {
    let mut files = 0;
    let mut directories = Vec::new();
    for entry in listed_entries(dir) {
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.starts_with(b".") || !bytes.ends_with(b".lean") {
            continue;
        }
        if entry.path().is_dir() {
            directories.push(entry.path());
        } else {
            files += listing_lines(&entry.path());
        }
    }
    let labelled = files != 0 || directories.len() > 1;
    let mut count = files;
    for subdir in directories {
        if labelled {
            count += listing_lines(&subdir) + u64::from(count > 0);
        }
        for entry in listed_entries(&subdir) {
            let name = entry.file_name();
            if !name.as_encoded_bytes().starts_with(b".") {
                count += listing_lines(Path::new(&name));
            }
        }
    }
    count
}

// GNU multibyte slicing accepts minimally encoded values above U+10FFFF.
// This rule belongs only to preview length. Never use it to decode a module.
fn preview_width(bytes: &[u8]) -> usize {
    let width = bytes[0].leading_ones() as usize;
    if !(2..=6).contains(&width) || width > bytes.len() {
        return 1;
    }
    let unit = &bytes[..width];
    if std::str::from_utf8(unit).is_ok() {
        return width;
    }
    #[cfg(target_env = "gnu")]
    if matches!(
        unit,
        [0xf4..=0xf7, ..]
            | [0xf8, 0x88..=0xbf, ..]
            | [0xf9..=0xfb, ..]
            | [0xfc, 0x84..=0xbf, ..]
            | [0xfd, ..]
    ) && unit[1..].iter().all(|b| b & 0xc0 == 0x80)
    {
        return width;
    }
    1
}

// Count at most sixty positions without transcoding invalid input.
fn preview(line: &[u8]) -> &[u8] {
    if byte_locale() {
        return &line[..line.len().min(60)];
    }
    let mut end = 0;
    for _ in 0..60 {
        if end == line.len() {
            break;
        }
        end += preview_width(&line[end..]);
    }
    &line[..end]
}

// The installed first-line substitution drops NULs before both the
// prefix check and the preview. Its source label is a compatibility string.
fn first_line<'a>(data: &'a [u8], owner: &Path) -> std::borrow::Cow<'a, [u8]> {
    let raw = data.split(|&b| b == b'\n').next().unwrap_or_default();
    if !raw.contains(&0) {
        return raw.into();
    }
    if cfg!(target_env = "gnu") {
        let script = owner
            .ancestors()
            .nth(3)
            .expect("installed tools directory")
            .join("scripts/agent/header-check.sh");
        eprintln!(
            "{}: line 169: warning: command substitution: ignored null byte in input",
            script.display()
        );
    }
    raw.iter()
        .copied()
        .filter(|&b| b != 0)
        .collect::<Vec<_>>()
        .into()
}

fn file(
    name: &Path,
    owner: &Path,
    line_limit: &str,
    max_lines: u64,
    out: &mut impl Write,
) -> io::Result<bool> {
    let label = name.display();
    if !name.is_file() {
        writeln!(out, "  ✗ {label}  <- 文件不存在")?;
        return Ok(false);
    }
    let data = fs::read(name).unwrap_or_else(|err| {
        let detail = err.to_string();
        eprintln!(
            "head: cannot open '{label}' for reading: {}",
            detail.split(" (os error").next().unwrap_or(&detail)
        );
        Vec::new()
    });
    let source = String::from_utf8_lossy(&data);
    let lines: Vec<_> = source.split_terminator('\n').collect();
    let first = first_line(&data, owner);
    if !first.starts_with(b"/- GID: ") {
        write!(out, "  ✗ {label}  <- 首行不是 '/- GID: …'，实为: ")?;
        out.write_all(preview(&first))?;
        writeln!(out)?;
        return Ok(false);
    }
    if data.contains(&0) {
        if source.contains(" -/") {
            eprintln!("grep: {label}: binary file matches");
        }
        writeln!(out, "  ✗ {label}  <- 头部块没有 ' -/' 收尾")?;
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
            for line in source.split_inclusive('\n').take(end) {
                write!(out, "      | {line}")?;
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
            "  ✗ {label}  <- {count} 行，超 SL-003 硬线 {line_limit}(判据 >{line_limit};按 C# CountArtifactLines 口径)"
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
    let lean_count = lean_entries(parent);
    let Some(max_directory) = directory_limit(owner) else {
        writeln!(
            out,
            "  ✗ 无法从 {} 读出 DirectoryFileLimit —— fail closed",
            owner.display()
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
    let kinds = GENERALITY
        .captures_iter(lines[1])
        .map(|m| m[1].to_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let kind = if kinds.is_empty() { "?" } else { &kinds };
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

// The published fixture reports the read error once and a range error
// for each of the two loops. Preserve the GNU diagnostic format even though
// both operations now run in process. Captured values contain digits only.
fn fixture_limit(owner: &Path) -> u64 {
    let values = directory_limits(owner).unwrap_or_else(|error| {
        #[cfg(target_env = "gnu")]
        {
            let message = error.to_string();
            let reason = message.split(" (os error").next().unwrap_or(&message);
            eprintln!("grep: {}: {reason}", owner.display());
        }
        #[cfg(not(target_env = "gnu"))]
        let _ = error;
        Vec::new()
    });
    if let [limit] = values.as_slice() {
        return limit.parse().unwrap_or_default();
    }
    #[cfg(target_env = "gnu")]
    {
        let argument = if values.is_empty() {
            "''".to_string()
        } else {
            format!("$'{}'", values.join("\\n"))
        };
        for _ in 0..2 {
            eprintln!("seq: invalid floating point argument: {argument}");
            eprintln!("Try 'seq --help' for more information.");
        }
    }
    0
}

fn selftest(owner: &Path, out: &mut impl Write) -> Result<i32> {
    let temp = tempfile::tempdir()?;
    let base = temp.path();
    // As in the installed probe, the five observations decide success.
    let _init = Command::new("git")
        .args(["init", "-q"])
        .arg(base)
        .status()?;
    let limit = fixture_limit(owner);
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
        if let Some(current) = directory_limit(owner) {
            directory(base, dir, current, &mut result)?;
        } else {
            writeln!(
                result,
                "  ✗ 无法从 {} 读出 DirectoryFileLimit —— fail closed",
                owner.display()
            )?;
        }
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

fn run(args: &[OsString]) -> Result<i32> {
    let owner = std::env::current_exe()?
        .with_file_name("header-check")
        .join(OWNER);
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
    if test {
        return selftest(&owner, &mut out);
    }
    if dirs {
        let Some(limit) = directory_limit(&owner) else {
            writeln!(
                out,
                "  ✗ 无法从 {} 读出 DirectoryFileLimit —— fail closed",
                owner.display()
            )?;
            return Ok(1);
        };
        let mut valid = true;
        for path in paths {
            valid &= directory(Path::new("."), Path::new(path), limit, &mut out)?;
        }
        return Ok(i32::from(!valid));
    }
    let line_limit = artifact_limit(&owner);
    let Some((label, lines)) = line_limit
        .as_ref()
        .and_then(|n| n.parse::<u64>().ok().map(|value| (n, value)))
    else {
        writeln!(
            out,
            "  ✗ 无法从 {} 读出唯一完整的 ArtifactHardLineLimit 数值声明 —— fail closed",
            owner.display()
        )?;
        return Ok(1);
    };
    let mut valid = true;
    for path in paths {
        valid &= file(Path::new(path), &owner, label, lines, &mut out)?;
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

fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("header-check")) {
        eprintln!("usage: trureturing-admission header-check <lean-file>...");
        std::process::exit(2);
    }
    std::process::exit(run(&args.collect::<Vec<_>>()).unwrap_or_else(|error| {
        eprintln!("INFRASTRUCTURE_FAILURE header-check: {error}");
        2
    }));
}
