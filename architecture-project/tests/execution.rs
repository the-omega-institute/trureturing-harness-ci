use sha2::{Digest, Sha256};
use std::collections::HashSet;
use trureturing_architecture_project::execution::{CASES, Identity, Outcome, Plan};

#[test]
fn original_identities() {
    let mut rows = Vec::new();
    let mut ids = HashSet::new();
    for c in CASES {
        assert!(ids.insert(c.test_id));
        rows.push(format!(
            "{}\t{}\t{}\t{}\t{}\n",
            c.assembly, c.class_name, c.method_name, c.display_name, c.test_id
        ));
    }
    assert_eq!(
        Sha256::digest(rows.concat())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        "9d6f2dbe38e3e34d67bcbbcb63773e58ee95573d19682d1ff83cd1a1011b11e2"
    );
    rows.sort();
    assert_eq!(rows.len(), 53);
    assert_eq!(
        Sha256::digest(rows.concat())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        "1533aed081e6c392b09182a3d48b45bb1da6127dfd54a951da18ef1d9520eddf"
    );
}

#[test]
fn all_rows_and_theory_subset() {
    let all = Plan::select(|_| true);
    let mut results = all.start();
    for &id in all.cases() {
        results.record(id, Outcome::Passed);
    }
    let s = results.finish().unwrap();
    assert_eq!((s.executed, s.methods, s.exit), (53, 47, 0));
    let subset = Plan::select(|c| c.method_name == "CandidateSourceViolationsAreRejected");
    let mut results = subset.start();
    for &id in subset.cases() {
        results.record(id, Outcome::Passed);
    }
    let s = results.finish().unwrap();
    assert_eq!((s.executed, s.methods, s.exit), (4, 1, 0));
    assert!(Plan::select(|_| false).start().finish().is_none());
}

#[test]
fn no_partial_or_substituted_success() {
    for index in 0..CASES.len() {
        let all = Plan::select(|_| true);
        let wrong = Identity {
            assembly: "StrataLint.Tests",
            ..CASES[index]
        };
        for changed in [
            wrong,
            Identity {
                class_name: "Other",
                ..CASES[index]
            },
            Identity {
                method_name: "Other",
                ..CASES[index]
            },
            Identity {
                test_id: "00000000-0000-0000-0000-000000000000",
                ..CASES[index]
            },
            Identity {
                display_name: "wrong row",
                ..CASES[index]
            },
            CASES[(index + 1) % 53],
        ] {
            let mut results = all.start();
            for (i, &id) in all.cases().iter().enumerate() {
                results.record(if i == index { changed } else { id }, Outcome::Passed);
            }
            assert!(results.finish().is_none());
        }
        let mut missing = all.start();
        let mut repeated = all.start();
        for (i, &id) in all.cases().iter().enumerate() {
            if i != index {
                missing.record(id, Outcome::Passed);
            }
            if i == index {
                repeated.record(id, Outcome::Passed);
            }
            repeated.record(id, Outcome::Passed);
        }
        assert!(missing.finish().is_none());
        assert!(repeated.finish().is_none());
    }
}

#[test]
fn failed_run_precedes_hang_verification() {
    use Outcome::*;
    for (left, right, exit) in [
        (Failed, Passed, 1),
        (Passed, Skipped, 2),
        (Skipped, Failed, 1),
        (Failed, Skipped, 1),
        (Error, Passed, 2),
    ] {
        let plan = Plan::select(|c| c == CASES[0] || c == CASES[1]);
        let mut actual = plan.start();
        actual.record(CASES[0], left);
        actual.record(CASES[1], right);
        assert_eq!(actual.finish().unwrap().exit, exit);
    }
}

#[test]
fn observes_native_d5_methods_and_recovery() {
    use architecture_policy::{File, Inputs, METHODS};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Hearts.lean");
    std::fs::write(&path, "").unwrap();
    let files = [File {
        relative_path: "D5/X_Frontier/Hearts.lean",
        full_path: &path,
    }];
    let selected = &METHODS[3..5];
    let plan = Plan::select(|c| selected.iter().any(|m| c.test_id == m.test_id));
    assert_eq!(plan.cases().len(), 2);
    for (d5, expected) in [(&files[..], 0), (&[][..], 1), (&files[..], 0)] {
        let inputs = Inputs {
            files: &files,
            tests: &[],
            d5,
            solution: &path,
            functional: &path,
            architecture: &path,
            scribe: &path,
        };
        let mut run = plan.start();
        for key in plan.cases() {
            let actual = selected
                .iter()
                .find(|m| m.test_id == key.test_id)
                .unwrap()
                .execute(inputs);
            let outcome = match actual.outcome {
                architecture_policy::Outcome::Passed => Outcome::Passed,
                architecture_policy::Outcome::Failed { message, .. } => {
                    assert!(!message.is_empty());
                    Outcome::Failed
                }
            };
            run.record(
                Identity {
                    assembly: actual.assembly,
                    class_name: actual.class_name,
                    method_name: actual.method_name,
                    display_name: &actual.display_name,
                    test_id: actual.test_id,
                },
                outcome,
            );
        }
        let result = run.finish().unwrap();
        assert_eq!(
            (result.executed, result.methods, result.exit),
            (2, 2, expected)
        );
    }
}

#[test]
fn wrong_row_cannot_be_retried_in_the_same_run() {
    let plan = Plan::select(|c| c == CASES[0]);
    let mut run = plan.start();
    run.record(CASES[1], Outcome::Passed);
    run.record(CASES[0], Outcome::Passed);
    assert!(run.finish().is_none());
    for state in [Outcome::Skipped, Outcome::Error] {
        let mut fresh = plan.start();
        fresh.record(CASES[0], state);
        let s = fresh.finish().unwrap();
        assert_eq!((s.executed, s.methods, s.exit), (0, 0, 2));
    }
}

#[test]
fn incomplete_failure_and_mixed_theory_counts() {
    let plan =
        Plan::select(|c| c.method_name == "RealRepositoryOnlyHeadAndBaseReferencesAreAllowed");
    let ids = plan.cases();
    assert_eq!(ids.len(), 4);
    let mut partial = plan.start();
    partial.record(ids[0], Outcome::Failed);
    assert!(partial.finish().is_none());
    let mut swap = plan.start();
    for index in [1, 0, 2, 3] {
        swap.record(ids[index], Outcome::Passed);
    }
    assert!(swap.finish().is_none());
    let mut full = plan.start();
    full.record(ids[0], Outcome::Skipped);
    full.record(ids[1], Outcome::Failed);
    full.record(ids[2], Outcome::Passed);
    full.record(ids[3], Outcome::Skipped);
    let s = full.finish().unwrap();
    assert_eq!((s.executed, s.methods, s.exit), (2, 1, 1));
}

#[test]
fn stable_filter_invocation_and_per_row_result() {
    let mut count = 0;
    let plan = Plan::select(|c| {
        let selected = c == CASES[count];
        count += 1;
        selected
    });
    assert_eq!(count, CASES.len());
    for position in 0..count {
        for (outcome, expected) in [
            (Outcome::Passed, 0),
            (Outcome::Failed, 1),
            (Outcome::Error, 2),
            (Outcome::Skipped, 2),
        ] {
            let mut actual = plan.start();
            for (i, &id) in plan.cases().iter().enumerate() {
                actual.record(
                    id,
                    if i == position {
                        outcome
                    } else {
                        Outcome::Passed
                    },
                );
            }
            assert_eq!(actual.finish().unwrap().exit, expected);
        }
    }
}
