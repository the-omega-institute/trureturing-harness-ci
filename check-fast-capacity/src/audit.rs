use crate::{
    index::{Access, File},
    policy,
};
use std::{collections::HashMap, path::Path};

fn structural_exclusion(path: &str) -> bool {
    policy::structural_exclusion(
        path.starts_with("docs/develop/"),
        path == "lake-manifest.json",
        path == "Meta/BACKFILL.yaml",
        path.starts_with("Meta/Digestion/backfill/")
            || path.starts_with("Meta/Digestion/atoms/sha256/"),
        path.starts_with("Golden/Frozen/state/"),
        path.starts_with("Blueprint/"),
        path.ends_with(".md"),
    )
}

fn problem_dossier(path: &str) -> bool {
    // The original regex ends in '$', which accepts a single terminal LF.
    path.strip_suffix('\n')
        .unwrap_or(path)
        .strip_prefix("Problems/")
        .and_then(|s| s.strip_suffix(".md"))
        .is_some_and(|s| {
            s.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        })
}

fn exclusions(path: &str) -> u32 {
    let structural = structural_exclusion(path);
    let dossier = problem_dossier(path);
    let extension = path.rsplit_once('.').map_or("", |(_, ext)| ext);
    let library = path.starts_with("Library/") && extension.eq_ignore_ascii_case("md");
    let data = matches!(
        extension.to_ascii_lowercase().as_str(),
        "json"
            | "jsonl"
            | "ndjson"
            | "json5"
            | "jsonc"
            | "yaml"
            | "yml"
            | "toml"
            | "csv"
            | "tsv"
            | "xml"
            | "trx"
            | "b64"
    );
    policy::capacity_exclusions(structural, dossier, library, path == "CLAUDE.md", data)
}

pub const HARD: u32 = 1000;
pub const LIMIT: u32 = 96;
pub const TOLERANCE: u32 = 192;

pub fn inspect(files: &[File]) -> Vec<(String, String)> {
    let mut findings = Vec::new();
    let mut directories = HashMap::<&str, u32>::new();
    for (path, text) in files {
        let skip = exclusions(path);
        if skip & 2 == 0 {
            let count = policy::artifact_lines(&text.encode_utf16().collect::<Vec<_>>()) as u32;
            if policy::capacity_audit_blocks(count, HARD, false, TOLERANCE) {
                findings.push((
                    path.clone(),
                    format!("artifact spans {count} lines (hard limit {HARD})"),
                ));
            }
        }
        if skip & 1 == 0 {
            let dir = path.rsplit_once('/').map_or(".", |(s, _)| s);
            *directories.entry(dir).or_default() += 1;
        }
    }
    let mut directories = directories.into_iter().collect::<Vec<_>>();
    directories.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    for (dir, count) in directories {
        if policy::capacity_audit_blocks(count, HARD, true, TOLERANCE) {
            findings.push((dir.to_owned(),format!("directory contains {count} files (admission limit {LIMIT}, repository tolerance {TOLERANCE}; split per CLAUDE.md 8)")));
        }
    }
    findings
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Output {
    pub exit: i32,
    pub stdout: String,
    pub stderr: String,
}

fn failure(stage: &str, message: &str) -> Output {
    Output {
        exit: policy::command_status(false, true, 0),
        stderr: format!("INFRASTRUCTURE_FAILURE capacity-audit: stage={stage} {message}\n"),
        ..Output::default()
    }
}

pub fn run(root: &Path, args: &[&str], access: &mut impl Access) -> Output {
    if !args.is_empty() {
        return Output {
            exit: policy::command_status(true, false, 0),
            stderr: "USAGE: StrataLint capacity-audit\n".into(),
            ..Output::default()
        };
    }
    let entries = match access.enumerate(root) {
        Ok(entries) => entries,
        Err(e) => return failure("index-enumeration", e.message()),
    };
    let files = match access.read(root, &entries) {
        Ok(files) => files,
        Err(e) => return failure("file-read", e.message()),
    };
    let mut findings = inspect(&files);
    findings.sort_by(|(p, a), (q, b)| {
        p.encode_utf16()
            .cmp(q.encode_utf16())
            .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
    });
    let exit = policy::command_status(false, false, findings.len());
    let stdout = findings
        .into_iter()
        .map(|(path, message)| format!("CAPACITY_AUDIT {path}: {message}\n"))
        .collect();
    Output {
        exit,
        stdout,
        stderr: String::new(),
    }
}

// Dispatch from the original argv boundary into the production environment.
pub fn dispatch(
    root: &Path,
    argv: &[&str],
    access: &mut impl Access,
    out: &mut dyn std::io::Write,
    err: &mut dyn std::io::Write,
) -> Option<i32> {
    let ["capacity-audit", tail @ ..] = argv else {
        return None;
    };
    let result = run(root, tail, access);
    let output = out
        .write_all(result.stdout.as_bytes())
        .and_then(|()| err.write_all(result.stderr.as_bytes()));
    if let Err(e) = output {
        let _ = writeln!(err, "INFRASTRUCTURE_FAILURE output: {e}");
        return Some(2);
    }
    Some(result.exit)
}
