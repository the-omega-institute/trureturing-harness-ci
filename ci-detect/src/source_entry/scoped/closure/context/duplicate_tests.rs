use super::{DeltaRuleContext, Snapshot};
use crate::source_entry::{
    scoped::{AuthenticatedModule, Declaration, bootstrap::Profile},
    snapshot::Entry,
};
use indexmap::IndexMap;
use std::path::Path;

const A: &str = "D5/Other.lean";
const B: &str = "Reg/D5/B.lean";

fn row(kind: &str, name: &str, value: char) -> Declaration {
    Declaration {
        kind: kind.into(),
        name: name.into(),
        name_key: name.into(),
        type_sha256: format!("sha256:{}", value.to_string().repeat(64)),
        statement_id: format!("sha256:{}", "f".repeat(64)),
        include_in_statement: true,
        axioms: vec![],
    }
}

fn evaluate(
    rows: Vec<(&str, Vec<Declaration>)>,
    changes: &[(&str, u8)],
    extra: &[&str],
) -> Vec<(String, String)> {
    let files: IndexMap<_, _> = rows
        .into_iter()
        .map(|(p, d)| (p.to_owned(), AuthenticatedModule::duplicate_fixture(p, d)))
        .collect();
    let mut now = Snapshot::default();
    for p in files
        .keys()
        .map(String::as_str)
        .chain(extra.iter().copied())
    {
        now.files.insert(
            p.into(),
            Entry {
                body: Some(b"prelude\n".as_slice().into()),
                identity: None,
                mode: "100644",
            },
        );
    }
    let registry = Entry {
        body: Some(
            br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":[]}"#
                .as_slice()
                .into(),
        ),
        identity: None,
        mode: "100644",
    };
    now.files
        .insert("Meta/engineering-projects.json".into(), registry);
    let old = Snapshot::default();
    let raw = changes.iter().map(|&(p, k)| (p.to_owned(), k)).collect();
    let profile = Profile::evaluate(&raw).unwrap();
    let ctx = DeltaRuleContext::create(
        profile.view(&raw),
        &now,
        &old,
        |p| files.contains_key(p),
        Path::new("install/managed"),
    )
    .unwrap();
    let result = ctx.duplicate_advisory(&files).unwrap();
    assert!(
        files
            .values()
            .all(AuthenticatedModule::duplicate_materials_unread)
    );
    for f in files.values().filter(|f| !f.row().declarations.is_empty()) {
        assert!(f.material(0).unwrap_err().contains("material is missing"));
    }
    result
}

#[test]
fn coverage_precedes_collisions_and_uses_type_address_without_loading_material() {
    let mut left = row("theorem", "x", 'a');
    left.statement_id = format!("sha256:{}", "c".repeat(64));
    let got = evaluate(
        vec![
            (
                B,
                vec![
                    row("theorem", "other", 'a'),
                    row("def", "prior", 'a'),
                    row("opaque", "old", 'a'),
                ],
            ),
            (
                A,
                vec![
                    left,
                    row("def", "right", 'a'),
                    row("opaque", "new", 'a'),
                    row("theorem", "unmatched", 'b'),
                ],
            ),
        ],
        &[(A, 1)],
        &["Reg/Outside.lean", "Trureturing.lean", "tools/Ignore.lean"],
    );
    let expected: Vec<(String, String)> = vec![
        (A.into(),"duplicate comparison covers 2 reported modules; 2 candidate modules are outside the scoped evidence".into()),
        (A.into(),format!("duplicate-definition: right repeats the elaborated def type-and-value material of {B}:prior")),
        (A.into(),format!("duplicate-definition: new repeats the elaborated opaque type-and-value material of {B}:old")),
        (A.into(),format!("duplicate-statement: x repeats the elaborated statement of {B}:other")),
    ];
    assert_eq!(got, expected);
}

#[test]
fn copy_deletion_and_reg_do_not_touch_an_owner_but_rechecks_include_reg() {
    let pair = || {
        vec![
            (
                B,
                vec![row("theorem", "one", 'a'), row("theorem", "two", 'a')],
            ),
            (A, vec![]),
        ]
    };
    let changes = [(A, 3), ("D5/Deleted.lean", 2), (B, 1)];
    assert!(evaluate(pair(), &changes, &[]).is_empty());
    assert_eq!(
        evaluate(
            pair(),
            &[("tools/StrataLint.Engine/Rules/RepositoryRules.cs", 1)],
            &[]
        ),
        vec![(
            B.into(),
            format!("duplicate-statement: one repeats the elaborated statement of {B}:two")
        )]
    );
    assert!(evaluate(vec![], &[], &[A, B]).is_empty());
}

#[test]
fn excluded_generated_and_unsupported_rows_cannot_anchor_coverage() {
    let mut hidden = row("theorem", "hidden", 'a');
    hidden.include_in_statement = false;
    let rows = vec![
        hidden,
        row("axiom", "allowed", 'a'),
        row("opaque", "x.match_1_2.y", 'a'),
        row("def", "instD", 'a'),
    ];
    assert!(evaluate(vec![(A, rows)], &[(A, 0)], &[B]).is_empty());
    assert_eq!(
        evaluate(
            vec![(
                A,
                vec![
                    row("theorem", "eq_zero", 'b'),
                    row("theorem", "match_1_٢", 'b')
                ]
            )],
            &[(A, 0)],
            &[]
        ),
        vec![(
            A.into(),
            format!(
                "duplicate-statement: eq_zero repeats the elaborated statement of {A}:match_1_٢"
            )
        )]
    );
}

#[test]
fn stable_member_and_anchor_order_use_utf16_and_first_key() {
    let first = "D5/\u{10000}.lean";
    let last = "D5/\u{e000}.lean";
    let mut duplicate = row("def", "ignored", 'a');
    duplicate.name_key = "\u{10000}".into();
    let got = evaluate(
        vec![
            (last, vec![row("def", "peer", 'a')]),
            (
                first,
                vec![
                    row("def", "\u{e000}", 'a'),
                    row("def", "\u{10000}", 'a'),
                    duplicate,
                ],
            ),
        ],
        &[(last, 1), (first, 1)],
        &[B],
    );
    let expected: Vec<(String, String)> = vec![
        (first.into(),"duplicate comparison covers 2 reported modules; 1 candidate modules are outside the scoped evidence".into()),
        (first.into(),format!("duplicate-definition: \u{10000} repeats the elaborated def type-and-value material of {first}:\u{e000}, {last}:peer")),
    ];
    assert_eq!(got, expected);
}
