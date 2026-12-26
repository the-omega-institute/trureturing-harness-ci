//! Extract references from text only. Retain the first physical line number.
use crate::{
    inputs::{HANDLERS, Inputs},
    policy,
};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Program {
    StrataLint,
    Scribe,
}
use Program::*;
#[derive(Debug)]
struct Call {
    file: String,
    line: usize,
    verb: String,
    program: Program,
}

macro_rules! pattern {
    ($name:ident,$text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}
pattern!(SEPARATOR, r"(?:^|[^\w-])--\s+([a-z][a-z0-9-]*)");
pattern!(ASSEMBLY, r#"dotnet\s+"?\$\{?\w+\}?"?\s+([a-z][a-z0-9-]*)"#);
pattern!(FORWARD, r"(?:^|[^\w-])run_cli\s+([a-z][a-z0-9-]*)");
pattern!(ASSIGNMENT, r"^\s*(?:local\s+)?([a-z_][a-z0-9_]*)=\(\s*$");
pattern!(VALUE, r"^([a-z][a-z0-9-]*)(?:\s|$)");
pattern!(
    ARRAY,
    r#"(?:^|[^\w-])run_cli\s+"\$\{([a-z_][a-z0-9_]*)\[@\]\}""#
);

fn arrays<'a>(lines: &[&'a str]) -> HashMap<&'a str, (usize, &'a str)> {
    let mut result = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(assignment) = ASSIGNMENT.captures(line) else {
            continue;
        };
        for (j, value) in lines.iter().enumerate().skip(i + 1) {
            if value.trim() == ")" {
                break;
            }
            if let Some(found) = VALUE.captures(value.trim()) {
                result.insert(
                    assignment.get(1).unwrap().as_str(),
                    (j + 1, found.get(1).unwrap().as_str()),
                );
                break;
            }
        }
    }
    result
}

fn scan(file: &str, source: &str, calls: &mut Vec<Call>) {
    let normalized = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines: Vec<_> = normalized.split('\n').collect();
    let arrays = arrays(&lines);
    let scribe = lines
        .iter()
        .any(|s| s.starts_with("PROJECT=") && s.contains("StrataLint.Scribe.csproj"));
    let mut add = |line, verb: &str, program| {
        calls.push(Call {
            file: file.to_owned(),
            line,
            verb: verb.to_owned(),
            program,
        })
    };
    let mut physical = lines.iter().enumerate().peekable();
    while let Some((i, raw)) = physical.next() {
        let mut text = raw.to_string();
        while text.ends_with('\\') && physical.peek().is_some() {
            text.pop();
            text.push(' ');
            text.push_str(physical.next().unwrap().1.trim());
        }
        if text.trim_start().starts_with('#') {
            continue;
        }
        let project = text.contains("$PROJECT");
        let cli = (!scribe && project)
            || [
                "StrataLint.Cli.csproj",
                "StrataLint.dll",
                "$CLI_PROJECT",
                "$JUDGE_DLL",
            ]
            .iter()
            .any(|p| text.contains(p));
        let names_scribe = (scribe && project)
            || text.contains("StrataLint.Scribe.csproj")
            || text.contains("$SCRIBE_DLL");
        for (named, program) in [(cli, StrataLint), (names_scribe, Scribe)] {
            if !named {
                continue;
            }
            if let Some(m) = SEPARATOR.captures_iter(&text).last() {
                add(i + 1, &m[1], program);
            }
            for m in ASSEMBLY.captures_iter(&text) {
                add(i + 1, &m[1], program);
            }
        }
        for m in FORWARD.captures_iter(&text) {
            add(i + 1, &m[1], StrataLint);
        }
        for m in ARRAY.captures_iter(&text) {
            if let Some(&(line, verb)) = arrays.get(&m[1]) {
                add(line, verb, StrataLint);
            }
        }
    }
}

fn scripts(
    dir: &Path,
    ancestors: &mut HashSet<PathBuf>,
    files: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let path = dir.canonicalize()?;
    if !ancestors.insert(path.clone()) {
        return Err(io::Error::other(format!(
            "cyclic caller directory {}",
            dir.display()
        )));
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            scripts(&path, ancestors, files)?;
        } else if path.as_os_str().as_encoded_bytes().ends_with(b".sh") {
            files.push(path);
        }
    }
    ancestors.remove(&path);
    Ok(())
}

fn collect(root: &Path, inputs: &Inputs) -> io::Result<Vec<Call>> {
    let mut files = Vec::new();
    for name in ["Makefile", "tools/Makefile"] {
        let file = root.join(name);
        if file.is_file() {
            files.push(file);
        }
    }
    for name in ["tools/scripts", ".github/scripts"] {
        let dir = root.join(name);
        if dir.is_dir() {
            scripts(&dir, &mut HashSet::new(), &mut files)?;
        }
    }
    files.sort();
    let mut calls = Vec::new();
    for path in files {
        let file = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let bytes = fs::read(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        scan(&file, &String::from_utf8_lossy(&bytes), &mut calls);
    }
    if policy::fallback(
        root.join("tools/Makefile").is_file(),
        root.join("tools/scripts").is_dir(),
    ) {
        for (name, text) in inputs {
            if name != HANDLERS {
                scan(name, text, &mut calls);
            }
        }
    }
    Ok(calls)
}

const SCRIBE: &[&str] = &[
    "content-check",
    "emit",
    "filemap",
    "lean-inputs",
    "resources",
    "resources release",
    "resources verify-release",
    "scripts",
];

pub fn check(root: &Path, inputs: &Inputs, case: crate::Case) -> Result<(), String> {
    let implemented = |verb: &str| inputs[HANDLERS].lines().any(|key| key == verb);
    if case == crate::Case::Deposit {
        for verb in ["deposit-header-check", "ledger-frozen", "ledger-align"] {
            if !implemented(verb) {
                return Err(format!("missing StrataLint:{verb}"));
            }
        }
        return Ok(());
    }
    let calls = collect(root, inputs).map_err(|e| e.to_string())?;
    match case {
        crate::Case::Deposit => unreachable!(),
        crate::Case::Emit => {
            if !calls.iter().any(|c| {
                c.file == "tools/scripts/scribe.sh" && c.verb == "emit" && c.program == Scribe
            }) {
                return Err("missing tools/scripts/scribe.sh Scribe:emit".into());
            }
        }
        crate::Case::Release => {
            let group = calls
                .iter()
                .filter(|c| c.file == "tools/scripts/scribe-release.sh");
            let count = group.clone().count();
            let resources = group
                .filter(|c| c.program == Scribe && c.verb == "resources")
                .count();
            if !policy::releases(count, resources) {
                return Err(format!(
                    "tools/scripts/scribe-release.sh: expected two Scribe:resources calls, found {resources} of {count}"
                ));
            }
        }
        crate::Case::Linkage => {
            let capacity = calls.iter().any(|c| {
                c.file == "tools/Makefile" && c.verb == "capacity-audit" && c.program == StrataLint
            });
            let selftests = calls
                .iter()
                .filter(|c| {
                    c.file == "tools/scripts/stratalint-selftest.sh"
                        && c.verb == "selftest"
                        && c.program == StrataLint
                })
                .count();
            let mut dangling: Vec<_> = calls
                .iter()
                .filter(|c| match c.program {
                    StrataLint => !implemented(&c.verb),
                    Scribe => !SCRIBE.contains(&c.verb.as_str()),
                })
                .collect();
            if !policy::linked(capacity, selftests, dangling.len()) {
                if !capacity {
                    return Err("missing tools/Makefile StrataLint:capacity-audit".into());
                }
                if selftests != 2 {
                    return Err(format!(
                        "tools/scripts/stratalint-selftest.sh: expected two selftest calls, found {selftests}"
                    ));
                }
                dangling.sort_by_key(|c| (&c.verb, &c.file));
                let rows = dangling
                    .iter()
                    .map(|c| format!("  {}:{}  {:?}:{}", c.file, c.line, c.program, c.verb))
                    .collect::<Vec<_>>();
                return Err(format!(
                    "these callers name a CLI verb the dispatch table does not implement:\n{}",
                    rows.join("\n")
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classify_each_form_and_retain_line_numbers() {
        let mut calls = Vec::new();
        scan(
            "caller",
            r#"# run_cli ignore
not-run_cli ignore
dotnet run --project StrataLint.Cli.csproj -- wrapper -- one
dotnet "$JUDGE_DLL" two
dotnet "${SCRIBE_DLL}" three $SCRIBE_DLL
run_cli four
local commands=(
  # comment
  five
)
run_cli "${commands[@]}"
run_cli "${unknown[@]}"
PROJECT=StrataLint.Scribe.csproj
dotnet run --project $PROJECT -- \
 six"#,
            &mut calls,
        );
        let captured = calls
            .iter()
            .map(|c| (c.program, c.verb.as_str(), c.line))
            .collect::<Vec<_>>();
        assert_eq!(
            captured,
            vec![
                (StrataLint, "one", 3),
                (StrataLint, "two", 4),
                (Scribe, "three", 5),
                (StrataLint, "four", 6),
                (StrataLint, "five", 9),
                (Scribe, "six", 14)
            ]
        );
    }
}
