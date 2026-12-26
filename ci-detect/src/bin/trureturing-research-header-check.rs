use std::{
    collections::{HashSet, VecDeque},
    env,
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use trureturing_ci_detect::policy::header::{self, Header, Import};

const HARD: &str = "artifact-hard-line-limit";
const LIMIT: &str = "directory-admission-limit";

// Read exactly one positive decimal from the installation, never the caller's tree.
fn limit(name: &str) -> Result<usize, String> {
    let path = env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(name);
    let value = fs::read_to_string(&path).ok().and_then(|text| {
        let digits = text.strip_suffix('\n').unwrap_or(&text);
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse::<usize>().ok().filter(|n| *n != 0)
    });
    value.ok_or_else(|| {
        let field = if name == HARD {
            "唯一完整的 ArtifactHardLineLimit 数值声明"
        } else {
            " DirectoryFileLimit"
        };
        format!("  ✗ 无法从 {} 读出{field} —— fail closed", path.display())
    })
}

fn git_root(dir: &Path) -> Option<PathBuf> {
    let answer = Command::new("git")
        .current_dir(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !answer.status.success() {
        return None;
    }
    let root = Path::new(std::ffi::OsStr::from_bytes(
        answer.stdout.strip_suffix(b"\n")?,
    ));
    root.is_absolute().then(|| root.to_owned())
}

fn explicit_checkout() -> bool {
    ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"]
        .iter()
        .any(|name| env::var_os(name).is_some())
}

// A broken .git entry can also produce Git's ordinary discovery miss.
// Only absence is conclusive. Keep symlinks and linked-worktree files visible.
fn checkout_marker(dir: &Path) -> io::Result<Option<&Path>> {
    for parent in dir.ancestors() {
        match fs::symlink_metadata(parent.join(".git")) {
            Ok(_) => return Ok(Some(parent)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

// GIT_DIR alone makes Git default to its current directory as the worktree.
// Resolve all overrides in the caller's context before locating a target.
fn caller_location(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let root = git_root(Path::new("."))?.canonicalize().ok()?;
    let target = dir.canonicalize().ok()?;
    let marker = checkout_marker(&target)
        .ok()?
        .map(|path| path.as_os_str().as_bytes());
    let raw = target.as_os_str().as_bytes();
    let start = header::relative_start(root.as_os_str().as_bytes(), raw, marker)?;
    Some((root, OsString::from_vec(raw[start..].to_vec()).into()))
}

fn worktree_root(dir: &Path) -> Option<PathBuf> {
    if explicit_checkout() {
        caller_location(dir).map(|(root, _)| root)
    } else {
        git_root(dir)
    }
}

fn excluded(path: &Path) -> bool {
    let raw = path.as_os_str().as_bytes();
    if raw.starts_with(b"docs/develop/")
        || raw == b"lake-manifest.json"
        || raw == b"Meta/BACKFILL.yaml"
        || raw.starts_with(b"Golden/Frozen/state/")
        || (raw.starts_with(b"Blueprint/") && raw.ends_with(b".md"))
    {
        return true;
    }
    raw.strip_prefix(b"Problems/")
        .and_then(|p| p.strip_suffix(b".md"))
        .is_some_and(|slug| {
            slug.split(|b| *b == b'-').all(|part| {
                !part.is_empty()
                    && part
                        .iter()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        })
}

fn count_files(dir: &Path, prefix: Option<&Path>) -> io::Result<usize> {
    let mut count = 0;
    for item in fs::read_dir(dir)? {
        let entry = item?;
        let name = entry.file_name();
        let counted = match prefix {
            Some(repo_dir) => entry.file_type()?.is_file() && !excluded(&repo_dir.join(name)),
            None => !name.as_bytes().starts_with(b".") && name.as_bytes().ends_with(b".lean"),
        };
        if counted {
            count += 1;
        }
    }
    Ok(count)
}

fn outside_checkout(dir: &Path) -> bool {
    dir.canonicalize()
        .is_ok_and(|path| matches!(checkout_marker(&path), Ok(None)))
}

fn directory_prefix(dir: &Path) -> Option<PathBuf> {
    use header::DirectoryPrefix;
    if explicit_checkout() {
        return caller_location(dir).map(|(_, prefix)| prefix);
    }
    let answer = Command::new("git")
        .current_dir(dir)
        .env("LC_ALL", "C")
        .args(["rev-parse", "--is-inside-work-tree", "--show-prefix"])
        .output()
        .ok()?;
    // Git emits a second LF even at the root. A prefix may itself contain
    // newlines and non-UTF-8 bytes, so remove only the framing bytes.
    let prefix = answer
        .stdout
        .strip_prefix(b"true\n")
        .and_then(|raw| raw.strip_suffix(b"\n"))
        .filter(|raw| {
            raw.is_empty()
                || raw
                    .strip_suffix(b"/")
                    .is_some_and(|path| path.split(|b| *b == b'/').all(header::prefix_component))
        });
    // Git distinguishes reaching the root from stopping at a mount point.
    let outside = answer.stderr
        == b"fatal: not a git repository (or any of the parent directories): .git\n"
        || (answer
            .stderr
            .starts_with(b"fatal: not a git repository (or any parent up to mount point /")
            && answer.stderr.ends_with(
                b")\nStopping at filesystem boundary (GIT_DISCOVERY_ACROSS_FILESYSTEM not set).\n",
            ));
    match header::directory_prefix(
        answer.status.code().unwrap_or(-1),
        prefix.is_some(),
        answer.stdout.is_empty(),
        outside,
        answer.stdout.is_empty() && outside_checkout(dir),
    ) {
        DirectoryPrefix::Worktree => Some(OsString::from_vec(prefix?.to_vec()).into()),
        DirectoryPrefix::Outside => Some(PathBuf::new()),
        DirectoryPrefix::Refuse => None,
    }
}

fn check_directory(dir: &Path, max: usize) -> Result<(), String> {
    let d = dir.display();
    if !dir.is_dir() {
        println!("  · {d}  <- 目录不存在(新建桶),余量 {max}");
        return Ok(());
    }
    let prefix = directory_prefix(dir)
        .ok_or_else(|| format!("  ✗ {d}  <- git rev-parse --show-prefix failed"))?;
    let n = count_files(dir, Some(&prefix)).map_err(|e| format!("  ✗ {d}  <- {e}"))?;
    if header::exceeds(n, max, true) {
        return Err(format!(
            "  ✗ {d}  有 {n} 项,已达/超 SL-003 准入上限 {max} —— **不要往这里加文件**\n      → 正解:改用有余量的已注册域,或按第 4.8 条 裂子桶\n        (但裂子桶要先验 FILEMAP 是否收:例如 Library 的 pattern 是\n         \"Library/*/*.md\" 恰两段,三段路径不匹配任何 pattern,该桶不能裂)"
        ));
    }
    println!("  ✓ {d}  {n}/{max}  余量 {}", max - n);
    Ok(())
}

// The root uses a literal space after the colon. Imported headers accept whitespace.
fn generality(line: &str, root: bool) -> String {
    let mut matches = line
        .match_indices("generality:")
        .filter_map(|(start, key)| {
            let rest = &line[start + key.len()..];
            let value = if root {
                rest.strip_prefix(' ')?
            } else {
                rest.trim_start_matches(header::separator)
            };
            let word = value.split(|c: char| !c.is_ascii_alphabetic()).next()?;
            (!word.is_empty()).then_some(word)
        });
    if root {
        matches.collect::<Vec<_>>().join("\n")
    } else {
        matches.next().unwrap_or_default().to_owned()
    }
}

fn imports(line: &[u8], queue: &mut VecDeque<String>) -> io::Result<bool> {
    // Only the first UTF-8 chunk can contain the start of the module.
    // Its error boundary is distinct from a decoded token terminator.
    if let Some(rest) = line.strip_prefix(b"import")
        && let Some(chunk) = rest.utf8_chunks().next()
        && chunk.valid().starts_with(header::separator)
    {
        let text = chunk.valid().trim_start_matches(header::separator);
        match header::import_token(text.as_bytes(), !chunk.invalid().is_empty()) {
            Import::Skip => {}
            Import::Damaged => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid UTF-8 in root import",
                ));
            }
            Import::Follow(end) => {
                queue.push_back(format!("{}.lean", text[..end].replace('.', "/")));
            }
        }
    }
    Ok(!["theorem", "def", "namespace", "lemma", "structure"]
        .iter()
        .any(|s| line.starts_with(s.as_bytes())))
}

// Import discovery uses universal newlines, independently of the LF-only line budget.
fn scan<R: BufRead>(input: R, queue: &mut VecDeque<String>) -> io::Result<String> {
    let mut layer = String::new();
    let mut importing = true;
    let mut index = 0;
    for line in input.lines() {
        let line = line?;
        for part in line.split('\r') {
            if index == 1 {
                layer = generality(part, false);
            }
            importing = importing && imports(part.as_bytes(), queue)?;
            if !importing && index >= 1 {
                return Ok(layer);
            }
            index += 1;
        }
    }
    Ok(layer)
}

// Unlike imported files, the root tolerates undecodable bytes outside imports.
// Empty parts at CRLF boundaries do not affect import discovery.
fn scan_root(data: &[u8], queue: &mut VecDeque<String>) -> io::Result<()> {
    for line in data.split(|&b| matches!(b, b'\r' | b'\n')) {
        if !imports(line, queue)? {
            break;
        }
    }
    Ok(())
}

fn closure(repo: &Path, data: &[u8], general: bool, bad: &mut Vec<String>) -> io::Result<()> {
    if !general {
        return Ok(());
    }
    let mut queue = VecDeque::new();
    // Finish the earlier edges even if the next root token is damaged.
    let root_result = scan_root(data, &mut queue);
    let mut seen = HashSet::new();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let file = match fs::File::open(repo.join(&path)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            other => other?,
        };
        let layer = scan(BufReader::new(file), &mut queue)?;
        if header::forbidden(general, layer == "I", layer == "E") {
            bad.push(format!("      {path} (generality: {layer})"));
        }
    }
    root_result
}

// Inspect the original LF-delimited bytes before lossy decoding. A suppressed
// match can precede a printable closing line. Only the first visible line counts.
fn closing_marker(data: &[u8]) -> (usize, bool) {
    let nul = header::first_nul(data);
    let mut offset = 0;
    let mut binary = false;
    for (i, line) in data.split_inclusive(|&b| b == b'\n').enumerate() {
        offset += line.len();
        if header::has_marker(line) {
            if header::visible(offset - 1, nul, str::from_utf8(line).is_ok()) {
                return (i + 1, binary);
            }
            binary = true;
        }
    }
    (0, binary)
}

fn check_file(file: &Path, hard: usize) -> Result<(), String> {
    let f = file.display();
    let fail = |reason: &str| format!("  ✗ {f}  <- {reason}");
    if !file.is_file() {
        return Err(fail("文件不存在"));
    }
    let data =
        fs::read(file).map_err(|_| fail("无法按 C# CountArtifactLines 口径计数 —— fail closed"))?;
    let text = String::from_utf8_lossy(&data);
    let lines = || text.split('\n');
    // Shell command substitution drops NULs from the first-line preview.
    let first = lines().next().unwrap_or_default().replace('\0', "");
    let gid = first.starts_with("/- GID: ");
    let (end, binary) = closing_marker(&data);
    if header::binary_notice(gid, binary) {
        let _ = writeln!(io::stderr().lock(), "grep: {f}: binary file matches");
    }
    let utility = lines()
        .nth(5)
        .is_some_and(|s| s.starts_with("   utility: "));
    let missing: Vec<_> = ["generality", "mirror-B", "mirror-E", "anchors", "digest"]
        .into_iter()
        .filter(|key| {
            let prefix = format!("   {key}:");
            !lines().any(|s| s.starts_with(&prefix))
        })
        .collect();
    match header::diagnose(gid, end, utility, missing.is_empty()) {
        Header::FirstLine => {
            return Err(fail(&format!(
                "首行不是 '/- GID: …'，实为: {}",
                first.chars().take(60).collect::<String>()
            )));
        }
        Header::Unclosed => return Err(fail("头部块没有 ' -/' 收尾")),
        Header::Length => {
            let mut msg = fail(&format!("头部 {end} 行（应为 6，或含 utility 的 7）"));
            for s in lines().take(end) {
                msg.push_str("\n      | ");
                msg.push_str(s);
            }
            return Err(msg);
        }
        Header::Utility => return Err(fail("7 行头部的第 6 行必须是 '   utility: '")),
        Header::Keys => {
            return Err(missing
                .iter()
                .map(|k| fail(&format!("头部缺键 '{k}:'")))
                .collect::<Vec<_>>()
                .join("\n"));
        }
        Header::Valid => {}
    }
    let n = header::artifact_lines(&data);
    if header::exceeds(n, hard, false) {
        return Err(fail(&format!(
            "{n} 行，超 SL-003 硬线 {hard}(判据 >{hard};按 C# CountArtifactLines 口径)"
        )));
    }

    let dir = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let d = dir.display();
    let repo = worktree_root(dir)
        .ok_or_else(|| {
            fail(&format!(
                "该路径不在任何 git 工作树里({d}),目录容量判据无意义。\n      → 正解:在检出该分支的 worktree 里跑,别 `git show > /tmp/x.lean` 再喂进来。"
            ))
        })?;
    let count = count_files(dir, None).map_err(|e| fail(&e.to_string()))?;
    let max = limit(LIMIT)?;
    if header::exceeds(count, max, false) {
        return Err(fail(&format!(
            "目录 {d} 有 {count} 个 .lean，超 SL-003 上限 {max}(>{max} 才违规)"
        )));
    }
    let layer = generality(lines().nth(1).unwrap_or_default(), true);
    let mut violations = Vec::new();
    if let Err(error) = closure(&repo, &data, layer == "G", &mut violations) {
        if violations.is_empty() {
            return Err(fail(&format!("SL-010: {error}")));
        }
        violations.push(format!("      SL-010: {error}"));
    }
    if !violations.is_empty() {
        return Err(fail(&format!(
            "SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n{}",
            violations.join("\n")
        )));
    }
    let layer = if layer.is_empty() { "?" } else { &layer };
    println!("  ✓ {f}  ({n} 行 / 目录 {count} 文件 / generality: {layer} 地层合规)");
    Ok(())
}

fn selftest() -> io::Result<u8> {
    let max = limit(LIMIT).map_err(io::Error::other)?;
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    // Do not let a hook's GIT_DIR or GIT_WORK_TREE redirect init or prefix lookup.
    let isolated = |program: &Path| {
        let mut command = Command::new(program);
        command
            .current_dir(&root)
            .env_clear()
            .env("PATH", env::var_os("PATH").unwrap_or_default())
            .env("TMPDIR", &root);
        command
    };
    let init = isolated(Path::new("git"))
        .args(["init", "-q", "."])
        .output()?;
    if !init.status.success() {
        return Err(io::Error::other(format!(
            "git init: {} {}",
            init.status,
            String::from_utf8_lossy(&init.stderr).trim_end()
        )));
    }
    for dir in ["Blueprint/X/sub", "Library/Y", "D5/S3/Z/sub", "Problems"] {
        fs::create_dir_all(root.join(dir))?;
    }
    for i in 1..=5 {
        fs::write(root.join(format!("Blueprint/X/m{i}.scribe.cs")), [])?;
        fs::write(root.join(format!("Blueprint/X/m{i}.md")), [])?;
    }
    for i in 1..=max {
        fs::write(root.join(format!("Library/Y/n{i}.md")), [])?;
        fs::write(root.join(format!("Problems/dossier-{i}.md")), [])?;
    }
    fs::write(root.join("Problems/NotCanonical.md"), [])?;
    for i in 1..=3 {
        fs::write(root.join(format!("D5/S3/Z/a{i}.lean")), [])?;
    }

    let binary = env::current_exe()?;
    let mut code = 0;
    for (dir, want, full) in [
        (PathBuf::from("Blueprint/X"), "5/", false),
        (PathBuf::from("Library/Y"), "不要往这里加文件", true),
        (PathBuf::from("D5/S3/Z"), "3/", false),
        (PathBuf::from("Problems"), "1/", false),
        (root.join("Blueprint/X"), "5/", false),
    ] {
        let label = if dir.is_absolute() {
            "绝对路径"
        } else {
            &dir.to_string_lossy()
        };
        let out = isolated(&binary)
            .args(["header-check", "--dirs"])
            .arg(&dir)
            .output()?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let got = stdout.lines().next().unwrap_or_default();
        let matches = if full {
            got.contains(want)
        } else {
            // The absolute path itself can contain a fragment such as "5/".
            got.contains(&format!("  {want}{max}  "))
        };
        let passed = header::selftest_passes(full, out.status.code().unwrap_or(-1), matches);
        code = header::batch_exit(code, passed);
        if passed {
            println!("  ok   {label} -> {got}");
        } else {
            println!("  FAIL {label} 期望含 [{want}] 实得 [{got}]");
        }
    }
    temp.close()?;
    Ok(code)
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).peekable();
    if args.next().as_deref() != Some("header-check".as_ref()) {
        eprintln!("usage: trureturing-admission header-check <lean-file>...");
        return ExitCode::from(2);
    }
    if args.next_if(|a| a == "--selftest").is_some() {
        let code = selftest().unwrap_or_else(|error| {
            println!("  FAIL {error}");
            1
        });
        let summary = if code == 0 {
            "全部通过"
        } else {
            "有失败"
        };
        println!("header-check --selftest: {summary}");
        return ExitCode::from(code);
    }
    let dirs = args.next_if(|a| a == "--dirs").is_some();
    if args.peek().is_none() {
        if dirs {
            eprintln!("usage: header-check.sh --dirs <dir>...");
        } else {
            eprintln!("usage: header-check.sh <lean-file>...");
        }
        return ExitCode::from(2);
    }
    let max = match limit(if dirs { LIMIT } else { HARD }) {
        Ok(n) => n,
        Err(e) => {
            println!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let check = if dirs { check_directory } else { check_file };
    let mut code = 0;
    for arg in args {
        let result = check(Path::new(&arg), max);
        code = header::batch_exit(code, result.is_ok());
        if let Err(e) = result {
            println!("{e}");
        }
    }
    if !dirs {
        if code == 0 {
            println!("header-check: 全部合规");
        } else {
            println!("header-check: 有不合规项，**不要 deposit**");
        }
    }
    ExitCode::from(code)
}
