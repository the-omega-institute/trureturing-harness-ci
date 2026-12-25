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
        crate::hash(manifest.text.as_bytes()),
        crate::hash(canonical_domains.as_bytes()),
        ids.join(","),
        deferred.join(",")
    ))
}

fn repeat() -> Result<i32> {
    let executable = env::current_exe()?;
    let installation = executable
        .parent()
        .ok_or("missing admission installation")?;
    let host = env::current_dir()?;
    let first = once(&host, installation)?;
    let second = once(&host, installation)?;
    if !policy::selftest_bytes_equal(first.as_bytes(), second.as_bytes()) {
        eprintln!("SELFTEST FAIL repeated output differs");
        return Ok(1);
    }
    io::stdout().lock().write_all(first.as_bytes())?;
    Ok(0)
}

pub fn run() -> i32 {
    repeat().unwrap_or_else(|error| {
        eprintln!("SELFTEST FAIL {error}");
        2
    })
}
