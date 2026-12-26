//! Ordinal text predicates for the caller checkout and its selected agent inputs.
use crate::{inputs, policy};
use regex::Regex;
use std::{env, path::Path};

pub const SKILL: &str = "skills/formal-thinking-and-answer/SKILL.md";
pub const REVIEW: &str = "scripts/agent/openproblem/templates/blocks/review-readonly-block.md";
pub const GUIDE: &str = "CLAUDE.md";

pub fn read(root: &Path, path: &str) -> Result<String, String> {
    inputs::read_text(&root.join(path)).map_err(|e| e.to_string())
}

pub fn agent(root: &Path, path: &str) -> Result<String, String> {
    if policy::checkout_tools(
        root.join("Meta/tools-release.json").is_file(),
        root.join("tools/Makefile").is_file(),
    ) {
        return read(&root.join("tools"), path);
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let install = exe.parent().ok_or("missing installation directory")?;
    read(&install.join("project-tests/instruction-tools"), path)
}

pub fn contains(text: &str, expected: &str) -> Result<(), String> {
    if policy::literal(text.contains(expected), true) {
        Ok(())
    } else {
        Err(format!(
            "Assert.Contains() Failure: Sub-string not found\nNot found: {expected:?}"
        ))
    }
}
pub fn excludes(text: &str, forbidden: &str) -> Result<(), String> {
    if policy::literal(text.contains(forbidden), false) {
        Ok(())
    } else {
        Err(format!(
            "Assert.DoesNotContain() Failure: Sub-string found\nFound: {forbidden:?}"
        ))
    }
}
pub fn excludes_pattern(text: &str, pattern: &str) -> Result<(), String> {
    let regex = Regex::new(pattern).map_err(|e| e.to_string())?;
    if policy::literal(regex.is_match(text), false) {
        Ok(())
    } else {
        Err(format!(
            "Assert.DoesNotMatch() Failure: Pattern found\nPattern: {pattern}"
        ))
    }
}

pub fn section<'a>(text: &'a str, start: &str, end: &str) -> Result<&'a str, String> {
    let begin = text
        .find(start)
        .ok_or_else(|| format!("Missing instruction section: {start}"))?;
    let body = begin + start.len();
    let len = text[body..]
        .find(end)
        .ok_or_else(|| format!("Missing instruction section boundary: {end}"))?;
    Ok(&text[begin..body + len])
}
pub fn discipline(root: &Path) -> Result<(), String> {
    let instructions = &read(root, GUIDE)?;
    excludes(instructions, "未提交 blob")?;
    contains(instructions, "repository.ReadCurrent()")?;
    contains(instructions, "只改工作树、不自动提交")?;
    Ok(())
}

pub fn batch(root: &Path) -> Result<(), String> {
    let script = &agent(root, "scripts/agent/batch_pr.sh")?;
    contains(script, "每条四件(Lean / scribe.cs / md / 冻结条目)")?;
    Ok(())
}

pub fn ledger(root: &Path) -> Result<(), String> {
    let skill = &read(root, SKILL)?;
    excludes(&skill.to_ascii_lowercase(), "receipt-ledger")?;
    contains(
        skill,
        "Do not import freezing, deposit, coverage, or truth-DAG publication machinery.",
    )?;
    Ok(())
}

pub fn publication(root: &Path) -> Result<(), String> {
    let text = &read(root, "skills/codex-formalize/SKILL.md")?;
    excludes_pattern(text, "(?i)remain\\s+uncommitted[^.]*Step 7")?;
    excludes_pattern(
        text,
        "(?i)(?:one|single)\\s+(?:explicit\\s+)?builder(?:-owned)?\\s+commit",
    )?;
    excludes_pattern(text, "(?i)single\\s+explicit\\s+commit\\s+from\\s+Step 7")?;
    contains(text, "publication base")?;
    contains(text, "publication tip")?;
    contains(text, "cumulative diff")?;
    contains(text, "Do not rewrite published history")?;
    Ok(())
}

pub fn local_history(root: &Path) -> Result<(), String> {
    let text = &read(root, GUIDE)?;
    excludes(text, "提交即推")?;
    excludes(text, "及时提交、推送")?;
    contains(text, "Local WIP checkpoints may remain unpublished")?;
    contains(text, "complete, currently checked source/projection unit")?;
    Ok(())
}

pub fn checkpoint(root: &Path) -> Result<(), String> {
    for path in [GUIDE, SKILL, "skills/codex-formalize/SKILL.md"] {
        let text = &read(root, path)?;
        contains(text, "make worktree-checkpoint MESSAGE=FILE")?;
        contains(text, "after every recoverable unit")?;
        contains(text, "before long checks")?;
        contains(text, "before hand-off")?;
        contains(text, "before normal end")?;
        contains(text, "WIP")?;
        contains(text, "saved bytes only")?;
        contains(text, "no heartbeat or empty commits")?;
    }
    Ok(())
}

pub fn stale(root: &Path, path: &str) -> Result<(), String> {
    let text = &read(root, path)?;
    contains(text, "make worktree-stale")?;
    contains(text, "make worktree-return")?;
    contains(text, "worktreeStaleHead")?;
    excludes(text, "make worktree-return PR=")?;
    contains(text, "WORKTREE_PATH=DIR")?;
    contains(text, "make worktree-remove")?;
    excludes(text, "the task removes the worktrees it created")?;
    excludes(text, "remove a worktree this run created")?;
    Ok(())
}

pub fn pr(root: &Path) -> Result<(), String> {
    let text = &read(root, GUIDE)?;
    contains(text, "`pr.sh` 为 `open`/`watch` 双动词")?;
    contains(text, "默认 arm auto-merge")?;
    contains(text, "`AUTO_MERGE=0` 不 arm 但仍等 CI")?;
    contains(text, "`DRAFT=1` 传 `--draft`")?;
    excludes(text, "缺省不 arm auto-merge")?;
    excludes(
        text,
        "create → App-token 隔离 → arm auto-merge → 等 required-CI 判词",
    )?;
    excludes(text, "需要重复由调用方 shell 循环")?;
    excludes(text, "单动词(`update`")?;
    Ok(())
}

pub fn observation(root: &Path, path: &str, start: &str, end: &str) -> Result<(), String> {
    let text = read(root, path)?;
    let routing = section(&text, start, end)?;
    for command in [
        "reading",
        "search",
        "statistics",
        "diff",
        "commits/PRs/issues",
        "creating/editing GitHub issues",
    ] {
        contains(routing, command)?;
    }
    contains(routing, "main checkout or a suitable existing worktree")?;
    contains(routing, "git show <commit>:<path>")?;
    contains(
        routing,
        "Never switch a shared checkout's branch for reading",
    )?;
    contains(routing, "do not require a new worktree")?;
    Ok(())
}

pub fn mutation(root: &Path, path: &str, start: &str, end: &str) -> Result<(), String> {
    let text = read(root, path)?;
    let routing = section(&text, start, end)?;
    for command in [
        "Repository edits",
        "worktree-mutating tests",
        "mutation verification",
        "checkout changes",
        "incompatible builds",
        "builds with write side effects",
    ] {
        contains(routing, command)?;
    }
    contains(routing, "first reuse a suitable linked worktree")?;
    contains(routing, "create one only when isolation is needed")?;
    contains(routing, "Builds that write are not read-only")?;
    Ok(())
}

pub fn routing(root: &Path) -> Result<(), String> {
    let skill = &read(root, SKILL)?;
    let routing = section(skill, "## Task routing", "## Conversation contract")?;
    contains(routing, "observation-only")?;
    contains(routing, "creating/editing GitHub issues")?;
    contains(routing, "no thinking files, worktree creation or build")?;
    contains(routing, "Keep the assertion record in memory")?;
    contains(routing, "do not claim a fresh Lean verification")?;
    excludes(
        skill,
        "every answer is done inside the repository worktree, as files",
    )?;
    contains(
        section(skill, "## Worktree", "## Method anchors")?,
        "first reuse a suitable linked worktree",
    )?;
    Ok(())
}

pub fn editing(root: &Path, path: &str) -> Result<(), String> {
    let text = read(root, path)?;
    let environment = section(&text, "### 0.", "### 1.")?;
    contains(environment, "Observation-only")?;
    contains(
        environment,
        "without creating a worktree or running a build",
    )?;
    contains(environment, "first reuse a suitable linked worktree")?;
    contains(environment, "create one only when isolation is needed")?;
    contains(environment, "registration")?;
    contains(environment, "branch")?;
    contains(environment, "existing material")?;
    excludes(
        environment,
        "# If not already in a dispatcher-assigned isolated lane:",
    )?;
    excludes(
        environment,
        "# If no dispatcher-assigned isolated lane exists:",
    )?;
    Ok(())
}

pub fn hotfix(root: &Path) -> Result<(), String> {
    let policy = &read(root, GUIDE)?;
    let issue = section(policy, "### 5.4", "### 5.5")?;
    let hotfix = section(policy, "### 5.5", "### 5.6")?;
    contains(issue, "仅阅读、调查或创建/编辑 GitHub issue")?;
    contains(issue, "不要求新建 worktree")?;
    contains(hotfix, "只读调查按第 6.1 条")?;
    excludes(hotfix, "未开 worktree 就写")?;
    contains(policy, "只读与 issue 操作复用现有检出")?;
    contains(
        section(policy, "**Start with compatible reuse**", "### 8.4")?,
        "observation-only tasks need no new tree or cache preparation",
    )?;
    Ok(())
}

pub fn entrance(root: &Path, path: &str) -> Result<(), String> {
    let instructions = &read(root, path)?;
    contains(instructions, "creating/editing GitHub issues")?;
    contains(
        instructions,
        "main checkout or a suitable existing worktree",
    )?;
    contains(instructions, "git show <commit>:<path>")?;
    contains(
        instructions,
        "Never switch a shared checkout's branch for reading",
    )?;
    contains(instructions, "first reuse a suitable linked worktree")?;
    contains(instructions, "create one only when isolation is needed")?;
    Ok(())
}

pub fn review_build(root: &Path) -> Result<(), String> {
    let instructions = &agent(root, REVIEW)?;
    contains(instructions, "git fetch origin dev")?;
    contains(
        instructions,
        "Do not merge, rebase, commit, reset, stash or switch branches in this worktree, and do not push",
    )?;
    contains(
        instructions,
        "Builds and tests may run in the assigned worktree",
    )?;
    contains(instructions, "must leave `git status --short` empty")?;
    contains(
        instructions,
        "`git rev-parse HEAD` equal to the assigned head",
    )?;
    excludes(instructions, "Do not fetch")?;
    excludes(instructions, "Do not run builds or tests")?;
    Ok(())
}

pub fn review_reads(root: &Path) -> Result<(), String> {
    let instructions = &agent(root, REVIEW)?;
    for command in [
        "git show <commit>:<path>",
        "git grep <pattern> <commit> -- <path>",
        "git diff <base> <head> -- <path>",
    ] {
        contains(instructions, command)?;
        // The original IndexOf returns -1 for a missing fetch. The companion row requires it.
        if instructions.find("git fetch origin dev") >= instructions.find(command) {
            return Err(format!("git fetch origin dev must precede {command}"));
        }
    }
    contains(instructions, "Do not create another worktree")?;
    contains(
        instructions,
        "including under `/tmp`, `/private/tmp` or `$TMPDIR`",
    )?;
    contains(
        instructions,
        "If a check needs another worktree, report it to the caller",
    )?;
    contains(instructions, "who follows CLAUDE.md §6.1")?;
    excludes(instructions, "git worktree add")?;
    excludes(instructions, "or create a temporary worktree")?;
    excludes(
        instructions,
        "Report checks that need writes back to the caller",
    )?;
    Ok(())
}

pub fn link(root: &Path, anchor: &str, heading: &str, count: usize) -> Result<(), String> {
    let guide = &read(root, "docs/CONTRIBUTING.md")?;
    contains(&read(root, GUIDE)?, heading)?;
    let actual = guide.matches(&format!("../CLAUDE.md#{anchor}")).count();
    if actual != count {
        return Err(format!("Expected {count}, actual {actual}"));
    }
    excludes(guide, "#61-独立-worktree-与-merged-完成态")?;
    Ok(())
}
