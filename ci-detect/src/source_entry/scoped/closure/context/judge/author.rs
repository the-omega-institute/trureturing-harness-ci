//! Candidate-owned author scan. Only the index chooses paths. Read each
//! working file just before scanning it, preserving earlier output on error.
use super::{Result, Step, scan_text};
use crate::{
    policy::{
        finding::ordinal,
        judge_inputs::{add_record, author_step},
    },
    source_entry::{ConsoleStream, capacity_audit::text_units, git, process, read_error, retired},
};
use serde::Serialize;
use std::{
    fs::OpenOptions,
    io::{BufWriter, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

#[derive(Serialize)]
struct Row<'a> {
    path: &'a str,
    messages: Vec<String>,
}

#[derive(Serialize, Default)]
struct Complete {
    files: u64,
    findings: u64,
}

fn emit(out: &mut impl Write, record: impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut *out, &record).map_err(|e| e.to_string())?;
    writeln!(out)
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())
}

fn working_text(path: &Path) -> Result<String> {
    // A tracked file can be replaced by a FIFO after staging. Never wait
    // for a writer or interpret a special file as empty input.
    let fail = |error| read_error(path, error);
    let mut input = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(fail)?;
    if !input.metadata().map_err(fail)?.is_file() {
        return Err(format!("expected a regular file at {}", path.display()));
    }
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes).map_err(fail)?;
    Ok(String::from_utf16_lossy(&text_units(&bytes)))
}

pub(super) fn scan(
    root: &Path,
    paths: impl Iterator<Item = String>,
    out: &mut impl Write,
) -> Result<()> {
    // #372: ignoring a historical pin would silently exclude package members.
    // The native author command must not download or execute the old package.
    let pinned = || {
        format!(
            "cannot certify a complete tracked surface with {}",
            git::PIN
        )
    };
    if !retired::absent(&root.join(git::PIN)) {
        return Err(pinned());
    }
    let mut selected = Vec::new();
    for path in paths {
        // An unstaged deletion must not hide the index's package inventory.
        if path == git::PIN {
            return Err(pinned());
        }
        let units: Vec<_> = path.encode_utf16().collect();
        let step = author_step(&units);
        if step != Step::Done {
            if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
                return Err(format!("invalid tracked path: {path}"));
            }
            selected.push((units, path, step));
        }
    }
    selected.sort_by(|a, b| ordinal(&a.0, &b.0).cmp(&0));
    let mut total = Complete::default();
    for (_, path, step) in selected {
        let text = working_text(&root.join(&path))?;
        let messages: Vec<_> = scan_text(step, &text)?
            .into_iter()
            .map(|m| String::from_utf16_lossy(&m))
            .collect();
        (total.files, total.findings) =
            add_record(total.files, total.findings, messages.len() as u64)
                .ok_or("surface count overflow")?;
        emit(
            out,
            Row {
                path: &path,
                messages,
            },
        )?;
    }
    // EOF alone never establishes that the candidate finished enumerating.
    emit(out, total)
}

/// Write a line per selected path and a final count after a complete scan.
pub fn scan_candidate_surface(root: &Path) -> Result<()> {
    process::check_repository_git(root)?;
    git::require_worktree_root(root)?;
    let rows = git::tracked_entries(root, &[])?;
    scan(
        root,
        rows.into_iter().map(|row| row.path),
        &mut BufWriter::new(ConsoleStream(std::io::stdout().lock())),
    )
}
