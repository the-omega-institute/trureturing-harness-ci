use crate::selftest_namespace::FileMapGlob;
use crate::{Result, policy, selftest_governance};
use serde::Deserialize;
use std::{
    env,
    io::{self, Write},
    path::Path,
    process::Command,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DataEntry {
    pattern: String,
    exclude: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    id: String,
    deferred: bool,
    case_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observations {
    canonical_filemap: String,
    canonical_domains: String,
    gid: Option<String>,
    path: Option<String>,
    data: Vec<DataEntry>,
    rules: Vec<Registration>,
}

fn ordinal_sort(strings: &mut [String]) {
    strings.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
}

fn once(host: &Path, installation: &Path) -> Result<String> {
    let observed = Command::new("dotnet")
        .arg(installation.join("managed/StrataLint.dll"))
        .args(["selftest", "--observations"])
        .env("TRURETURING_NATIVE_FORMAL_ROUTE", "1")
        .current_dir(host)
        .output()?;
    if !observed.status.success() {
        // The policy loader supplies the original diagnostic for invalid host input.
        let diagnostic = String::from_utf8(observed.stderr)?;
        return Err(diagnostic
            .trim_end_matches('\n')
            .strip_prefix("SELFTEST FAIL ")
            .unwrap_or(diagnostic.trim_end_matches('\n'))
            .to_owned()
            .into());
    }
    let facts: Observations = serde_json::from_slice(&observed.stdout)?;
    if !policy::selftest_probe_matches(
        facts.gid.as_deref().unwrap_or_default().as_bytes(),
        facts.path.as_deref().unwrap_or_default().as_bytes(),
        b"D5/S0/Carrier/Probe",
        b"D5/S0/Carrier/Probe.lean",
    ) {
        return Err("invariant mismatch".into());
    }
    let mut data = Vec::new();
    for entry in facts.data {
        let exclusions = entry
            .exclude
            .iter()
            .map(|p| FileMapGlob::compile(p))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        data.push((FileMapGlob::compile(&entry.pattern)?, exclusions));
    }
    let mut findings =
        selftest_governance::inspect(host, &installation.join("selftest-sources"), |path| {
            data.iter().any(|(pattern, exclude)| {
                pattern.matches(path) && !exclude.iter().any(|p| p.matches(path))
            })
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
    for rule in facts.rules {
        if rule.deferred {
            deferred.push(format!("{}:{}", rule.id, rule.case_id.unwrap_or_default()));
        }
        ids.push(rule.id);
    }
    ordinal_sort(&mut ids);
    ordinal_sort(&mut deferred);
    Ok(format!(
        "SELFTEST PASS\nCANONICAL_FILEMAP {}\nCANONICAL_DOMAINS {}\nGOVERNANCE tower=pass banned-api=pass banned-symbols=pass tools-namespace=pass\nRULES {}\nDEFERRED {}\n",
        crate::topology_projects::hash(facts.canonical_filemap.as_bytes()),
        crate::topology_projects::hash(facts.canonical_domains.as_bytes()),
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
