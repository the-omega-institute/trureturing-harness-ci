use crate::{Result, policy, selftest_governance};
use serde::Deserialize;
use std::{
    env,
    io::{self, Write},
    path::Path,
};

pub(crate) const RULES: &str = include_str!("../selftest-rules.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    id: String,
    deferred: bool,
    case_id: Option<String>,
}

fn ordinal_sort(strings: &mut [String]) {
    strings.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
}

fn once(host: &Path, installation: &Path) -> Result<String> {
    let manifest = crate::filemap::read_filemap()?;
    let (domains, canonical_domains) = crate::filemap::read_domains()?;
    let (gid, path) =
        crate::formal_route::probe(domains.get("Carrier").cloned()).ok_or("invariant mismatch")?;
    if !policy::selftest_probe_matches(
        gid.as_bytes(),
        path.as_bytes(),
        b"D5/S0/Carrier/Probe",
        b"D5/S0/Carrier/Probe.lean",
    ) {
        return Err("invariant mismatch".into());
    }
    let mut findings =
        selftest_governance::inspect(host, &installation.join("selftest-sources"), |path| {
            manifest.is_data(path)
        })?;
    if !findings.is_empty() {
        ordinal_sort(&mut findings);
        return Err(format!(
            "governance={}",
            findings.join("\nSELFTEST FAIL governance=")
        )
        .into());
    }
    transcript(&manifest.text, &canonical_domains)
}

fn transcript(filemap: &str, domains: &str) -> Result<String> {
    let mut ids = Vec::new();
    let mut deferred = Vec::new();
    let rules: Vec<Registration> = serde_json::from_str(RULES)?;
    for rule in rules {
        if rule.deferred {
            deferred.push(format!("{}:{}", rule.id, rule.case_id.unwrap_or_default()));
        }
        ids.push(rule.id);
    }
    ordinal_sort(&mut ids);
    ordinal_sort(&mut deferred);
    Ok(format!(
        "SELFTEST PASS\nCANONICAL_FILEMAP {}\nCANONICAL_DOMAINS {}\nGOVERNANCE tower=pass banned-api=pass banned-symbols=pass tools-namespace=pass\nRULES {}\nDEFERRED {}\n",
        crate::hash(filemap.as_bytes()),
        crate::hash(domains.as_bytes()),
        ids.join(","),
        deferred.join(",")
    ))
}

fn installed() -> Result<i32> {
    let executable = env::current_exe()?;
    let installation = executable
        .parent()
        .ok_or("missing admission installation")?;
    let host = env::current_dir()?;
    repeat(
        || once(&host, installation),
        |bytes| io::stdout().lock().write_all(bytes),
        |message| eprint!("{message}"),
    )
}

fn repeat(
    mut observe: impl FnMut() -> Result<String>,
    output: impl FnOnce(&[u8]) -> io::Result<()>,
    diagnostic: impl FnOnce(&str),
) -> Result<i32> {
    let first = observe()?;
    let second = observe()?;
    if !policy::selftest_bytes_equal(first.as_bytes(), second.as_bytes()) {
        diagnostic("SELFTEST FAIL repeated output differs\n");
        return Ok(1);
    }
    output(first.as_bytes())?;
    Ok(0)
}

pub fn run() -> i32 {
    installed().unwrap_or_else(|error| {
        eprintln!("SELFTEST FAIL {error}");
        2
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observe_pair(second: Result<String>) -> (Result<i32>, Vec<u8>, String) {
        let mut reads = [transcript("map", "domains"), second].into_iter();
        let mut stdout = Vec::new();
        let mut stderr = String::new();
        let result = repeat(
            || reads.next().expect("only two observations"),
            |bytes| stdout.write_all(bytes),
            |message| stderr.push_str(message),
        );
        assert_eq!(reads.len(), 0, "the second observation must be read");
        (result, stdout, stderr)
    }

    #[test]
    fn identical_reads_emit_the_success_transcript_once() {
        let expected = transcript("map", "domains").unwrap();
        assert!(expected.starts_with("SELFTEST PASS\nCANONICAL_FILEMAP "));
        let (status, stdout, stderr) = observe_pair(transcript("map", "domains"));
        assert_eq!(status.unwrap(), 0);
        assert_eq!(stdout, expected.as_bytes());
        assert!(stderr.is_empty());
    }

    #[test]
    fn changed_second_read_withholds_success_and_exits_one() {
        let (status, stdout, stderr) = observe_pair(transcript("map", "Domains"));
        assert_eq!(status.unwrap(), 1);
        assert!(stdout.is_empty());
        assert_eq!(stderr, "SELFTEST FAIL repeated output differs\n");
    }

    #[test]
    fn second_read_error_propagates_without_publishing_the_first_read() {
        let (status, stdout, stderr) = observe_pair(Err("second read failed".into()));
        assert_eq!(status.unwrap_err().to_string(), "second read failed");
        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
    }
}
