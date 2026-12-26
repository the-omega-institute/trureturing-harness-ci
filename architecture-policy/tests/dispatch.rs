use architecture_policy::{
    File, METHODS, Outcome, dependencies,
    dispatch::{Context, Query, Query::*, execute},
    registration,
};
use std::{fs, path::Path};

const EXEMPT: &str = "tools/tests/StrataLint.Tests/Admission/ReviewRegressionTests.Helpers.cs";
const D5: &str = "D5/X_Frontier/Hearts.lean";

fn context(root: &Path) -> Context<'_> {
    Context {
        checkout: root,
        assemblies: root,
        registered: &[],
    }
}

#[test]
fn each_method_queries_only_its_own_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = context(tmp.path());
    let expected: &[&[Query]] = &[
        &[Current],
        &[Current],
        &[Current],
        &[Current, DeclaredD5],
        &[DeclaredD5],
        &[DeclaredTests],
        &[DeclaredTests, DeclaredTests],
        &[DeclaredTests],
        &[DeclaredTests],
        &[],
        &[],
        &[],
        &[],
        &[Current],
        &[Tracked],
        &[Tracked],
        &[],
        &[],
        &[],
        &[],
        &[],
    ];
    let ids = METHODS
        .iter()
        .map(|m| m.test_id)
        .chain(registration::METHODS.iter().map(|m| m.test_id))
        .chain(dependencies::METHODS.iter().map(|m| m.test_id))
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), expected.len());
    for (id, &queries) in ids.into_iter().zip(expected) {
        let mut trace = vec![];
        let observation = execute(id, ctx, |q| {
            trace.push(q);
            Ok::<_, usize>(vec![])
        })
        .unwrap()
        .unwrap();
        assert_eq!(observation.test_id, id);
        assert_eq!(trace, queries, "{}", observation.display_name);
        for fail in 0..queries.len() {
            trace.clear();
            let error = execute(id, ctx, |q| {
                trace.push(q);
                if trace.len() == fail + 1 {
                    Err(fail)
                } else {
                    Ok(vec![])
                }
            })
            .unwrap_err();
            assert_eq!(error, architecture_policy::dispatch::Error::Read(fail));
            assert_eq!(trace, queries[..=fail]);
        }
    }
    for id in ["", "other", &METHODS[0].test_id.to_uppercase()] {
        assert_eq!(
            execute::<()>(id, ctx, |_| panic!("unselected")).unwrap(),
            None
        );
    }
}

#[test]
fn exemption_requires_both_the_original_name_and_a_fresh_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = context(tmp.path());
    let data = tmp.path().join("source");
    fs::write(&data, ".github/workflows").unwrap();
    for (first, second, pass) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
        (true, true, true),
    ] {
        let mut reads = [first, second].into_iter();
        let row = execute::<()>(METHODS[6].test_id, ctx, |q| {
            assert_eq!(q, DeclaredTests);
            Ok(if reads.next().unwrap() {
                vec![(EXEMPT.to_owned(), data.clone())]
            } else {
                vec![]
            })
        })
        .unwrap()
        .unwrap();
        assert_eq!(row.outcome == Outcome::Passed, pass, "{row:?}");
        assert_eq!(reads.next(), None);
    }
}

#[test]
fn independent_d5_projection_and_registered_solution_are_not_inferred() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ctx = context(tmp.path());
    let solution = tmp.path().join("issued");
    fs::write(&solution, r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#).unwrap();
    let files = [File {
        relative_path: "tools/StrataLint.sln",
        full_path: &solution,
    }];
    ctx.registered = &files;
    for present in [true, false, true] {
        let row = execute::<()>(METHODS[3].test_id, ctx, |q| {
            Ok(if q == Current || present {
                vec![(D5.into(), solution.clone())]
            } else {
                vec![]
            })
        })
        .unwrap()
        .unwrap();
        assert_eq!(row.outcome == Outcome::Passed, present);
        let direct = execute::<()>(METHODS[9].test_id, ctx, |_| panic!("direct"))
            .unwrap()
            .unwrap();
        assert_eq!(direct.outcome, Outcome::Passed);
    }
}

#[test]
fn direct_read_errors_do_not_fall_through_to_the_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let relative = "tools/StrataLint.sln";
    let checkout_file = tmp.path().join(relative);
    fs::create_dir(checkout_file.parent().unwrap()).unwrap();
    let valid = r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#;
    fs::write(checkout_file, valid).unwrap();
    let issued = tmp.path().join("issued");
    let selected = [File {
        relative_path: relative,
        full_path: &issued,
    }];
    let run = |ctx| {
        execute::<()>(METHODS[9].test_id, ctx, |_| panic!("direct"))
            .unwrap()
            .unwrap()
            .outcome
    };
    let mut ctx = context(tmp.path());
    assert_eq!(run(ctx), Outcome::Passed);
    ctx.registered = &selected;
    assert!(matches!(run(ctx), Outcome::Failed { .. }));
    fs::write(&issued, b"").unwrap();
    assert!(matches!(
        run(ctx),
        Outcome::Failed {
            kind: architecture_policy::FailureKind::Assertion,
            ..
        }
    ));
    fs::write(&issued, valid).unwrap();
    assert_eq!(run(ctx), Outcome::Passed);
}

#[test]
fn reference_failure_precedes_project_xml_and_does_not_query_git() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = context(tmp.path());
    let row = execute::<()>(dependencies::METHODS[2].test_id, ctx, |_| {
        panic!("assembly")
    })
    .unwrap()
    .unwrap();
    let Outcome::Failed { message, .. } = row.outcome else {
        panic!("missing assembly accepted")
    };
    assert!(message.contains("StrataLint.TestEvidence.dll"), "{message}");
    assert!(!message.contains("csproj"));
}
