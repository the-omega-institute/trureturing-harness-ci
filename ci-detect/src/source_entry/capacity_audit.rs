//! Repository-wide audit of indexed blobs. Do not read working-tree bodies,
//! expand a tools pin, or apply the scoped current material selector.
use super::{Output, Result, git, managed_json, process};
use crate::{current_capacity, policy};
use std::path::Path;

const MAX_BATCH: usize = 512 * 1024 * 1024;
const TARGET_BATCH: usize = 8 * 1024 * 1024;
const EVALUATION_LIMIT: usize = 64 * 1024 * 1024;

fn failure(stage: &str, message: String) -> Output {
    Output {
        exit: 2,
        stderr: format!("INFRASTRUCTURE_FAILURE capacity-audit: stage={stage} {message}\n"),
        ..Output::default()
    }
}

/// The caller validates the zero-argument form before accessing the repository.
pub fn capacity_audit(root: &Path, executable: &Path) -> Output {
    let index = process::check_repository_git(root).and_then(|()| git::tracked_entries(root, &[]));
    let mut rows = match index {
        Ok(rows) => rows,
        Err(error) => return failure("index-enumeration", error),
    };
    rows.sort_by(|a, b| a.path.encode_utf16().cmp(b.path.encode_utf16()));
    let files = match read_files(&rows, |option, limit, input| {
        let output = process::run_detailed(
            root,
            "git",
            &["cat-file", option],
            input,
            process::GIT_SECONDS,
            process::Capture::Bounded(limit),
            |r| process::bounded(r, limit),
        )
        .map_err(|e| e.detail)?;
        if output.code != 0 {
            let text = String::from_utf8_lossy(&output.error);
            let message = text.trim();
            return Err(if message.is_empty() {
                format!("git cat-file {option} failed")
            } else {
                message.to_owned()
            });
        }
        Ok(output.data)
    }) {
        Ok(files) => files,
        Err(error) => return failure("file-read", error),
    };
    evaluate(root, executable, &files, process::helper)
        .unwrap_or_else(|error| failure("file-read", error))
}

// Even an empty index runs the installed evaluator. Its exit status and both
// bounded streams are settled before any diagnostics reach the console.
fn evaluate(
    root: &Path,
    executable: &Path,
    files: &[(String, u32)],
    run: impl FnOnce(&Path, &str, &[&str], &[u8], usize) -> Result<process::Output<Vec<u8>>>,
) -> Result<Output> {
    if !executable.is_absolute() || !executable.is_file() {
        return Err("missing installed audit-counts evaluator".into());
    }
    let input = managed_json::encode(&current_capacity::index_audit_request(files))?;
    let reply = run(
        root,
        executable
            .to_str()
            .ok_or("invalid admission executable path")?,
        &["audit-counts"],
        &input,
        EVALUATION_LIMIT,
    )?;
    if reply.code != 0 || !reply.error.is_empty() {
        return Err("installed audit-counts evaluation failed".into());
    }
    let mut out = Output::default();
    for (path, message) in current_capacity::index_audit_reply(&reply.data)? {
        out.exit = 1;
        out.stdout
            .extend_from_slice(format!("CAPACITY_AUDIT {path}: {message}\n").as_bytes());
    }
    Ok(out)
}

fn request(rows: &[git::Row]) -> Vec<u8> {
    let mut input = vec![];
    for row in rows {
        input.extend(
            row.oid
                .encode_utf16()
                .map(|c| if c < 128 { c as u8 } else { b'?' }),
        );
        input.push(b'\n');
    }
    input
}

// Unlike the revision reader, audit requires exactly three space-delimited
// fields and distinguishes a changed size from malformed metadata.
fn length(file: &git::Row, header: &str) -> Result<usize> {
    let mut fields = header.split(' ');
    if fields.next() == Some(&file.oid)
        && fields.next() == Some("blob")
        && let Some(raw) = fields.next()
        && fields.next().is_none()
    {
        let digits = raw.trim_end_matches('\0');
        if digits.bytes().all(|b| b.is_ascii_digit())
            && let Ok(size) = digits.parse::<i32>()
        {
            return Ok(size as usize);
        }
    }
    Err(format!(
        "git cat-file emitted invalid metadata for {}",
        file.path
    ))
}

fn read_files(
    rows: &[git::Row],
    mut git: impl FnMut(&str, usize, &[u8]) -> Result<Vec<u8>>,
) -> Result<Vec<(String, u32)>> {
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let metadata = git("--batch-check", process::GIT_LIMIT, &request(rows))?;
    let headers: Vec<_> = process::strict(&metadata)?.split('\n').collect();
    if headers.len() != rows.len() + 1 || headers.last() != Some(&"") {
        return Err("git cat-file emitted an incomplete or extra size inventory".into());
    }

    let mut files = vec![];
    let mut batch = |entries: &[git::Row], lengths: &[usize]| {
        let bytes = git("--batch", MAX_BATCH, &request(entries))?;
        parse_batch(entries, lengths, &bytes, &mut files)
    };
    let mut start = 0;
    let mut used = 0;
    let mut lengths = vec![];
    for (i, file) in rows.iter().enumerate() {
        let size = length(file, headers[i])?;
        let frame = headers[i].len() + size + 2;
        let split = policy::audit_batch(used, frame, TARGET_BATCH, MAX_BATCH).ok_or_else(|| {
            format!(
                "indexed blob exceeds the supported batch size: {}",
                file.path
            )
        })?;
        if split {
            batch(&rows[start..i], &lengths)?;
            start = i;
            lengths.clear();
            used = 0;
        }
        lengths.push(size);
        used += frame;
    }
    batch(&rows[start..], &lengths)?;
    Ok(files)
}

fn parse_batch(
    rows: &[git::Row],
    lengths: &[usize],
    mut bytes: &[u8],
    files: &mut Vec<(String, u32)>,
) -> Result<()> {
    for (file, &expected) in rows.iter().zip(lengths) {
        let path = &file.path;
        let end = bytes
            .iter()
            .position(|&b| b == b'\n')
            .ok_or_else(|| format!("git cat-file omitted metadata for {path}"))?;
        let size = length(file, process::strict(&bytes[..end])?)?;
        if size != expected {
            return Err(format!("indexed blob size changed for {path}"));
        }
        let start = end + 1;
        let stop = policy::git_batch_end(start, size, bytes.len())
            .filter(|&i| policy::git_batch_boundary(false, true, bytes[i] as i32))
            .ok_or_else(|| format!("git cat-file emitted truncated content for {path}"))?;
        let text = text_units(&bytes[start..stop]);
        files.push((path.clone(), policy::artifact_lines(&text) as u32));
        bytes = &bytes[stop + 1..];
    }
    if !bytes.is_empty() {
        return Err("git cat-file emitted unexpected trailing content".into());
    }
    Ok(())
}

// StreamReader detects UTF-8/16/32 BOMs and replaces malformed content.
// The capacity audit counts lines. The author scanner needs the decoded text.
pub(super) fn text_units(bytes: &[u8]) -> Vec<u16> {
    if let [0xff, 0xfe, 0, 0, ..] | [0, 0, 0xfe, 0xff, ..] = bytes {
        let mut text = Vec::new();
        for chunk in bytes[4..].chunks(4) {
            let scalar = <[u8; 4]>::try_from(chunk)
                .ok()
                .map(|word| {
                    if bytes[0] == 0xff {
                        u32::from_le_bytes(word)
                    } else {
                        u32::from_be_bytes(word)
                    }
                })
                .and_then(char::from_u32)
                .unwrap_or(char::REPLACEMENT_CHARACTER);
            text.extend_from_slice(scalar.encode_utf16(&mut [0; 2]));
        }
        text
    } else if let [0xff, 0xfe, ..] | [0xfe, 0xff, ..] = bytes {
        bytes[2..]
            .chunks(2)
            .map(|chunk| match chunk {
                [a, b] if bytes[0] == 0xff => u16::from_le_bytes([*a, *b]),
                [a, b] => u16::from_be_bytes([*a, *b]),
                _ => 0xfffd,
            })
            .collect()
    } else {
        String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .encode_utf16()
            .collect()
    }
}

#[cfg(test)]
mod tests;
