//! Optional installed TOWER projection used by SL-019. SL-015 owns errors in
//! the declaration and published member. Process failures remain observable.
use super::{
    REGISTRY, Result, Snapshot, declaration_for, member, patterns, process, published_hashes,
};
use crate::source_entry::{git::PIN, managed_json};
use std::{path::Path, sync::Arc};
const TOWER: &str = "tools/TOWER.yaml";

fn declared(text: &str) -> Result<bool> {
    let check = declaration_for(text, REGISTRY, "SL-015")?;
    let (includes, _) = patterns(check.materials)?;
    let (_, exclude) = patterns(check.material_excludes)?;
    if includes
        .iter()
        .filter(|p| !p.contains('*'))
        .any(|p| exclude.iter().any(|e| e.matches(p)))
    {
        return Ok(false);
    }
    Ok(includes.iter().any(|s| s == TOWER))
}

pub(in crate::source_entry) fn published_tower(
    snapshot: &Snapshot,
    managed: &Path,
) -> Result<Option<Arc<[u8]>>> {
    let Some(file) = snapshot.files.get(REGISTRY) else {
        return Ok(None);
    };
    let text = process::strict(file.bytes())?;
    if !declared(text).unwrap_or(false) {
        return Ok(None);
    }
    let indexed = |p: &str| snapshot.index_mode(p).is_some();
    let local = snapshot.files.contains_key(TOWER);
    let program = managed.with_file_name("trureturing-admission");
    let name = program
        .to_str()
        .ok_or("invalid admission executable path")?;
    if snapshot.files.contains_key(PIN) || indexed(PIN) {
        if local {
            return Ok(None);
        }
        let Some(pin) = snapshot.files.get(PIN).and_then(|f| f.body.as_deref()) else {
            return Ok(None);
        };
        let request = managed_json::encode(&serde_json::json!({
            "pin":process::strict(pin)?,
            "tracked":indexed(TOWER),
            "observed":snapshot.inventory.contains_key(TOWER)
        }))?;
        let reply = process::helper(managed, name, &["published-tower"], &request, 64 * 1024)?;
        if reply.code != 0 || !matches!(serde_json::from_slice::<bool>(&reply.data), Ok(true)) {
            return Ok(None);
        }
    }
    let Some(hash) = published_hashes(text)
        .ok()
        .and_then(|mut m| m.remove(TOWER))
    else {
        return Ok(None);
    };
    if !program.is_absolute() || !program.is_file() {
        return Err("missing installed material source selector".into());
    }
    let input = managed_json::encode(&serde_json::json!([{
        "local":local,"indexed":indexed(TOWER),"analyzer":false,"issued":true
    }]))?;
    let reply = process::helper(
        managed,
        name,
        &["material-sources"],
        &input,
        64 * 1024 * 1024,
    )?;
    if reply.code != 0 || !reply.error.is_empty() {
        return Err("installed material source selection failed".into());
    }
    let Ok(choices) = serde_json::from_slice::<Option<Vec<i32>>>(&reply.data) else {
        return Ok(None);
    };
    match choices.as_deref() {
        Some([2]) => Ok(member(managed, TOWER, &hash, false).ok()),
        Some([0 | 1 | 3]) => Ok(None),
        _ => Err("invalid installed material source selection".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{report_sources::sha256_hex, source_entry::snapshot::Entry};
    use serde_json::{Value, json};

    #[test]
    #[ignore = "requires the installed admission package"]
    fn installed_published_tower_contract() {
        let root =
            Path::new(&std::env::var_os("RUNNER_TEMP").expect("RUNNER_TEMP")).join("installed");
        assert!(root.is_absolute());
        let managed = root.join("managed");
        let bytes = std::fs::read(managed.join("CheckMaterials").join(TOWER)).unwrap();
        let digest = sha256_hex(&bytes);
        let entry = |text: &str| Entry {
            body: Some(Arc::from(text.as_bytes())),
            identity: None,
            mode: "100644",
        };
        let snapshot = |materials: &[&str], hash: &str| {
            let registration = json!({
                "schema": "ci-check-input-registration-v2",
                "checks": [{"id": "SL-015", "materials": materials, "material_excludes": []}],
                "published_materials": {(TOWER): hash}
            });
            let mut s = Snapshot::default();
            s.files
                .insert(REGISTRY.into(), entry(&registration.to_string()));
            s
        };
        let check = |s: &Snapshot, expected: bool, case: &str| {
            let actual = published_tower(s, &managed).unwrap();
            assert_eq!(actual.is_some(), expected, "{case}");
            if let Some(raw) = actual {
                assert!(
                    raw.as_ref() == bytes.as_slice(),
                    "{case}: wrong TOWER bytes"
                );
            }
        };

        let glob = "tools/*.yaml";
        check(&snapshot(&[], &digest), false, "not declared");
        check(&snapshot(&[glob], &digest), false, "glob only");
        check(&snapshot(&[glob, TOWER], &digest), true, "glob and literal");
        check(&snapshot(&[TOWER], &"0".repeat(64)), false, "wrong digest");
        let mut s = snapshot(&[TOWER], &digest);
        check(&s, true, "literal");
        s.inventory.insert(TOWER.into(), Some("100644".into()));
        check(&s, false, "indexed but absent");
        s.inventory.insert(TOWER.into(), None);
        check(&s, true, "observed without pin");
        s.files.insert(TOWER.into(), entry("local\n"));
        check(&s, false, "local");

        let mut pinned = snapshot(&[TOWER], &digest);
        pinned.inventory.insert(PIN.into(), Some("100644".into()));
        check(&pinned, false, "indexed but absent pin");
        let unknown = json!({"sha256": "f".repeat(64)});
        pinned.files.insert(PIN.into(), entry(&unknown.to_string()));
        check(&pinned, false, "unrecognized pin");

        let fixtures: Value =
            serde_json::from_str(include_str!("../../../tests/protected-delta.json")).unwrap();
        let mut counts = [0, 0];
        for archive in fixtures["archives"].as_array().unwrap() {
            let Some(expected) = archive["tower"].as_bool() else {
                continue;
            };
            counts[usize::from(expected)] += 1;
            let tag = archive["tag"].as_str().unwrap();
            let pin = json!({"sha256": archive["sha256"].as_str().unwrap()});
            let mut s = snapshot(&[TOWER], &digest);
            s.files.insert(PIN.into(), entry(&pin.to_string()));
            check(&s, expected, tag);
            s.inventory.insert(TOWER.into(), None);
            check(&s, false, "observed with pin");
            s.inventory.insert(TOWER.into(), Some("100644".into()));
            check(&s, false, "indexed with pin");
            s.inventory.shift_remove(TOWER);
            s.files.insert(TOWER.into(), entry("local\n"));
            check(&s, false, "local with pin");
        }
        assert_eq!(counts, [1, 3]);
    }
}
