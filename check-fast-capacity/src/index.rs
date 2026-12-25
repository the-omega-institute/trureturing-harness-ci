//! The audit reads the index, even if the working copy no longer exists.
use crate::{Result, policy, process};
use std::{collections::HashSet, io::BufRead, path::Path};

pub const MAX_BATCH: usize = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub oid: String,
}

pub type File = (String, String);

pub trait Access {
    fn enumerate(&mut self, root: &Path) -> Result<Vec<Entry>>;
    fn read(&mut self, root: &Path, entries: &[Entry]) -> Result<Vec<File>>;
}

pub struct Index;
impl Access for Index {
    fn enumerate(&mut self, root: &Path) -> Result<Vec<Entry>> {
        process::check_repository_git(root)?;
        process::run_for(
            root,
            &["ls-files", "--stage", "-z"],
            &[],
            process::Capture::Streaming(process::GIT_LIMIT),
            |reader| parse_entries(reader),
        )?
        .success("git ls-files --stage failed")
    }

    fn read(&mut self, root: &Path, entries: &[Entry]) -> Result<Vec<File>> {
        read_files(entries, MAX_BATCH, |arg, limit, input| {
            process_reply(arg, invoke(root, arg, limit, input)?)
        })
    }
}

pub fn parse_entries(mut reader: impl BufRead) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let mut paths = HashSet::new();
    let mut bytes = Vec::new();
    while reader
        .read_until(0, &mut bytes)
        .map_err(|e| e.to_string())?
        != 0
    {
        if bytes.pop() != Some(0) {
            return Err("git index emitted an unterminated entry".into());
        }
        let tab = bytes
            .iter()
            .position(|&c| c == b'\t')
            .filter(|i| *i != 0)
            .ok_or("git index emitted invalid metadata")?;
        let mut fields = process::strict(&bytes[..tab])?.split(' ');
        let path = process::strict(&bytes[tab + 1..])?.to_owned();
        let _mode = fields.next();
        let oid = fields.next().unwrap_or_default();
        if !policy::stage_zero(
            fields.next() == Some("0"),
            fields.next().is_some(),
            !paths.insert(path.clone()),
        ) {
            return Err(format!("unmerged or duplicate repository entry: {path}").into());
        }
        entries.push(Entry {
            path,
            oid: oid.to_owned(),
        });
        bytes.clear();
    }
    entries.sort_by(|a, b| a.path.encode_utf16().cmp(b.path.encode_utf16()));
    Ok(entries)
}

pub fn invoke(
    root: &Path,
    option: &str,
    limit: usize,
    input: &[u8],
) -> Result<process::Output<Vec<u8>>> {
    process::run_for(
        root,
        &["cat-file", option],
        input,
        process::Capture::Bounded(limit),
        |reader| process::bounded(reader, limit),
    )
}

pub fn process_reply(option: &str, result: process::Output<Vec<u8>>) -> Result<Vec<u8>> {
    if result.code != 0 {
        let text = String::from_utf8_lossy(&result.error);
        let msg = text.trim();
        return Err(if msg.is_empty() {
            format!("git cat-file {option} failed")
        } else {
            msg.to_owned()
        }
        .into());
    }
    Ok(result.data)
}

fn request(rows: &[Entry]) -> Vec<u8> {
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
fn length(file: &Entry, header: &str) -> Result<usize> {
    let mut fields = header.split(' ');
    let object = fields.next() == Some(&file.oid);
    let blob = fields.next() == Some("blob");
    let raw = fields.next();
    if policy::blob_fields(object, blob, raw.is_some(), fields.next().is_some())
        && let Some(size) =
            raw.and_then(|s| policy::byte_count(s.trim_end_matches('\0').as_bytes()))
    {
        return Ok(size);
    }
    Err(format!("git cat-file emitted invalid metadata for {}", file.path).into())
}

pub fn read_files(
    rows: &[Entry],
    maximum: usize,
    mut git: impl FnMut(&str, usize, &[u8]) -> Result<Vec<u8>>,
) -> Result<Vec<File>> {
    if maximum == 0 {
        return Err("maximum batch size must be positive".into());
    }
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let metadata = git("--batch-check", process::GIT_LIMIT, &request(rows))?;
    let headers: Vec<_> = process::strict(&metadata)?.split('\n').collect();
    if !policy::inventory_size(rows.len(), headers.len(), headers.last() == Some(&"")) {
        return Err("git cat-file emitted an incomplete or extra size inventory".into());
    }

    let mut files = vec![];
    let mut batch = |entries: &[Entry], lengths: &[usize]| {
        let bytes = git("--batch", maximum, &request(entries))?;
        parse_batch(entries, lengths, &bytes, &mut files)
    };
    let mut start = 0;
    let mut used = 0;
    let mut lengths = vec![];
    for (i, file) in rows.iter().enumerate() {
        let size = length(file, headers[i])?;
        let frame = headers[i].len() + size + 2;
        let split = policy::audit_batch(used, frame, maximum, maximum).ok_or_else(|| {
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
    rows: &[Entry],
    lengths: &[usize],
    mut bytes: &[u8],
    files: &mut Vec<File>,
) -> Result<()> {
    for (file, &expected) in rows.iter().zip(lengths) {
        let path = &file.path;
        let end = bytes
            .iter()
            .position(|&b| b == b'\n')
            .ok_or_else(|| format!("git cat-file omitted metadata for {path}"))?;
        let size = length(file, process::strict(&bytes[..end])?)?;
        if size != expected {
            return Err(format!("indexed blob size changed for {path}").into());
        }
        let start = end + 1;
        let stop = policy::batch_body(expected, size, start, bytes)
            .ok_or_else(|| format!("git cat-file emitted truncated content for {path}"))?;
        files.push((path.clone(), decode_text(&bytes[start..stop])));
        bytes = &bytes[stop + 1..];
    }
    if !bytes.is_empty() {
        return Err("git cat-file emitted unexpected trailing content".into());
    }
    Ok(())
}

/// Decode file text with the same BOM detection and replacement behavior
/// for indexed blobs and the suite's staged policy inputs.
pub fn decode_text(bytes: &[u8]) -> String {
    String::from_utf16_lossy(&text_units(bytes))
}

// StreamReader detects UTF-8/16/32 BOMs and replaces malformed content.
// Preserve complete decoded content, including the final newline.
fn text_units(bytes: &[u8]) -> Vec<u16> {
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
