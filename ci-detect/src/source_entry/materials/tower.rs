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
