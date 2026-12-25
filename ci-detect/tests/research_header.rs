use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};

const AUTHORITY: &str = "header-check/tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs";
const LIMITS: &str = include_str!("../header-limits");
const MODULE: &str = "D5/Root/A.lean";
const HEADER: &str = "/- GID: D5/Root/A\n   generality: G\n   mirror-B: none\n   mirror-E: none\n   anchors: []\n   digest: a -/\n";
const GOOD: &str = "header-check: 全部合规\n";
const BAD: &str = "header-check: 有不合规项，**不要 deposit**\n";

// APFS requires valid UTF-8 filenames. Linux also exercises native
// non-UTF-8 bytes returned by Git for the checkout root.
fn git_root(checkout: &Path) -> PathBuf {
    let name: &[u8] = if cfg!(target_os = "linux") {
        b"raw-\xff"
    } else {
        b"raw-checkout"
    };
    checkout.join(OsStr::from_bytes(name))
}

fn mock_git() {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    if args.starts_with(&["init".to_string(), "-q".to_string()]) {
        assert!(matches!(args.len(), 2 | 3));
        if env::var_os("INIT_REJECT").is_some() {
            exit(1);
        }
        return;
    }
    if args.first().is_some_and(|arg| arg == "-C") {
        env::set_current_dir(&args[1]).unwrap();
        args.drain(..2);
    }
    assert_eq!(args.len(), 2);
    assert_eq!(args[0], "rev-parse");
    let cwd = fs::canonicalize(".").unwrap();
    let checkout = fs::canonicalize(env::var_os("HEADER_ROOT").unwrap()).unwrap();
    if cwd.ends_with("Outside") {
        exit(1);
    }
    if args[1] == "--show-toplevel" {
        if let Some(source) = env::var_os("CHANGE_DURING_GIT") {
            fs::write(source, LIMITS.replace("96;", "0;")).unwrap();
        }
        assert!(cwd.starts_with(&checkout));
        let root = git_root(&checkout);
        let mut stdout = std::io::stdout().lock();
        stdout.write_all(root.as_os_str().as_bytes()).unwrap();
        writeln!(stdout).unwrap();
    } else {
        assert_eq!(args[1], "--show-prefix");
        // The installed selftest uses a nested temporary checkout.
        let base = cwd
            .ancestors()
            .find(|dir| dir.join("Blueprint/X").is_dir())
            .unwrap_or(&checkout);
        let relative = cwd.strip_prefix(base).unwrap();
        println!("{}/", relative.display());
    }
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
    // Use one spelling for both invocation and the expected diagnostic.
    // On macOS /var is a symlink to /private/var.
    let canonical = temp.path().canonicalize().unwrap();
    let root = canonical.as_path();
    let install = root.join("installation");
    let owner = install.join(AUTHORITY);
    let binary = install.join("trureturing-admission");
    let package = env::var_os("HEADER_UNDER_TEST").map(PathBuf::from);
    fs::create_dir_all(owner.parent().unwrap()).unwrap();
    if let Some(command) = package {
        fs::copy(&command, &binary).unwrap();
        fs::copy(command.parent().unwrap().join(AUTHORITY), &owner).unwrap();
    } else {
        fs::copy(env!("CARGO_BIN_EXE_trureturing-research-header"), &binary).unwrap();
        fs::write(&owner, LIMITS).unwrap();
    }
    assert_eq!(fs::read_to_string(&owner).unwrap(), LIMITS);
    symlink(root, git_root(root)).unwrap();
    symlink(env::current_exe().unwrap(), root.join("git")).unwrap();
    for dir in [
        "D5/Root",
        "D5/Dep",
        "Outside",
        "Blueprint/D5",
        "Problems",
        "tmp",
    ] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::create_dir_all(root.join(AUTHORITY).parent().unwrap()).unwrap();
    fs::write(root.join(AUTHORITY), "decoy").unwrap();
    let check = |args: &[&str], code: i32, out: &str, err: &str, change: bool| {
        let mut cmd = Command::new(&binary);
        cmd.current_dir(root)
            .env("PATH", root)
            .env("LC_ALL", "C")
            .env("TMPDIR", root.join("tmp"))
            .env("HEADER_ROOT", root)
            .env_remove("CHANGE_DURING_GIT")
            .arg("header-check")
            .args(args);
        if change {
            cmd.env("CHANGE_DURING_GIT", &owner);
        }
        let result = cmd.output().unwrap();
        assert_eq!(result.status.code(), Some(code), "{args:?} {result:?}");
        assert_eq!(String::from_utf8(result.stdout).unwrap(), out, "{args:?}");
        assert_eq!(String::from_utf8(result.stderr).unwrap(), err, "{args:?}");
    };
    let expect = |args: &[&str], code: i32, out: &str| check(args, code, out, "", false);
    let m = root.join(MODULE);
    let accept = |n: usize, count: usize| {
        format!("  ✓ {MODULE}  ({n} 行 / 目录 {count} 文件 / generality: G 地层合规)\n{GOOD}")
    };
    let reject = |s: &str| format!("  ✗ {MODULE}  <- {s}\n{BAD}");
    check(&[], 2, "", "usage: header-check.sh <lean-file>...\n", false);
    check(
        &["--dirs"],
        2,
        "",
        "usage: header-check.sh --dirs <dir>...\n",
        false,
    );
    // A first-line preview counts bytes in C and characters in a UTF-8 locale.
    // Retain the original bytes even when a character cannot be decoded.
    let preview = |locale: &str, bytes: &[u8], shown: &[u8], warning: &[u8]| {
        fs::write(&m, bytes).unwrap();
        let result = Command::new(&binary)
            .current_dir(root)
            .env("PATH", root)
            .env("LC_ALL", locale)
            .env("HEADER_ROOT", root)
            .args(["header-check", MODULE])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert_eq!(result.stderr, warning);
        assert!(
            result
                .stdout
                .ends_with(&[shown, b"\n", BAD.as_bytes()].concat())
        );
    };
    let line = [&[b'x'; 57][..], b"\xe2\x82\xac\xffaz"].concat();
    preview("C", &line, &line[..60], b"");
    preview("C.UTF-8", &line, &line[..62], b"");
    #[cfg(target_env = "gnu")]
    {
        for (token, width) in [
            (&b"\xf4\x90\x80\x80"[..], 4),
            (b"\xf8\x88\x80\x80\x80", 5),
            (b"\xfc\x84\x80\x80\x80\x80", 6),
            (b"\xf8\x87\xbf\xbf\xbf", 1),
            (b"\xed\xa0\x80", 1),
            (b"\xe2\x82", 1),
        ] {
            let raw = [&[b'x'; 59][..], token, b"yz\n"].concat();
            preview("C.UTF-8", &raw, &raw[..59 + width], b"");
        }
        let script = install.join("header-check/tools/scripts/agent/header-check.sh");
        let warning = format!(
            "{}: line 169: warning: command substitution: ignored null byte in input\n",
            script.display()
        );
        preview("C", b"a\0b\0cd\n", b"abcd", warning.as_bytes());
    }
    fs::write(&m, HEADER).unwrap();
    expect(&[MODULE], 0, &accept(6, 1));
    expect(
        &["missing", MODULE],
        1,
        &format!(
            "  ✗ missing  <- 文件不存在\n{}{BAD}",
            accept(6, 1).strip_suffix(GOOD).unwrap()
        ),
    );
    fs::write(root.join("Outside/A.lean"), HEADER).unwrap();
    expect(
        &["Outside/A.lean"],
        1,
        &format!(
            "  ✗ Outside/A.lean  <- 该路径不在任何 git 工作树里(Outside),目录容量判据无意义。\n      → 正解:在检出该分支的 worktree 里跑,别 \x60git show > /tmp/x.lean\x60 再喂进来。\n{BAD}"
        ),
    );
    fs::write(
        &m,
        HEADER.replace("   digest", "   utility: none\n   digest"),
    )
    .unwrap();
    expect(&[MODULE], 0, &accept(7, 1));
    fs::write(
        &m,
        HEADER.replace("   digest", "   utility:none\n   digest"),
    )
    .unwrap();
    expect(
        &[MODULE],
        1,
        &reject("7 行头部的第 6 行必须是 '   utility: '"),
    );
    let full = format!("{HEADER}{}--", "--\n".repeat(993));
    fs::write(&m, &full).unwrap();
    expect(&[MODULE], 0, &accept(1000, 1));
    fs::write(&m, format!("{full}\n--")).unwrap();
    expect(
        &[MODULE],
        1,
        &reject("1001 行，超 SL-003 硬线 1000(判据 >1000;按 C# CountArtifactLines 口径)"),
    );
    fs::write(&m, HEADER).unwrap();
    fs::remove_file(&owner).unwrap();
    let artifact = format!(
        "  ✗ 无法从 {} 读出唯一完整的 ArtifactHardLineLimit 数值声明 —— fail closed\n",
        owner.display()
    );
    expect(&["missing", MODULE], 1, &artifact);
    fs::write(&owner, LIMITS.repeat(2)).unwrap();
    expect(&[MODULE], 1, &artifact);
    fs::write(&owner, LIMITS).unwrap();
    expect(&[MODULE], 0, &accept(6, 1));
    fs::write(root.join("Blueprint/D5/a.scribe.cs"), "").unwrap();
    fs::write(root.join("Blueprint/D5/a.md"), "").unwrap();
    fs::write(root.join("Problems/ok-1.md"), "").unwrap();
    fs::write(root.join("Problems/No.md"), "").unwrap();
    expect(
        &["--dirs", "Blueprint/D5", "Problems", "blank"],
        0,
        "  ✓ Blueprint/D5  1/96  余量 95\n  ✓ Problems  1/96  余量 95\n  · blank  <- 目录不存在(新建桶),余量 96\n",
    );
    for declaration in [
        "DirectoryFileLimit\u{3000}= 96;",
        "DirectoryFileLimit=18446744073709551616;\nDirectoryFileLimit=96;",
    ] {
        fs::write(&owner, declaration).unwrap();
        expect(
            &["--dirs", "D5/Root"],
            1,
            &format!(
                "  ✗ 无法从 {} 读出 DirectoryFileLimit —— fail closed\n",
                owner.display()
            ),
        );
    }
    fs::write(&owner, LIMITS).unwrap();
    let dep = root.join("D5/Dep/B.lean");
    fs::write(
        root.join("D5/Dep/C.lean"),
        HEADER.replace(": G", ": E") + "import D5.Dep.B\n",
    )
    .unwrap();
    fs::write(&dep, HEADER.replace(": G", ": I") + "import D5.Dep.C\n").unwrap();
    let closure = |paths: &str| {
        format!("  ✗ {MODULE}  <- SL-010 地层违规:G 工件的 import 闭包里有 I/E 事实:\n{paths}{BAD}")
    };
    fs::write(&m, format!("{HEADER}import D5.Dep.B\nimport D5.Dep.B\n")).unwrap();
    expect(
        &[MODULE],
        1,
        &closure("      D5/Dep/B.lean (generality: I)\n      D5/Dep/C.lean (generality: E)\n"),
    );
    for sep in ["\u{1c}", "\u{1f}", "\u{3000}", "\t"] {
        fs::write(&dep, HEADER.replace(": G", ": I").replace('\n', "\r")).unwrap();
        fs::write(&m, format!("{HEADER}-- text\rimport{sep}D5.Dep.B\n")).unwrap();
        expect(
            &[MODULE],
            1,
            &closure("      D5/Dep/B.lean (generality: I)\n"),
        );
    }
    fs::write(&m, HEADER).unwrap();
    check(
        &[MODULE],
        1,
        &reject("目录 D5/Root 有 1 个 .lean，超 SL-003 上限 0(>0 才违规)"),
        "",
        true,
    );
    fs::write(&owner, LIMITS).unwrap();
    for n in 1..96 {
        fs::write(root.join(format!("D5/Root/{n}.lean")), "").unwrap();
    }
    expect(&[MODULE], 0, &accept(6, 96));
    expect(
        &["--dirs", "D5/Root"],
        1,
        "  ✗ D5/Root  有 96 项,已达/超 SL-003 准入上限 96 —— **不要往这里加文件**\n      → 正解:改用有余量的已注册域,或按第 4.8 条 裂子桶\n        (但裂子桶要先验 FILEMAP 是否收:例如 Library 的 pattern 是\n         \"Library/*/*.md\" 恰两段,三段路径不匹配任何 pattern,该桶不能裂)\n",
    );
    symlink("D5/Root", root.join("link")).unwrap();
    expect(&["--dirs", "link"], 0, "  ✓ link  0/96  余量 96\n");
    fs::write(root.join("D5/Root/last.lean"), "").unwrap();
    expect(
        &[MODULE],
        1,
        &reject("目录 D5/Root 有 97 个 .lean，超 SL-003 上限 96(>96 才违规)"),
    );
    // A failed init alone does not decide the historical selftest.
    // Check all five observations with both initialization outcomes.
    for reject in [false, true] {
        let mut selftest = Command::new(&binary);
        selftest.env_remove("INIT_REJECT");
        if reject {
            selftest.env("INIT_REJECT", "1");
        }
        let test = selftest
            .current_dir(root)
            .env("PATH", root)
            .env("TMPDIR", root.join("tmp"))
            .env("HEADER_ROOT", root)
            .args(["header-check", "--selftest"])
            .output()
            .unwrap();
        assert!(test.status.success(), "{test:?}");
        assert!(test.stderr.is_empty());
        assert!(
            test.stdout
                .ends_with("header-check --selftest: 全部通过\n".as_bytes())
        );
        assert_eq!(test.stdout.iter().filter(|&&b| b == b'\n').count(), 6);
        assert_eq!(fs::read_dir(root.join("tmp")).unwrap().count(), 0);
    }
    // The detached fixture has two independent limit-sized ranges. Preserve
    // their diagnostics when the installed numeric declaration is unavailable.
    #[cfg(target_env = "gnu")]
    for (values, argument) in [
        (None, "''"),
        (Some(String::new()), "''"),
        (Some(LIMITS.repeat(2)), "$'96\\n96'"),
    ] {
        let mut expected = String::new();
        if let Some(value) = values {
            fs::write(&owner, value).unwrap();
        } else {
            fs::remove_file(&owner).unwrap();
            expected.push_str(&format!(
                "grep: {}: No such file or directory\n",
                owner.display()
            ));
        }
        expected.push_str(&format!("seq: invalid floating point argument: {argument}\nTry 'seq --help' for more information.\n").repeat(2));
        let result = Command::new(&binary)
            .current_dir(root)
            .env("PATH", root)
            .env("LC_ALL", "C")
            .env("TMPDIR", root.join("tmp"))
            .env("HEADER_ROOT", root)
            .args(["header-check", "--selftest"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert_eq!(result.stderr, expected.as_bytes());
        assert_eq!(result.stdout.iter().filter(|&&b| b == b'\n').count(), 6);
        assert_eq!(fs::read_dir(root.join("tmp")).unwrap().count(), 0);
    }
}
