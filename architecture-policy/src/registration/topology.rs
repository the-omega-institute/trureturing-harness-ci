//! Project references come from registration, never from inferred XML edges.
use super::schema::{Project, Registry, identity};
use crate::{Check, diagnostic, fail, policy};
use std::collections::{HashMap, HashSet};

// These are the six allowed kinds in the original Assert.All. Keeping the
// kind closed makes additions visible at the exhaustive check below.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Kind {
    DuplicateProductionIdentity,
    MissingOwnedProject,
    OrphanOwnedProject,
    MissingExpectedProductionReference,
    ExtraProductionReference,
    OwnedTestToOwnedTestReference,
}
use Kind::*;

#[derive(Hash, PartialEq, Eq)]
struct Debt(Kind, String, String);

fn calculate(r: &Registry) -> HashSet<Debt> {
    let projects: HashMap<_, _> = r.projects.iter().map(|p| (p.path.as_str(), p)).collect();
    let mut groups: HashMap<String, Vec<&Project>> = HashMap::new();
    let mut debts = HashSet::new();
    let mut add = |kind, subject: &str, related: &str| {
        debts.insert(Debt(kind, identity(subject), identity(related)));
    };
    for p in &r.projects {
        if p.role == "production" {
            groups.entry(identity(&p.assembly)).or_default().push(p)
        }
    }
    for group in groups.values() {
        // The first product in ordinal path order supplies the expected name.
        let product = group[0];
        let expected = product
            .owned_test_assembly
            .as_deref()
            .expect("validated production");
        let member = |path: &str| group.iter().any(|p| p.path == path);
        let local = r
            .projects
            .iter()
            .filter(|p| {
                p.owner().is_some_and(|o| member(&o.path))
                    && identity(&p.assembly) == identity(expected)
            })
            .count();
        let external = r
            .external
            .iter()
            .filter(|t| member(&t.owner().path))
            .count();
        let (duplicate, missing) = policy::production_debt(group.len(), local, external);
        if duplicate {
            add(
                DuplicateProductionIdentity,
                &product.assembly,
                &product.assembly,
            )
        }
        if missing {
            add(MissingOwnedProject, &product.assembly, expected)
        }
    }
    for test in r.projects.iter().filter(|p| p.test()) {
        let owner = test.owner();
        let matched = owner.and_then(|o| {
            projects.get(o.path.as_str()).filter(|p| {
                p.role == "production" && identity(&p.assembly) == identity(&o.assembly)
            })
        });
        if let Some(o) = owner {
            let (orphan, missing) =
                policy::owner_debt(matched.is_some(), test.references.contains(&o.path));
            if orphan {
                add(OrphanOwnedProject, &test.assembly, &o.assembly)
            }
            if missing {
                add(
                    MissingExpectedProductionReference,
                    &test.assembly,
                    &o.assembly,
                )
            }
        }
        for reference in &test.references {
            let target = projects[reference.as_str()];
            let (extra, between) = policy::edge_debt(
                owner.is_some(),
                test.test(),
                target.role == "production",
                matched.is_some_and(|p| p.path == target.path),
                target.test(),
            );
            if extra {
                add(ExtraProductionReference, &test.assembly, &target.assembly)
            }
            if between {
                add(
                    OwnedTestToOwnedTestReference,
                    &test.assembly,
                    &target.assembly,
                )
            }
        }
    }
    debts
}

pub(super) fn evaluate(r: &Registry) -> Check {
    let debt = calculate(r);
    let pairs: Vec<_> = r
        .projects
        .iter()
        .filter_map(|p| p.owner().map(|o| (&p.assembly, &o.assembly)))
        .collect();
    let affected: Vec<_> = pairs
        .iter()
        .map(|(test, owner)| {
            let (t, o) = (identity(test), identity(owner));
            debt.iter().any(|Debt(kind, subject, related)| match kind {
                DuplicateProductionIdentity
                | MissingOwnedProject
                | OrphanOwnedProject
                | MissingExpectedProductionReference
                | ExtraProductionReference
                | OwnedTestToOwnedTestReference => policy::touches_pair(
                    subject.as_bytes(),
                    related.as_bytes(),
                    t.as_bytes(),
                    o.as_bytes(),
                ),
            })
        })
        .collect();
    if policy::has_clean_pair(&affected) {
        return Ok(());
    }
    let items = diagnostic::list(pairs.iter().map(|(t, o)| {
        format!(
            "Tuple ({}, {})",
            diagnostic::quoted(t),
            diagnostic::quoted(o)
        )
    }));
    fail(format!(
        "Assert.Contains() Failure: Filter not matched in collection\nCollection: {items}"
    ))
}
