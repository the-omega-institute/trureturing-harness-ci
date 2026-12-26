//! Exercise the public CLI with the released rule files. Only Git is mocked.
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::{env, fs};

const HARD: &str = "artifact-hard-line-limit";
const LIMIT: &str = "directory-admission-limit";
const FILE: &str = "D5/With space/X.lean";
const OK: &str = "header-check: 全部合规\n";
const BAD: &str = "header-check: 有不合规项，**不要 deposit**\n";
const HEADER: &str = "/- GID: D5/With space/X\n   generality: G\n   mirror-B: b\n   mirror-E: e\n   anchors: []\n   digest: x -/\n";

fn mock_git() {
    let cwd = env::current_dir().unwrap();
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let root = match env::var_os("MOCK_ROOT") {
        Some(root) => PathBuf::from(root),
        None => {
            // The selftest starts a private repository, even when run inside a Git hook.
            let root = env::temp_dir();
            assert!(env::var_os("GIT_DIR").is_none());
            assert!(env::var_os("GIT_WORK_TREE").is_none());
            if args == ["init", "-q", "."] {
                assert_eq!(cwd, root);
                if root.parent().unwrap().join("bad-init").exists() {
                    eprintln!("init refused");
                    exit(128);
                }
                fs::create_dir(".git").unwrap();
                return;
            }
            assert!(root.join(".git").is_dir());
            if cwd == root.join("Problems") && root.parent().unwrap().join("bad-prefix").exists() {
                exit(128);
            }
            root
        }
    };
    let relative = cwd.strip_prefix(&root).unwrap();
    if root.join("outside").exists() {
        eprintln!("not a worktree");
        exit(128);
    }
    match args.as_slice() {
        ["rev-parse", "--show-toplevel"] => println!("{}", root.display()),
        ["rev-parse", "--show-prefix"] => {
            if relative.as_os_str().is_empty() {
                println!();
            } else {
                println!("{}/", relative.display());
            }
        }
        _ => panic!("unexpected git {args:?}"),
    }
}

struct Fixture {
    root: PathBuf,
    bin: PathBuf,
}

impl Fixture {
    fn write(&self, path: &str, contents: &str) {
        let file = self.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, contents).unwrap();
    }

    fn run(&self, args: &[&str], code: i32, out: &str, err: &str) {
        let result = Command::new(&self.bin)
            .current_dir(&self.root)
            .env_clear()
            .env("PATH", &self.root)
            .env("MOCK_ROOT", &self.root)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{args:?}: {result:?}");
        assert_eq!(String::from_utf8(result.stdout).unwrap(), out, "{args:?}");
        assert_eq!(String::from_utf8(result.stderr).unwrap(), err, "{args:?}");
    }

    fn files(&self, paths: &[&str], code: i32, body: &str) {
        let mut args = vec!["header-check"];
        args.extend_from_slice(paths);
        let summary = if code == 0 { OK } else { BAD };
        self.run(&args, code, &format!("{body}{summary}"), "");
    }

    fn pass(&self, lines: usize, count: usize, layer: &str) {
        self.files(
            &[FILE],
            0,
            &format!(
                "  ✓ {FILE}  ({lines} 行 / 目录 {count} 文件 / generality: {layer} 地层合规)\n"
            ),
        );
    }

    fn reject(&self, reason: &str) {
        self.files(&[FILE], 1, &format!("  ✗ {FILE}  <- {reason}\n"));
    }
}

fn headers(f: &Fixture) {
    f.run(
        &[],
        2,
        "",
        "usage: trureturing-admission header-check <lean-file>...\n",
    );
    f.run(
        &["header-check"],
        2,
        "",
        "usage: header-check.sh <lean-file>...\n",
    );
    f.run(
        &["header-check", "--dirs"],
        2,
        "",
        "usage: header-check.sh --dirs <dir>...\n",
    );
    f.reject("文件不存在");
    f.write(FILE, &"文".repeat(63));
    f.reject(&format!("首行不是 '/- GID: …'，实为: {}", "文".repeat(60)));
    f.write(FILE, "/- GID: X\n-/\n");
    f.reject("头部块没有 ' -/' 收尾");
    f.write(FILE, "/- GID: X\nunexpected -/\n\n\n\nanother -/\n");
    f.reject("头部 2 行（应为 6，或含 utility 的 7）\n      | /- GID: X\n      | unexpected -/");
    let seven = HEADER.replace("   digest:", "   utility: none\n   digest:");
    f.write(
        FILE,
        &seven
            .replace("utility: ", "utility:")
            .replace("anchors", "other"),
    );
    f.reject("7 行头部的第 6 行必须是 '   utility: '");
    f.write(FILE, &seven);
    f.pass(7, 1, "G");
    f.write(
        FILE,
        &HEADER
            .replace("mirror-B", "other")
            .replace("digest", "other"),
    );
    f.reject(&format!(
        "头部缺键 'mirror-B:'\n  ✗ {FILE}  <- 头部缺键 'digest:'"
    ));
    f.write(
        FILE,
        &format!("{}   anchors:\n", HEADER.replace("anchors", "other")),
    );
    f.pass(7, 1, "G");
    f.write(FILE, &HEADER.replace("generality: G", "generality:  G"));
    f.pass(6, 1, "?");
    f.write(FILE, HEADER);
    let pass = format!("  ✓ {FILE}  (6 行 / 目录 1 文件 / generality: G 地层合规)\n");
    f.files(
        &["missing", FILE],
        1,
        &format!("  ✗ missing  <- 文件不存在\n{pass}"),
    );
    f.write("Subject.lean", HEADER);
    f.files(
        &["Subject.lean"],
        0,
        "  ✓ Subject.lean  (6 行 / 目录 1 文件 / generality: G 地层合规)\n",
    );
    let absolute = f.root.join(FILE);
    f.files(
        &[absolute.to_str().unwrap()],
        0,
        &pass.replace(FILE, absolute.to_str().unwrap()),
    );
    println!("usage, header priority, multiple findings and sticky batch rejection passed");
}

fn separators(f: &Fixture) {
    let blocked =
        "SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n      D5/B.lean (generality: I)";
    // Compare all scalar values to the Unicode property plus the four separators.
    let mut positive = vec![String::from("\t\x1f \u{a0}")];
    for c in char::MIN..=char::MAX {
        let expected = c.is_whitespace() || matches!(c, '\x1c'..='\x1f');
        assert_eq!(
            trureturing_ci_detect::policy::header::separator(c),
            expected,
            "{c:?}"
        );
        // CR and LF end the logical line before either expression runs.
        if expected && !matches!(c, '\r' | '\n') {
            positive.push(c.to_string());
        }
    }
    for s in positive {
        f.write("D5/B.lean", "b\ngenerality: I\n");
        f.write(FILE, &format!("{HEADER}import{s}D5.B\n"));
        f.reject(blocked);
        f.write(FILE, &format!("{HEADER}import D5.B\n"));
        f.write("D5/B.lean", &format!("b\r\ngenerality:{s}I\r\n"));
        f.reject(blocked);
    }
    for s in ["\x1b", "\u{180e}", "\u{200b}", "\u{feff}", "\r", "\n"] {
        f.write("D5/B.lean", "b\ngenerality: I\n");
        f.write(FILE, &format!("{HEADER}import{s}D5.B\n"));
        f.pass(if s == "\n" { 8 } else { 7 }, 1, "G");
        f.write(FILE, &format!("{HEADER}import D5.B\n"));
        f.write("D5/B.lean", &format!("b\ngenerality:{s}I\n"));
        f.pass(7, 1, "G");
    }
    f.write("D5/B.lean", "b\ngenerality:\x1eI\nimport D5.A\n");
    f.write(
        "D5/A.lean",
        "a\ngenerality: G\nimport\x1dD5.B\nimport D5.B\n",
    );
    let source = format!("{HEADER}import\x1cD5.A\r\ndef stop := 1\nimport\x1fD5.C\n");
    f.write("D5/C.lean", "c\ngenerality: E\n");
    f.write(FILE, &source);
    f.reject(blocked);
    f.write(FILE, &source.replace("generality: G", "generality:\x1cG"));
    f.pass(9, 1, "?");
}

fn marker_bytes(f: &Fixture) {
    const ROOT: &str = "D5/F/A.lean";
    const SOURCE: &str = "/- GID: D5/F/A\n   generality: G\n   mirror-B: b\n   mirror-E: e\n   anchors: []\n   digest: d -/\n";
    let unclosed = format!("  ✗ {ROOT}  <- 头部块没有 ' -/' 收尾\n{BAD}");
    let warning = format!("grep: {ROOT}: binary file matches\n");
    let check = |bytes: &[u8]| {
        fs::write(f.root.join(ROOT), bytes).unwrap();
        f.run(&["header-check", ROOT], 1, &unclosed, &warning);
    };
    f.write(ROOT, SOURCE);
    f.write("D5/B.lean", "b\ngenerality: I\n");
    check(format!("{SOURCE}-- \0\n").as_bytes());
    check(b"/- GID: X\nwrong length -/\n\0");
    check(b"/- GID: X\nwrong length -/\xff\n");
    check(SOURCE.replace("GID", "G\0ID").as_bytes());
    check(format!("{SOURCE}-- \0\n{}", "x\n".repeat(1000)).as_bytes());
    check(format!("{SOURCE}import D5.B\n-- \0\n").as_bytes());
    check(SOURCE.replace("   digest", "other\n   digest\0").as_bytes());
    check(SOURCE.replace("anchors", "other\0").as_bytes());
    for tail in [
        b" -/\xff\n".as_slice(),
        b" -/\x80",
        b"\xe2\x82 -/\r\n",
        b" -/\0",
    ] {
        check(&[SOURCE.as_bytes().strip_suffix(b" -/\n").unwrap(), tail].concat());
    }
    f.write(ROOT, "bad first\n -/\0\n");
    f.files(
        &[ROOT],
        1,
        &format!("  ✗ {ROOT}  <- 首行不是 '/- GID: …'，实为: bad first\n"),
    );
    f.write(ROOT, "/- GID: X\n -\0/\n");
    f.run(&["header-check", ROOT], 1, &unclosed, "");
    let success = format!("  ✓ {ROOT}  (6 行 / 目录 1 文件 / generality: G 地层合规)\n");
    // An unprintable earlier match does not hide a later printable one.
    let (before, after) = SOURCE.split_once("mirror-B: b").unwrap();
    fs::write(
        f.root.join(ROOT),
        [before.as_bytes(), b"mirror-B: b -/\xff", after.as_bytes()].concat(),
    )
    .unwrap();
    f.run(
        &["header-check", ROOT],
        0,
        &format!("{success}{OK}"),
        &warning,
    );
    // The fixed Linux comparison exposes the completed match before a later read.
    for (offset, prefix) in [
        (98_304, SOURCE.to_owned()),
        (
            196_608,
            SOURCE.replace("digest: d", &format!("digest: {}", "d".repeat(100_000))),
        ),
    ] {
        let mut bytes = prefix.into_bytes();
        bytes.resize(offset - 1, b'x');
        bytes.push(0);
        check(&bytes);
        bytes[offset - 1] = b'x';
        bytes.push(0);
        fs::write(f.root.join(ROOT), bytes).unwrap();
        f.files(&[ROOT], 0, &success.replace("6 行", "7 行"));
    }
    f.write(ROOT, SOURCE);
    f.files(&[ROOT], 0, &success);
    f.write(FILE, &format!("{HEADER}\0"));
    f.run(
        &["header-check", "absent", FILE, ROOT],
        1,
        &format!("  ✗ absent  <- 文件不存在\n  ✗ {FILE}  <- 头部块没有 ' -/' 收尾\n{success}{BAD}"),
        &format!("grep: {FILE}: binary file matches\n"),
    );
}

fn root_import_bytes(f: &Fixture) {
    const B: &str = "D5/Dep/B.lean";
    const DECOY: &str = "D5/Dep/.lean";
    const BLOCKED: &str =
        "SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n      D5/Dep/B.lean (generality: I)";
    const DAMAGED: &str = "SL-010: invalid UTF-8 in root import";
    f.write(FILE, HEADER);
    let root = |tail: &[u8]| {
        fs::write(f.root.join(FILE), [HEADER.as_bytes(), tail].concat()).unwrap();
    };
    f.write(B, "b\ngenerality: I\n");
    root(b"import D5.Dep.B\n");
    f.reject(BLOCKED);

    // A broken edge must never query the file named by its intact prefix.
    root(b"import D5.Dep.\xffB\n");
    f.reject(DAMAGED);
    f.write(DECOY, "decoy\ngenerality: E\n");
    f.reject(DAMAGED);
    fs::remove_file(f.root.join(DECOY)).unwrap();
    f.reject(DAMAGED);

    for tail in [
        b"import \xffD5.Dep.B".as_slice(),
        b"import\x1cD\xfe5.Dep.B\r",
        b"import \tD5\xc0.Dep.B\r\n",
        b"import\xc2\xa0D5.\xed\xa0\x80B",
        b"import D5.Dep.B\xe2\x82",
        b"-- \xff\rimport D5.Dep.\xffB\rdef x := 1",
        b"import D5.\xff\nimport D5.Missing",
    ] {
        root(tail);
        f.reject(DAMAGED);
    }
    for tail in [
        b"-- import D5.Dep.\xffB".as_slice(),
        b"import Mathlib.\xffB",
        b"import D6.\xffB",
        b"import D5X.\xffB",
        b"import D5.Missing -- \xff",
        b"import D5.Missing/-\xff-/",
        b"import D5.Missing \xff",
        b"import D5.Missing\r\xff",
        b"import D5.Dep.\xef\xbf\xbdB",
        b"public import D5.Dep.\xffB",
        b" import D5.Dep.\xffB",
        b"import\xffD5.Dep.B",
    ] {
        root(tail);
        f.pass(7, 1, "G");
    }
    for decl in ["def", "theorem", "namespace", "lemma", "structure"] {
        for newline in ["\n", "\r", "\r\n"] {
            root(&[decl.as_bytes(), newline.as_bytes(), b"import D5.Dep.\xffB"].concat());
            f.pass(if newline == "\r" { 7 } else { 8 }, 1, "G");
        }
    }
    for tail in [
        b"import D5.Dep.B -- \xff".as_slice(),
        b"import D5.Dep.B\xef\xbf\xbd",
        b"-- \xff\r\nimport D5.Dep.B",
        b"import D5.Dep.B\rdef x := 0\rimport D5.Dep.\xffB",
    ] {
        root(tail);
        f.reject(BLOCKED);
    }
    root(b"import D5.Dep.B\nimport D5.Dep.\xffC");
    f.reject(&format!("{BLOCKED}\n      {DAMAGED}"));
    root(b"import D5.Dep.\xffC\nimport D5.Dep.B");
    f.reject(DAMAGED);
    root(b"import D5.Dep.\xffB");
    f.files(
        &["absent", FILE, "later"],
        1,
        &format!("  ✗ absent  <- 文件不存在\n  ✗ {FILE}  <- {DAMAGED}\n  ✗ later  <- 文件不存在\n"),
    );
    fs::write(
        f.root.join(FILE),
        [
            HEADER.replace("generality: G", "generality: I").as_bytes(),
            b"import D5.Dep.\xffB",
        ]
        .concat(),
    )
    .unwrap();
    f.pass(7, 1, "I");
    root(b"import D5.Dep.B\n");
    f.reject(BLOCKED);
    f.write(B, "b\ngenerality: G\n");
    f.pass(7, 1, "G");
    println!("root import errors, token boundaries, declaration stop and recovery passed");
}

fn decoding(f: &Fixture) {
    let source = format!("{HEADER}import D5.B\n");
    let child = HEADER.replace("generality: G", "generality: I");
    f.write(FILE, &source);
    f.write("D5/B.lean", &child);
    let invalid = b"-- \xff\n";
    fs::write(f.root.join(FILE), [source.as_bytes(), invalid].concat()).unwrap();
    f.reject("SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n      D5/B.lean (generality: I)");
    f.write(FILE, &source);
    for n in [0, 10_000] {
        let data = format!("{child}-- {}", "x".repeat(n));
        fs::write(
            f.root.join("D5/B.lean"),
            [data.as_bytes(), b"\xff\n"].concat(),
        )
        .unwrap();
        f.reject("SL-010: stream did not contain valid UTF-8");
    }
    f.write("D5/B.lean", &child);
    f.write(FILE, &format!("{source}import D5.C\n"));
    fs::write(f.root.join("D5/C.lean"), invalid).unwrap();
    f.reject("SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n      D5/B.lean (generality: I)\n      SL-010: stream did not contain valid UTF-8");
    f.write("D5/B.lean", HEADER);
    f.write("D5/C.lean", HEADER);
    f.pass(8, 1, "G");
}

fn file_limits(f: &Fixture) {
    for n in [877, 1000, 1001] {
        for tail in ["", "\n"] {
            f.write(
                FILE,
                &format!("{HEADER}{}last\rline{tail}", "x\r\n".repeat(n - 7)),
            );
            if n == 1001 {
                f.reject("1001 行，超 SL-003 硬线 1000(判据 >1000;按 C# CountArtifactLines 口径)");
            } else {
                f.pass(n, 1, "G");
            }
        }
    }
    f.write("outside", "");
    f.write(FILE, HEADER);
    f.reject("该路径不在任何 git 工作树里(D5/With space),目录容量判据无意义。\n      → 正解:在检出该分支的 worktree 里跑,别 \x60git show > /tmp/x.lean\x60 再喂进来。");
    fs::remove_file(f.root.join("outside")).unwrap();
    f.write("D5/With space/.hidden.lean", "");
    f.write("D5/With space/Child/X.lean", "");
    f.write("D5/With space/note.md", "");
    for i in 2..=97 {
        f.write(&format!("D5/With space/{i}.lean"), "");
        if i == 95 || i == 96 {
            f.pass(6, i, "G");
        }
    }
    f.reject("目录 D5/With space 有 97 个 .lean，超 SL-003 上限 96(>96 才违规)");
    fs::remove_file(f.root.join("D5/With space/97.lean")).unwrap();
    f.pass(6, 96, "G");
    println!("877/1000/1001, CR and LF, worktree failure and 95/96/97 file boundaries passed");
}

fn closure(f: &Fixture) {
    let source = format!(
        "{HEADER}import D5.A\nimport D5.B\nimport D5.A\nimport D5.Missing\ndef done := 0\nimport D5.Hidden\n"
    );
    f.write(FILE, &source);
    f.write("D5/A.lean", "a\ngenerality: G\nimport D5.C\n");
    f.write("D5/B.lean", "b\ngenerality: E\nimport D5.C\n");
    f.write("D5/C.lean", "c\ngenerality:\tI\nimport D5.A\n");
    f.write("D5/Hidden.lean", "h\ngenerality: I\n");
    f.reject("SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n      D5/B.lean (generality: E)\n      D5/C.lean (generality: I)");
    f.write(FILE, &source.replace("generality: G", "generality: E"));
    f.pass(12, 1, "E");
    f.write(FILE, &source);
    f.write("D5/B.lean", "b\ngenerality: G\n");
    f.reject("SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n      D5/C.lean (generality: I)");
    f.write("D5/C.lean", "c\ngenerality: G\nimport D5.A\n");
    f.pass(12, 1, "G");
    f.write("D5/C.lean", "c\rgenerality: G\rimport\tD5.Hidden\r");
    f.reject(
        "SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n      D5/Hidden.lean (generality: I)",
    );
    println!("BFS, cycle, duplicate, missing import, declaration stop, non-G and recovery passed");
}

fn directories(f: &Fixture) {
    for p in [
        "lake-manifest.json",
        ".hidden",
        "Blueprint/D5/X.md",
        "Blueprint/D5/X.scribe.cs",
        "Blueprint/D5/Child/x",
        "Problems/valid-24.md",
        "Problems/NotCanonical.md",
        "Problems/sub/valid.md",
        "Problems/bad--name.md",
        "Meta/BACKFILL.yaml",
        "docs/develop/guide/x",
        "Golden/Frozen/state/D5/a.json",
    ] {
        f.write(p, "");
    }
    symlink("X.scribe.cs", f.root.join("Blueprint/D5/link")).unwrap();
    let abs = f.root.join("Blueprint/D5");
    let abs = abs.to_str().unwrap();
    let dirs = [
        "header-check",
        "--dirs",
        "new",
        "Blueprint/D5",
        abs,
        "Problems",
        "Problems/sub",
        "Meta",
        "docs/develop/guide",
        "Golden/Frozen/state/D5",
        ".",
    ];
    // At the root only the two decoy rules and the hidden file count.
    let expected = format!(
        "  · new  <- 目录不存在(新建桶),余量 96\n  ✓ Blueprint/D5  1/96  余量 95\n  ✓ {abs}  1/96  余量 95\n  ✓ Problems  2/96  余量 94\n  ✓ Problems/sub  1/96  余量 95\n  ✓ Meta  0/96  余量 96\n  ✓ docs/develop/guide  0/96  余量 96\n  ✓ Golden/Frozen/state/D5  0/96  余量 96\n  ✓ .  3/96  余量 93\n"
    );
    f.run(&dirs, 0, &expected, "");
    for i in 1..=97 {
        f.write(&format!("Library/B/{i}.md"), "");
        if i == 95 {
            f.run(
                &["header-check", "--dirs", "Library/B"],
                0,
                "  ✓ Library/B  95/96  余量 1\n",
                "",
            );
        }
        if i >= 96 {
            f.run(&["header-check", "--dirs", "Library/B", "new"], 1,
                &format!("  ✗ Library/B  有 {i} 项,已达/超 SL-003 准入上限 96 —— **不要往这里加文件**\n      → 正解:改用有余量的已注册域,或按第 4.8 条 裂子桶\n        (但裂子桶要先验 FILEMAP 是否收:例如 Library 的 pattern 是\n         \"Library/*/*.md\" 恰两段,三段路径不匹配任何 pattern,该桶不能裂)\n  · new  <- 目录不存在(新建桶),余量 96\n"), "");
        }
    }
    println!("directory prefixes, exclusions, direct files, batch order and 95/96/97 passed");
}

fn invoke_selftest(f: &Fixture, scratch: &Path, code: i32) -> String {
    let mut command = Command::new(&f.bin);
    command
        .current_dir(&f.root)
        .env_clear()
        .env("PATH", &f.root)
        .env("TMPDIR", scratch)
        .env("GIT_DIR", f.root.join(".git"))
        .env("GIT_WORK_TREE", &f.root)
        .args(["header-check", "--selftest"]);
    if code == 1 {
        command.arg("ignored");
    }
    let result = command.output().unwrap();
    assert_eq!(result.status.code(), Some(code), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

fn selftest(f: &Fixture) {
    let scratch = f.root.with_file_name("private temp");
    fs::create_dir(&scratch).unwrap();
    f.write("Blueprint/X/m1.md", "keep");
    let run = |broken: bool| {
        let out = invoke_selftest(f, &scratch, i32::from(broken));
        let absolute = out
            .lines()
            .nth(4)
            .unwrap()
            .strip_prefix("  ok   绝对路径 ->   ✓ ")
            .unwrap()
            .strip_suffix("  5/96  余量 91")
            .unwrap();
        let dir = Path::new(absolute).strip_prefix(&scratch).unwrap();
        assert_eq!(dir.components().count(), 3);
        assert!(dir.ends_with("Blueprint/X"));
        let (problems, summary) = if broken {
            (
                "  FAIL Problems 期望含 [1/] 实得 [  ✗ Problems  有 97 项,已达/超 SL-003 准入上限 96 —— **不要往这里加文件**]",
                "有失败",
            )
        } else {
            ("  ok   Problems ->   ✓ Problems  1/96  余量 95", "全部通过")
        };
        assert_eq!(
            out,
            format!(
                "  ok   Blueprint/X ->   ✓ Blueprint/X  5/96  余量 91
  ok   Library/Y ->   ✗ Library/Y  有 96 项,已达/超 SL-003 准入上限 96 —— **不要往这里加文件**
  ok   D5/S3/Z ->   ✓ D5/S3/Z  3/96  余量 93
{problems}
  ok   绝对路径 ->   ✓ {absolute}  5/96  余量 91
header-check --selftest: {summary}\n"
            )
        );
        print!("{out}");
        assert_eq!(fs::read_dir(&scratch).unwrap().count(), usize::from(broken));
        assert!(!f.root.join(".git").exists());
        assert_eq!(fs::read(f.root.join("Blueprint/X/m1.md")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&f.root).unwrap().count(), 4);
    };
    run(false);
    fs::write(scratch.join("bad-prefix"), "").unwrap();
    run(true);
    fs::remove_file(scratch.join("bad-prefix")).unwrap();
    fs::write(scratch.join("bad-init"), "").unwrap();
    assert_eq!(
        invoke_selftest(f, &scratch, 1),
        "  FAIL git init: exit status: 128 init refused\nheader-check --selftest: 有失败\n"
    );
    fs::remove_file(scratch.join("bad-init")).unwrap();
    run(false);
    println!("selftest five directory results, isolated Git, failure, cleanup and recovery passed");
}

fn rules(f: &Fixture) {
    f.write(FILE, HEADER);
    let hard = f.bin.with_file_name(HARD);
    let limit = f.bin.with_file_name(LIMIT);
    let failure = format!(
        "  ✗ 无法从 {} 读出唯一完整的 ArtifactHardLineLimit 数值声明 —— fail closed\n",
        hard.display()
    );
    fs::remove_file(&hard).unwrap();
    f.run(&["header-check", "missing"], 1, &failure, "");
    f.run(
        &["header-check", "--dirs", "new"],
        0,
        "  · new  <- 目录不存在(新建桶),余量 96\n",
        "",
    );
    fs::create_dir(&hard).unwrap();
    f.run(&["header-check", FILE], 1, &failure, "");
    fs::remove_dir(&hard).unwrap();
    for value in [
        "",
        "broken",
        "1000\n1000\n",
        "0",
        "999999999999999999999999",
    ] {
        fs::write(&hard, value).unwrap();
        f.run(&["header-check", FILE], 1, &failure, "");
    }
    fs::write(&hard, "5\n").unwrap();
    fs::remove_file(&limit).unwrap();
    f.reject("6 行，超 SL-003 硬线 5(判据 >5;按 C# CountArtifactLines 口径)");
    fs::write(&hard, "6\n").unwrap();
    let missing = format!(
        "  ✗ 无法从 {} 读出 DirectoryFileLimit —— fail closed\n",
        limit.display()
    );
    f.files(&[FILE], 1, &missing);
    let scratch = f.root.with_file_name("rule temp");
    fs::create_dir(&scratch).unwrap();
    assert_eq!(
        invoke_selftest(f, &scratch, 1),
        format!("  FAIL {missing}header-check --selftest: 有失败\n")
    );
    fs::write(&limit, "x\n").unwrap();
    f.run(&["header-check", "--dirs", "new"], 1, &missing, "");
    fs::write(&limit, "1\n").unwrap();
    f.pass(6, 1, "G");
    f.write("D5/With space/Y.lean", HEADER);
    f.reject("目录 D5/With space 有 2 个 .lean，超 SL-003 上限 1(>1 才违规)");
    fs::write(&limit, "2\n").unwrap();
    f.pass(6, 2, "G");
    fs::remove_file(&hard).unwrap();
    fs::write(&limit, "7\n").unwrap();
    let out = invoke_selftest(f, &scratch, 0);
    assert!(out.contains("Library/Y  有 7 项,已达/超 SL-003 准入上限 7"));
    assert!(out.contains("Problems  1/7  余量 6"));
    assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);
    println!("installed rule ownership, invalid/absent rules, precedence and recovery passed");
}

fn main() {
    if Path::new(&env::args_os().next().unwrap())
        .file_name()
        .unwrap()
        == "git"
    {
        return mock_git();
    }
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let install = base.join("install");
    fs::create_dir(&install).unwrap();
    let bin = install.join("trureturing-admission");
    let source = env::var_os("HEADER_CHECK_UNDER_TEST").map(PathBuf::from);
    let cargo = Path::new(env!("CARGO_BIN_EXE_trureturing-research-header-check"));
    fs::copy(source.as_deref().unwrap_or(cargo), &bin).unwrap();
    for name in [HARD, LIMIT] {
        let input = source
            .as_ref()
            .map_or_else(|| PathBuf::from(name), |s| s.with_file_name(name));
        assert_eq!(fs::read(&input).unwrap(), fs::read(name).unwrap());
        fs::copy(input, bin.with_file_name(name)).unwrap();
    }
    // Run the extracted executable in place. Only fault injection mutates a private copy.
    for (name, check) in [
        ("headers", headers as fn(&Fixture)),
        ("closure", closure),
        ("separators", separators),
        ("markers", marker_bytes),
        ("root-import-bytes", root_import_bytes),
        ("decoding", decoding),
        ("files", file_limits),
        ("directories", directories),
        ("selftest", selftest),
        ("rules", rules),
    ] {
        let f = Fixture {
            root: base.join(name),
            bin: if name == "rules" {
                bin.clone()
            } else {
                source.clone().unwrap_or_else(|| bin.clone())
            },
        };
        f.write(HARD, "1");
        f.write(LIMIT, "1");
        symlink(env::current_exe().unwrap(), f.root.join("git")).unwrap();
        check(&f);
    }
}
