use super::{HOSTS, Path, ROOT, Result, Runner, lakefile, process, reports};
use crate::report_sources::sha256_hex;
use std::collections::HashMap;

mod profile;
const TOOL: &str = "http:trureturing-compiled-judge-runtime";

pub(super) fn read(profile: &str, run: &mut Runner<'_>) -> Result<HashMap<String, String>> {
    let (version, expected) = profile::pin(profile)?;
    let location = run(
        "mise",
        &["--no-config", "where", &format!("{TOOL}@{version}")],
        &[],
    )?;
    if location.code != 0 {
        return Err(String::from_utf8_lossy(&location.error).trim().into());
    }
    let path = String::from_utf8_lossy(&location.data);
    let dir = Path::new(path.trim_end_matches(['\r', '\n']));
    if !dir.is_absolute() {
        return Err("mise returned an invalid installation directory".into());
    }
    if path.contains('\0') {
        return Err("Null character in path. (Parameter 'path')".into());
    }
    let mut paths: Vec<_> = HOSTS
        .iter()
        .flat_map(|w| [format!("{w}/{ROOT}"), lakefile(w)])
        .collect();
    paths.sort();
    let mut records = String::new();
    let mut manifests = HashMap::new();
    for path in paths {
        let content = reports::read_shared(&dir.join(&path))?;
        records.push_str(&format!("{path}\0{}\n", sha256_hex(&content)));
        if path.ends_with("/lake-manifest.json") {
            manifests.insert(path, process::strict(&content)?.to_owned());
        }
    }
    if format!("sha256:{}", sha256_hex(records.as_bytes())) != expected {
        return Err("installed inspector inputs differ from inspector_inputs_sha256".into());
    }
    Ok(manifests)
}
