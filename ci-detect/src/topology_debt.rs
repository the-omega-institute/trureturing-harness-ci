use crate::policy::topology;
use indexmap::IndexMap;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

// Ordinal string slots and OrdinalIgnoreCase assembly IDs are assigned by
// the reader across both snapshots. Keep the first spelling for diagnostics.
#[derive(Clone, Copy, Deserialize, PartialEq)]
struct Name(u32, u32);

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Project {
    path: u32,
    content: u32,
    assembly: Name,
    role: String,
    owner: Option<(u32, Name)>,
    expected: Option<Name>,
    references: Vec<u32>,
}

impl Project {
    fn owned(&self) -> bool {
        self.role == "owned-test"
    }

    fn test(&self) -> bool {
        self.owned() || self.role == "cross-cutting-test"
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    baseline: Vec<Project>,
    candidate: Vec<Project>,
}

type Debt = (u8, u32, u32);
const DUPLICATE: u8 = 0;
const MISSING: u8 = 1;
const ORPHAN: u8 = 2;
const ABSENT_REFERENCE: u8 = 3;
const EXTRA: u8 = 4;
const TEST_EDGE: u8 = 5;

struct Graph<'a> {
    projects: HashMap<u32, &'a Project>,
    rows: IndexMap<Debt, Debt>,
    participants: HashSet<(u32, bool)>,
}

impl<'a> Graph<'a> {
    fn build(projects: &'a [Project]) -> Result<Self, i32> {
        let mut by_path = HashMap::new();
        let mut groups = IndexMap::<u32, Vec<&Project>>::new();
        for p in projects {
            if by_path.insert(p.path, p).is_some() {
                return Err(-1);
            }
            if p.role == "production" {
                groups.entry(p.assembly.1).or_default().push(p);
            }
        }
        let mut rows = IndexMap::new();
        let mut participants = HashSet::new();
        let mut add = |kind, subject: Name, related: Name, paths: &[u32]| {
            rows.entry((kind, subject.1, related.1))
                .or_insert((kind, subject.0, related.0));
            participants.extend(paths.iter().map(|&path| (path, kind == TEST_EDGE)));
        };
        for group in groups.values() {
            let name = group[0].assembly;
            let expected = group[0].expected.ok_or(-1)?;
            let mut paths: Vec<_> = group.iter().map(|p| p.path).collect();
            let owned: Vec<_> = projects
                .iter()
                .filter(|p| {
                    p.owned()
                        && p.assembly.1 == expected.1
                        && p.owner.is_some_and(|(path, _)| paths.contains(&path))
                })
                .map(|p| p.path)
                .collect();
            let (duplicate, missing) = topology::production(group.len(), owned.len());
            if duplicate {
                add(DUPLICATE, name, name, &paths);
            }
            if missing {
                paths.extend(owned);
                add(MISSING, name, expected, &paths);
            }
        }
        for test in projects.iter().filter(|p| p.test()) {
            let owner = if test.owned() {
                let (path, expected) = test.owner.ok_or(-1)?;
                let matched = by_path
                    .get(&path)
                    .filter(|p| p.role == "production" && p.assembly.1 == expected.1);
                let (orphan, absent) =
                    topology::ownership(matched.is_some(), test.references.contains(&path));
                if orphan {
                    add(ORPHAN, test.assembly, expected, &[test.path]);
                }
                if let Some(p) = matched.filter(|_| absent) {
                    add(
                        ABSENT_REFERENCE,
                        test.assembly,
                        p.assembly,
                        &[test.path, path],
                    );
                }
                matched.map(|p| p.path)
            } else {
                None
            };
            for reference in &test.references {
                let Some(target) = by_path.get(reference) else {
                    continue;
                };
                let (extra, edge) = topology::references(
                    test.owned(),
                    test.test(),
                    target.role == "production",
                    target.test(),
                    owner == Some(target.path),
                );
                if extra {
                    add(
                        EXTRA,
                        test.assembly,
                        target.assembly,
                        &[test.path, target.path],
                    );
                }
                if edge {
                    add(
                        TEST_EDGE,
                        test.assembly,
                        target.assembly,
                        &[test.path, target.path],
                    );
                }
            }
        }
        Ok(Self {
            projects: by_path,
            rows,
            participants,
        })
    }

    fn difference(&self, other: &Self) -> Vec<Debt> {
        self.rows
            .iter()
            .filter(|(id, _)| !other.rows.contains_key(*id))
            .map(|(_, &row)| row)
            .collect()
    }
}

pub(super) fn evaluate(data: &[u8]) -> Result<Vec<u8>, i32> {
    let request: Request = serde_json::from_slice(data).map_err(|_| -1)?;
    let base = Graph::build(&request.baseline)?;
    let next = Graph::build(&request.candidate)?;
    let introduced = next.difference(&base);
    let removed = base.difference(&next);
    let touched = base.participants.iter().any(|(path, test_edge)| {
        topology::touches(
            *test_edge,
            base.projects.get(path) != next.projects.get(path),
        )
    });
    let created = request.candidate.iter().filter(|p| p.owned()).any(|p| {
        let missing = base
            .rows
            .keys()
            .any(|&(kind, _, related)| kind == MISSING && related == p.assembly.1);
        let inherited = base
            .projects
            .get(&p.path)
            .is_some_and(|old| old.owned() && old.assembly.1 == p.assembly.1);
        topology::created(missing, inherited)
    });
    let (accepted, strict) = topology::decision(touched, created, introduced.len(), removed.len());
    serde_json::to_vec(&serde_json::json!({
        "Accepted": accepted, "Strict": strict,
        "Base": base.rows.values().collect::<Vec<_>>(),
        "Candidate": next.rows.values().collect::<Vec<_>>(),
        "Introduced": introduced, "Removed": removed,
    }))
    .map_err(|_| -1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn run(base: Value, candidate: Value) -> Value {
        let request = json!({"baseline": base, "candidate": candidate});
        serde_json::from_slice(&evaluate(&serde_json::to_vec(&request).unwrap()).unwrap()).unwrap()
    }

    #[test]
    fn topology_exchange_and_inherited_ownership() {
        let p = json!({"path":1,"assembly":[10,1],"content":0,"role":"production",
            "references":[],"expected":[11,2]});
        let mut q = p.clone();
        q["assembly"] = json!([12, 3]);
        let swap = run(json!([p]), json!([q]));
        assert_eq!(swap["Accepted"], false);
        assert_eq!(swap["Removed"], json!([[1, 10, 11]]));
        assert_eq!(swap["Introduced"], json!([[1, 12, 11]]));
        q["assembly"] = json!([13, 1]);
        let spelling = run(json!([p]), json!([q]));
        assert_eq!(spelling["Strict"], true);
        assert_eq!(spelling["Introduced"], json!([]));
        assert_eq!(spelling["Accepted"], false);
        let owner = json!({"path":2,"assembly":[11,2],"content":0,"role":"owned-test",
            "references":[1],"owner":[1,[10,1]]});
        let repaired = run(json!([p]), json!([p, owner]));
        assert_eq!(repaired["Strict"], true);
        assert_eq!(repaired["Accepted"], true);
    }

    #[test]
    fn cross_cutting_edges_do_not_force_reduction_for_content_edits() {
        let mut before = json!([{"path":1,"assembly":[1,1],"content":0,"role":"cross-cutting-test",
            "references":[2,2]}, {"path":2,"assembly":[2,2],"content":0,"role":"cross-cutting-test","references":[]}]);
        let base = before.clone();
        before[0]["content"] = json!(9);
        let edit = run(base, before);
        assert_eq!(edit["Candidate"], json!([[5, 1, 2]]));
        assert_eq!(edit["Strict"], false);
        assert_eq!(edit["Accepted"], true);
    }

    #[test]
    fn rejects_invalid_project_rows() {
        assert!(evaluate(br#"{"baseline":[{}],"candidate":[]}"#).is_err());
        assert!(evaluate(br#"{"baseline":[],"candidate":[],"accepted":true}"#).is_err());
    }
}
