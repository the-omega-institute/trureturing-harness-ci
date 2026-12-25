//! Protected tree selection. Returned indices reference the original Git rows.
use crate::{admission_plane::Pattern, policy};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const PIN: &str = "Meta/tools-release.json";

pub(crate) fn document(path: &str) -> bool {
    if path == "Meta/FILEMAP.toml" {
        return true;
    }
    path.strip_prefix("Meta/FILEMAP.")
        .and_then(|s| s.strip_suffix(".toml"))
        .is_some_and(|s| {
            s.split('.').all(|part| {
                part.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        })
}

#[derive(Deserialize)]
pub(crate) struct Row {
    pub(crate) path: String,
    pub(crate) oid: String,
    pub(crate) requested: bool,
    pub(crate) link: bool,
}
#[derive(Deserialize)]
pub(crate) struct Projection {
    pub(crate) rows: Vec<Row>,
    pub(crate) hashing: bool,
}

fn project(input: &Projection) -> [Vec<usize>; 2] {
    let mut kept = vec![];
    let mut ids = HashSet::new();
    for (i, row) in input.rows.iter().enumerate() {
        if policy::git_keep_body(
            row.requested,
            row.path == PIN,
            row.link,
            document(&row.path),
        ) {
            kept.push(i);
            ids.insert(&row.oid);
        }
    }
    // A later selected alias still needs the first representative of its object.
    let mut seen = HashSet::new();
    let objects = input
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            policy::git_fetch_object(
                ids.contains(&row.oid),
                input.hashing,
                false,
                !seen.insert(&row.oid),
            )
            .then_some(i)
        })
        .collect();
    [kept, objects]
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ProjectionPlan {
    pub(crate) objects: Vec<usize>,
    pub(crate) retain: Vec<usize>,
    pub(crate) request: String,
    pub(crate) rows: Vec<policy::snapshot::Delivery>,
}

pub(crate) fn project_rows(input: Projection) -> Result<ProjectionPlan, i32> {
    use policy::snapshot::{PathFacts, batch, deliveries};

    let [kept, objects] = project(&input);
    // As in the reader, retention is by path, even for repeated tree records.
    // Digest-only objects go into the batch but never into the retained set.
    let paths: HashSet<_> = kept.iter().map(|&i| &input.rows[i].path).collect();
    let mut first = HashMap::new();
    let mut retained = HashSet::new();
    let mut facts = Vec::new();
    for (i, row) in input.rows.iter().enumerate() {
        let keep = paths.contains(&row.path);
        if keep {
            retained.insert(&row.oid);
        }
        facts.push(PathFacts {
            first: *first.entry(&row.oid).or_insert(i),
            retained: keep,
            units: row.oid.encode_utf16().count().try_into().map_err(|_| -1)?,
            link: row.link,
        });
    }

    let ids: Vec<_> = objects
        .iter()
        .map(|&i| {
            let id = &input.rows[i].oid;
            (i, id.as_bytes(), retained.contains(id))
        })
        .collect();
    let (request, retain) = batch(&ids);
    Ok(ProjectionPlan {
        objects,
        retain,
        request: String::from_utf8(request).map_err(|_| -1)?,
        rows: deliveries(&facts, input.hashing).ok_or(-1)?,
    })
}

#[derive(Deserialize)]
struct Selection {
    paths: Vec<String>,
    specs: Vec<String>,
    links: Option<HashSet<usize>>,
}

pub(crate) fn select_members(paths: Vec<String>, specs: Vec<String>) -> Result<Vec<String>, i32> {
    if specs.is_empty() {
        return Ok(paths);
    }
    let input = Selection {
        paths,
        specs,
        links: None,
    };
    select(&input)
        .into_iter()
        .map(|index| input.paths.get(index as usize).cloned().ok_or(index))
        .collect()
}

fn select(input: &Selection) -> Vec<i32> {
    let rules: Vec<_> = input
        .specs
        .iter()
        .map(|s| {
            s.strip_prefix(":(glob)")
                .map(|pattern| Pattern::parse(pattern, false))
        })
        .collect();
    let mut selected = vec![];
    let mut include_policy = false;
    for (i, path) in input.paths.iter().enumerate() {
        let mut keep = false;
        for (j, rule) in rules.iter().enumerate() {
            keep = match rule {
                Some(Ok(pattern)) => pattern.matches(path),
                // Preserve Any's short-circuiting when an earlier rule matched.
                Some(Err(_)) => return vec![-1 - j as i32],
                None => {
                    let spec = &input.specs[j];
                    let literal = spec.strip_prefix(":(literal)").unwrap_or(spec);
                    path.strip_prefix(literal).is_some_and(|rest| {
                        rest.is_empty() || literal.ends_with('/') || rest.starts_with('/')
                    })
                }
            };
            if keep {
                break;
            }
        }
        if keep || (input.links.is_some() && path == PIN) {
            selected.push(i as i32);
            include_policy |= input.links.as_ref().is_some_and(|links| links.contains(&i));
        }
    }
    if include_policy {
        let mut seen: HashSet<_> = selected.iter().map(|&i| &input.paths[i as usize]).collect();
        for (i, path) in input.paths.iter().enumerate() {
            if document(path) && seen.insert(path) {
                selected.push(i as i32);
            }
        }
    }
    selected
}

#[derive(Deserialize)]
struct Referents {
    paths: Vec<String>,
    retained: HashSet<String>,
    targets: HashSet<String>,
}
fn expand(input: Referents) -> Vec<usize> {
    input
        .paths
        .iter()
        .enumerate()
        .filter_map(|(i, path)| {
            let exact = input.targets.contains(path);
            let child = path
                .match_indices('/')
                .any(|(n, _)| input.targets.contains(&path[..n]));
            policy::git_scope_referent(input.retained.contains(path), exact, child).then_some(i)
        })
        .collect()
}

#[derive(Deserialize)]
struct Objects {
    ids: Vec<String>,
    loaded: HashSet<String>,
}
fn missing(input: Objects) -> Vec<usize> {
    let mut seen = HashSet::new();
    input
        .ids
        .iter()
        .enumerate()
        .filter_map(|(i, id)| {
            policy::git_fetch_object(true, false, input.loaded.contains(id), !seen.insert(id))
                .then_some(i)
        })
        .collect()
}

pub(crate) fn run(operation: i32, data: &[u8]) -> Result<Vec<u8>, i32> {
    match operation {
        4 => serde_json::to_vec(&project(&serde_json::from_slice(data).map_err(|_| -1)?)),
        5 => serde_json::to_vec(&select(&serde_json::from_slice(data).map_err(|_| -1)?)),
        6 => serde_json::to_vec(&expand(serde_json::from_slice(data).map_err(|_| -1)?)),
        7 => serde_json::to_vec(&missing(serde_json::from_slice(data).map_err(|_| -1)?)),
        11 => {
            let input = serde_json::from_slice(data).map_err(|_| -1)?;
            serde_json::to_vec(&project_rows(input)?)
        }
        _ => return Err(-1),
    }
    .map_err(|_| -1)
}

/// # Safety
/// The caller provides len readable UTF-16 units for the Git entry mode.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_git_projection_mode_v1(
    mode: *const u16,
    len: i32,
    blob: i32,
    sized: i32,
) -> i32 {
    if mode.is_null() || !mode.is_aligned() || len != 6 {
        return 0;
    }
    let units = unsafe { std::slice::from_raw_parts(mode, 6) };
    policy::git_entry_mode(
        units == b"100644".map(u16::from),
        units == b"100755".map(u16::from),
        units == b"120000".map(u16::from),
        blob == 1,
        sized == 1,
    ) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn trureturing_git_snapshot_v1(operation: u32, flags: u32, oid_units: u32) -> u32 {
    use policy::snapshot;
    let bit = |mask| flags & mask != 0;
    match operation {
        0 if flags < 32 && oid_units == 0 => {
            snapshot::current(bit(1), bit(2), bit(4), bit(8), bit(16))
        }
        1 if flags < 8 && oid_units == 0 => snapshot::read(bit(1), bit(2), bit(4)),
        2 if flags < 8 && oid_units == 0 => u32::from(snapshot::retain(bit(1), bit(2), bit(4))),
        3 if flags < 2 => snapshot::protected(bit(1), oid_units),
        _ => u32::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_and_deliveries_follow_the_two_projection_lists() {
        let id = "a".repeat(40);
        let wide = "c".repeat(64);
        for hashing in [false, true] {
            let input = serde_json::json!({"hashing":hashing,"rows":[
                {"path":"A","oid":id,"requested":false,"link":false},
                {"path":"Meta/FILEMAP.0.toml","oid":"skip","requested":false,"link":false},
                {"path":"Meta/FILEMAP.docs.toml","oid":wide,"requested":false,"link":false},
                {"path":"Meta/tools-release.json","oid":wide,"requested":false,"link":false},
                {"path":"link","oid":"target","requested":false,"link":true},
                {"path":"selected","oid":id,"requested":true,"link":false}
            ]});
            let bytes = serde_json::to_vec(&input).unwrap();
            let [kept, objects]: [Vec<usize>; 2] =
                serde_json::from_slice(&run(4, &bytes).unwrap()).unwrap();
            let plan: serde_json::Value =
                serde_json::from_slice(&run(11, &bytes).unwrap()).unwrap();
            assert_eq!(plan["Objects"], serde_json::json!(objects));
            assert_eq!(plan["Retain"], serde_json::json!([0, 2, 4]));
            let extra = if hashing { "skip\n" } else { "" };
            assert_eq!(plan["Request"], format!("{id}\n{extra}{wide}\ntarget\n"));
            let rows = plan["Rows"].as_array().unwrap();
            assert_eq!(rows.len(), 6);
            for (i, first) in [0, 1, 2, 2, 4, 0].into_iter().enumerate() {
                assert_eq!(
                    rows[i],
                    serde_json::json!({
                        "Body": kept.contains(&i).then_some(first),
                        "Sha1": i == 0 || i == 5,
                        "Digest": hashing.then_some(first),
                        "Target": (i == 4).then_some(first),
                    })
                );
            }
        }
    }

    #[test]
    fn excluded_rows_need_no_batch_and_ids_use_utf16_length() {
        for rows in [
            vec![],
            vec![serde_json::json!(
                {"path":"excluded","oid":"x","requested":false,"link":false}
            )],
        ] {
            let input = serde_json::json!({"rows":rows,"hashing":false});
            let plan = project_rows(serde_json::from_value(input).unwrap()).unwrap();
            assert!(plan.objects.is_empty() && plan.retain.is_empty() && plan.request.is_empty());
            assert_eq!(plan.rows.len(), rows.len());
            assert!(
                plan.rows
                    .iter()
                    .all(|r| r.body.is_none() && r.digest.is_none())
            );
        }

        let id = "𐀀".repeat(20);
        let data = serde_json::json!({"hashing":true,"rows":[
            {"path":"x","oid":id,"requested":false,"link":false}
        ]});
        let plan = project_rows(serde_json::from_value(data).unwrap()).unwrap();
        assert_eq!(plan.request, format!("{id}\n"));
        assert!(plan.rows[0].sha1);
        assert!(plan.retain.is_empty());
        assert_eq!(plan.rows[0].digest, Some(0));
        assert!(run(11, br#"{"rows":[{}],"hashing":false}"#).is_err());
    }

    #[test]
    fn snapshot_classifies_in_probe_order_and_rejects_unknown_facts() {
        let plan = trureturing_git_snapshot_v1;
        for flags in 0..32 {
            let expected = match flags {
                n if n & 1 != 0 => 0,
                n if n & 2 != 0 => 1,
                n if n & 4 == 0 => 2,
                12 | 28 => 3,
                4 => 4,
                20 => 5,
                _ => unreachable!(),
            };
            assert_eq!(plan(0, flags, 0), expected);
        }
        for (op, invalid) in [(0, 32), (1, 8), (2, 8), (3, 2), (4, 0)] {
            assert_eq!(plan(op, invalid, 0), u32::MAX);
        }
        assert_eq!(plan(0, 0, 1), u32::MAX);
    }

    #[test]
    fn snapshot_preserves_hash_only_reads_and_per_path_retention() {
        let plan = trureturing_git_snapshot_v1;
        for flags in 0..8 {
            assert_eq!(
                plan(1, flags, 0),
                if flags % 2 == 0 { 0 } else { flags / 2 }
            );
            assert_eq!(plan(2, flags, 0), u32::from(flags != 1));
        }
        for len in [0, 39, 40, 41, 64] {
            for retain in [0, 1] {
                assert_eq!(plan(3, retain, len), retain + 2 * u32::from(len == 40));
            }
        }
    }
    #[test]
    fn shared_objects_keep_first_representative_without_retaining_other_paths() {
        let mut request = serde_json::json!({"rows":[
            {"path":"a","oid":"abc","requested":false,"link":false},
            {"path":"b","oid":"other","requested":false,"link":false},
            {"path":"c","oid":"abc","requested":true,"link":false},
            {"path":"Meta/FILEMAP.docs.reports.toml","oid":"p","requested":false,"link":false},
            {"path":"Meta/tools-release.json","oid":"q","requested":false,"link":false},
            {"path":"link","oid":"r","requested":false,"link":true}
        ],"hashing":false});
        assert_eq!(
            run(4, request.to_string().as_bytes()).unwrap(),
            b"[[2,3,4,5],[0,3,4,5]]"
        );
        request["hashing"] = true.into();
        assert_eq!(
            run(4, request.to_string().as_bytes()).unwrap(),
            b"[[2,3,4,5],[0,1,3,4,5]]"
        );
        assert_eq!(
            run(7, br#"{"ids":["x","y","x","z","z"],"loaded":["y"]}"#).unwrap(),
            b"[0,3]"
        );
    }
    #[test]
    fn scoped_link_adds_policy_and_complete_target_directory() {
        let query=br#"{"paths":["Meta/FILEMAP.toml","a/b.txt","a/deep/c.txt","dir/[0]","dir/[0]/x","dir/[0]x","Meta/tools-release.json","Meta/FILEMAP.0.toml"],"specs":[":(glob)a/*.txt",":(literal)dir/[0]"],"links":[1]}"#;
        assert_eq!(run(5, query).unwrap(), b"[1,3,4,6,0]");
        assert_eq!(
            run(
                6,
                br#"{"paths":["a","a/b","a/b/c","aa"],"retained":["a/b"],"targets":["a"]}"#
            )
            .unwrap(),
            b"[0,2]"
        );
        assert_eq!(
            run(5, br#"{"paths":["a"],"specs":["a",":(glob)?"]}"#).unwrap(),
            b"[0]"
        );
        assert_eq!(
            run(5, br#"{"paths":["b"],"specs":["a",":(glob)?"]}"#).unwrap(),
            b"[-2]"
        );
    }
    #[test]
    fn reject_gitlinks_trees_or_unknown_sizes() {
        for mode in [
            "100644", "100755", "120000", "160000", "040000", "100666", "0",
        ] {
            let encoded: Vec<_> = mode.encode_utf16().collect();
            for (blob, sized) in [(1, 1), (0, 1), (1, 0)] {
                let valid = unsafe {
                    trureturing_git_projection_mode_v1(
                        encoded.as_ptr(),
                        encoded.len() as i32,
                        blob,
                        sized,
                    )
                };
                assert_eq!(
                    valid == 1,
                    matches!(mode, "100644" | "100755" | "120000") && blob == 1 && sized == 1
                );
            }
        }
    }
}
