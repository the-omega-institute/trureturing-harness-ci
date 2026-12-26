use crate::{
    Check, File, diagnostic, fail, normalized, ordinal,
    policy::{self, Scan},
    read,
};

pub fn candidates<'a>(files: &'a [File<'a>], scan: Scan) -> impl Iterator<Item = &'a File<'a>> {
    files.iter().filter(move |file| {
        let path = file.relative_path;
        let output = matches!(scan, Scan::Budget)
            && file
                .full_path
                .iter()
                .any(|part| part == "bin" || part == "obj");
        policy::selected(
            scan,
            path.ends_with(".cs"),
            path.starts_with("tools/"),
            path.starts_with("tools/tests/"),
            path.starts_with("tools/TestSupport/"),
            path.ends_with("/TestProcessRunner.cs"),
            output,
        )
    })
}

fn arguments(tail: &str) -> &str {
    &tail[..policy::argument_end(tail.as_bytes())]
}

/// Ordered findings shared by the repository assertion and the cold-build fixture.
pub fn unrouted_hang_guard_calls(
    files: &[File<'_>],
) -> Result<Vec<String>, (crate::FailureKind, String)> {
    const CALL: &str = "BoundedProcessRunner.Run(";
    let mut offenders = Vec::new();
    for file in candidates(files, Scan::Hang) {
        let source = read(file.full_path)?;
        for (index, _) in source.match_indices(CALL) {
            let prefix = &source[..index];
            let args = arguments(&source[index + CALL.len()..]);
            if policy::unrouted(
                policy::count(prefix.as_bytes(), b"\"\"\""),
                args.contains("HangGuard"),
                args.contains("HangDetectionBudget"),
            ) {
                offenders.push(format!(
                    "{}:{}",
                    file.relative_path,
                    policy::count(prefix.as_bytes(), b"\n") + 1
                ));
            }
        }
    }
    offenders.sort_by(|a, b| ordinal(a, b));
    Ok(offenders)
}

pub fn hang(files: &[File<'_>]) -> Check {
    let offenders = unrouted_hang_guard_calls(files)?;
    if policy::clean(offenders.len()) {
        return Ok(());
    }
    fail(format!(
        concat!(
            "以下调用点把 hang-guard 预算传给了 BoundedProcessRunner.Run,超时会变成 TimeoutException ",
            "(测试失败)而不是 SkipException(基础设施跳过),与该预算「never bears a test verdict」",
            "的声明相反:{}。改走 TestProcessRunner.Run 即可 —— 它是同签名包装。",
            "若某处**故意**要 TimeoutException(测超时行为本身),请改用 TestBudgets.ZeroDuration。"
        ),
        offenders.join(", ")
    ))
}

pub fn budget(files: &[File<'_>]) -> Check {
    let mut sites = Vec::new();
    for file in candidates(files, Scan::Budget) {
        // No line separator occurs in the needle.
        let count = policy::count(
            read(file.full_path)?.as_bytes(),
            b"TimeSpan.FromSeconds(30)",
        );
        if count > 0 {
            sites.push(format!("{}: {count}", file.relative_path));
        }
    }
    if policy::clean(sites.len()) {
        return Ok(());
    }
    fail(format!(
        "Assert.Empty() Failure: Collection was not empty\nCollection: {}",
        diagnostic::list(sites.iter().map(|s| diagnostic::quoted(s)))
    ))
}

pub fn bridge(files: &[File<'_>]) -> Check {
    const BRIDGE: &str = "tools/TestSupport/StrataLint.TestSupport/TestScratchRoot.cs";
    const MEMBERS: [&str; 3] = [
        "internal static class TestEnvironmentBridge",
        "internal static DateTime UtcNow()",
        "internal static void PauseBeforeCleanupRetry()",
    ];
    let mut sources = Vec::new();
    let mut locations = Vec::new();
    let mut clocks = Vec::new();
    let mut pauses = Vec::new();
    for file in candidates(files, Scan::Bridge) {
        let path = file.relative_path;
        let mut text = normalized(&read(file.full_path)?);
        // Joining ReadLines drops exactly the final terminator.
        if text.ends_with('\n') {
            text.pop();
        }
        locations.push(path == BRIDGE);
        clocks.extend(std::iter::repeat_n(
            path,
            policy::count(text.as_bytes(), b"TimeProvider.System.GetUtcNow()"),
        ));
        pauses.extend(std::iter::repeat_n(
            path,
            policy::count(text.as_bytes(), b"retryPause.Wait(25)"),
        ));
        sources.push((path, text));
    }
    let text = match policy::single(&locations) {
        policy::Cardinality::One(index) => &sources[index].1,
        other => {
            let collection = diagnostic::list(sources.iter().map(|(p, t)| {
                format!(
                    "Tuple ({}, {})",
                    diagnostic::quoted(p),
                    diagnostic::quoted(t)
                )
            }));
            if other == policy::Cardinality::Empty {
                return fail(format!(
                    "Assert.Single() Failure: The collection did not contain any matching items\nExpected:   (predicate expression)\nCollection: {collection}"
                ));
            }
            let indices: Vec<_> = locations
                .iter()
                .enumerate()
                .filter(|(_, found)| **found)
                .map(|(index, _)| index.to_string())
                .collect();
            return fail(format!(
                "Assert.Single() Failure: The collection contained {} matching items\nExpected:      (predicate expression)\nCollection:    {collection}\nMatch indices: {}",
                indices.len(),
                indices.join(", ")
            ));
        }
    };
    diagnostic::ordered(&[BRIDGE], &clocks)?;
    diagnostic::ordered(&[BRIDGE], &pauses)?;
    if let Some(i) = policy::first_failure(&MEMBERS.map(|s| text.contains(s))) {
        return fail(format!(
            "Assert.Contains() Failure: Sub-string not found\nString:    {}\nNot found: {}",
            diagnostic::preview(text, 41),
            diagnostic::preview(MEMBERS[i], 41)
        ));
    }
    Ok(())
}

pub fn complete(files: &[File<'_>], d5: &[File<'_>]) -> Check {
    let independent: Vec<_> = files
        .iter()
        .map(|f| f.relative_path)
        .filter(|p| p.starts_with("D5/"))
        .collect();
    if policy::clean(independent.len()) {
        return fail(diagnostic::EMPTY);
    }
    let declared: Vec<_> = d5.iter().map(|f| f.relative_path).collect();
    diagnostic::ordered(&independent, &declared)
}

pub fn frontier(d5: &[File<'_>]) -> Check {
    let lean: Vec<_> = d5
        .iter()
        .filter(|f| f.relative_path.ends_with(".lean"))
        .collect();
    let found = lean
        .iter()
        .any(|f| f.relative_path == "D5/X_Frontier/Hearts.lean");
    match policy::first_failure(&[!d5.is_empty(), !lean.is_empty(), found]) {
        None => Ok(()),
        Some(0 | 1) => fail(diagnostic::EMPTY),
        Some(_) => {
            let collection = diagnostic::list(lean.iter().map(|f| {
                format!(
                    "Tuple ({}, {})",
                    diagnostic::quoted(f.relative_path),
                    diagnostic::quoted(&f.full_path.to_string_lossy())
                )
            }));
            fail(format!(
                "Assert.Contains() Failure: Filter not matched in collection\nCollection: {collection}"
            ))
        }
    }
}
