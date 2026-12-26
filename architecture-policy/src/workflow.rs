//! Literal early feedback only. These are intentionally line-local predicates.
use crate::{
    Check, FailureKind, File, diagnostic, fail, normalized,
    policy::{self, Scan},
    read,
    scans::candidates,
};

const ANCHOR: &str =
    "tools/tests/StrataLint.ArchitectureTests/RepositoryIo/WorkflowTestProhibitionTests.cs";
const EXEMPT: &str = "tools/tests/StrataLint.Tests/Admission/ReviewRegressionTests.Helpers.cs";
const REASON: &str = "在夹具仓内合成一份 workflow 喂 AdmissionTopology;不读本仓真实 workflow。";
const FIXTURES: [&str; 3] = [
    "tools/tests/StrataLint.ArchitectureTests/RepositoryIo/ScriptTestGateClosureTests.Fixture.cs",
    "tools/tests/StrataLint.Tests/Commands/LeanReport/LeanReportCacheTests.cs",
    "tools/tests/StrataLint.Tests/Rules/JudgeSurfaceRevisionRuleTests.cs",
];
const PATH: &str = ".github/workflows";

fn reference(line: &str) -> bool {
    const FIRST: &str = r#"".github""#;
    // The closing quote of an unsuccessful candidate can start the next one.
    let components = line.match_indices('"').any(|(pos, _)| {
        line[pos..]
            .strip_prefix(FIRST)
            .and_then(|tail| tail.trim_start().strip_prefix(','))
            .is_some_and(|rest| rest.trim_start().starts_with(r#""workflows""#))
    });
    policy::workflow_reference(line.contains(PATH), components)
}

fn real_read(line: &str) -> bool {
    // TestRepositoryLayout also contains the unanchored RepositoryLayout token.
    line.split(';').any(|part| {
        let after = part.split_once("RepositoryLayout.FindRoot()");
        policy::real_workflow(
            after.is_some(),
            after.is_some_and(|(_, tail)| tail.contains(PATH)),
        )
    })
}

type Hits<'a> = Vec<(&'a str, usize)>;
fn scan<'a>(
    files: &'a [File<'a>],
    predicate: fn(&str) -> bool,
) -> Result<Hits<'a>, (FailureKind, String)> {
    let mut hits = Vec::new();
    for file in candidates(files, Scan::Workflow) {
        let source = normalized(&read(file.full_path)?);
        for (index, line) in source.lines().enumerate() {
            if predicate(line) {
                hits.push((file.relative_path, index + 1));
            }
        }
    }
    Ok(hits)
}

fn tracked<'a>(files: &'a [File<'a>]) -> Vec<&'a str> {
    candidates(files, Scan::Workflow)
        .map(|f| f.relative_path)
        .collect()
}

pub fn surface(files: &[File<'_>]) -> Check {
    let paths = tracked(files);
    match policy::first_failure(&[!paths.is_empty(), paths.contains(&ANCHOR)]) {
        None => Ok(()),
        Some(0) => fail(diagnostic::EMPTY),
        Some(_) => fail(diagnostic::missing(&paths, ANCHOR)),
    }
}

pub fn exemption(files: &[File<'_>], scanned: &[File<'_>]) -> Check {
    let paths = tracked(files);
    let hits = scan(scanned, reference)?;
    let reason = match policy::first_failure(&[
        paths.contains(&EXEMPT),
        hits.iter().any(|&(path, _)| path == EXEMPT),
        !REASON.trim().is_empty(),
    ]) {
        None => return Ok(()),
        Some(0) => diagnostic::missing(&paths, EXEMPT).replace('\n', "\n            "),
        Some(1) => format!("该文件已不再引用 workflow,豁免是僵尸,请删除该项:{EXEMPT}"),
        Some(_) => format!("豁免必须写明理由:{EXEMPT}"),
    };
    fail(format!(
        "Assert.All() Failure: 1 out of 1 items in the collection did not pass.\n[0]: Item:  [{}] = {}\n     Error: {reason}",
        diagnostic::quoted(EXEMPT),
        diagnostic::quoted(REASON)
    ))
}

pub fn synthetic(files: &[File<'_>]) -> Check {
    let mut paths = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (path, _) in scan(files, real_read)? {
        if seen.insert(path) {
            paths.push(path);
        }
    }
    if let Some(i) = policy::first_failure(&FIXTURES.map(|p| !seen.contains(p))) {
        return fail(format!(
            "Assert.DoesNotContain() Failure: Item found in set\nSet:   {}\nFound: {}",
            diagnostic::strings(&paths),
            diagnostic::quoted(FIXTURES[i])
        ));
    }
    Ok(())
}

pub fn real(files: &[File<'_>]) -> Check {
    let hits = scan(files, real_read)?;
    if policy::clean(hits.len()) {
        return Ok(());
    }
    let details = hits
        .iter()
        .map(|(p, l)| format!("  {p}:{l}"))
        .collect::<Vec<_>>()
        .join("\n");
    fail(format!(
        "器律⑦′:测试不得读本仓真实 workflow —— 它只校验 workflow「长什么样」,校验不了它「会不会执行」,给出的绿是假绿。正确性由真跑判(器律⑦)。\n{details}"
    ))
}
