use super::*;
use crate::source_entry::{scoped::bootstrap::Profile, snapshot::Entry};

const SOURCE: &str = "Blueprint markdown has no matching .scribe.cs source";
const PROJECTION: &str = "Blueprint Scribe source has no matching .md projection";

fn snapshot(paths: &[&str]) -> Snapshot {
    let mut s = Snapshot::default();
    for &path in paths {
        s.files.insert(
            path.into(),
            Entry {
                body: None,
                identity: None,
                mode: "100644",
            },
        );
    }
    s
}

fn delta(
    current: &Snapshot,
    baseline: &Snapshot,
    raw: &[(&str, u8)],
    implementation_changed: bool,
    test: impl FnOnce(&DeltaRuleContext<'_>),
) {
    let changes = raw.iter().map(|&(p, k)| (p.to_owned(), k)).collect();
    let profile = Profile::evaluate(&changes).unwrap();
    test(&DeltaRuleContext {
        current,
        baseline,
        delta: profile.view(&changes),
        registered: Default::default(),
        implementation_changed,
    });
}

fn check(rows: Vec<Finding>, expected: &[&str], message: &str) {
    assert_eq!(rows.len(), expected.len(), "{rows:?}");
    for (row, path) in rows.iter().zip(expected) {
        assert_eq!(row.path, Some(path.encode_utf16().collect()));
        assert_eq!(row.message, Some(message.encode_utf16().collect()));
        assert_eq!(row.effect, None);
    }
}

#[test]
fn current_compares_original_file_stems_in_ordinal_utf16_order() {
    let missing = [
        "Blueprint/.md",
        "Blueprint/A.md",
        "Blueprint/A!.md",
        "Blueprint/Nested/Name.md",
        "Blueprint/𐀀.md",
        "Blueprint/\u{e000}.md",
    ];
    let mut current = snapshot(&[
        "Blueprint/Nested/name.scribe.cs",
        "Blueprint/P.scribe.cs.md",
        "Blueprint/P.scribe.cs.scribe.cs",
        "blueprint/Elsewhere.md",
        "Blueprint/Ignore.MD",
    ]);
    current
        .files
        .extend(snapshot(&missing).files.into_iter().rev());
    current
        .inventory
        .insert("Blueprint/A.scribe.cs".into(), None);
    current.inventory.insert("Blueprint/Gone.md".into(), None);
    current.files["Blueprint/P.scribe.cs.md"].body = Some([0xff].as_slice().into());
    check(
        findings(&current, None, bootstrap::is_protected).unwrap(),
        &missing,
        SOURCE,
    );
}

#[test]
fn delta_uses_snapshot_order_and_distinguishes_raw_growth_from_rechecks() {
    let fresh = "Blueprint/New.scribe.cs";
    let copied = "Blueprint/Copy.scribe.cs";
    let unlisted = "Blueprint/Unlisted.scribe.cs";
    let old = "Blueprint/Old.scribe.cs";
    let deleted = "Blueprint/𐀀.scribe.cs";
    let now = snapshot(&[deleted, copied, unlisted, old, fresh, "Blueprint/Orphan.md"]);
    let base = snapshot(&[old, deleted, "Blueprint/𐀀.md"]);
    let raw = [(fresh, 0), (copied, 3), (old, 3), ("Blueprint/𐀀.md", 2)];
    for (recheck, expected) in [
        (false, vec![deleted, old]),
        (true, vec![deleted, unlisted, old]),
    ] {
        delta(&now, &base, &raw, recheck, |ctx| {
            check(ctx.blueprint_delta().unwrap(), &expected, PROJECTION);
        });
    }
}

#[test]
fn an_unchanged_source_is_protected_even_when_no_changed_path_is_protected() {
    let path = "Blueprint/Nested/😺.scribe.cs";
    let md = "Blueprint/Nested/😺.md";
    let base = snapshot(&[path, md]);
    for (paths, expected) in [(vec![path], vec![path]), (vec![path, md], vec![])] {
        delta(&snapshot(&paths), &base, &[(md, 2)], false, |ctx| {
            assert!(ctx.changes().protected().is_none());
            check(ctx.blueprint_delta().unwrap(), &expected, PROJECTION);
        });
    }
}

#[test]
fn current_validates_only_unpaired_sources_and_discards_rows_on_failure() {
    let bad = "Blueprint/../X.scribe.cs";
    let mut current = snapshot(&["Blueprint/Missing.md", bad, "Blueprint/Later.scribe.cs"]);
    let fail = findings(&current, None, |_| {
        panic!("invalid source precedes protection")
    });
    assert_eq!(
        fail.unwrap_err(),
        "Invalid repository path. (Parameter 'value')"
    );
    current.files.extend(snapshot(&["Blueprint/../X.md"]).files);
    check(
        findings(&current, None, |path| {
            assert_eq!(path, "Blueprint/Later.scribe.cs");
            bootstrap::is_protected(path)
        })
        .unwrap(),
        &["Blueprint/Missing.md"],
        SOURCE,
    );
}

#[test]
fn growth_asks_again_and_stops_before_the_next_source_on_error() {
    let old = "Blueprint/Old.scribe.cs";
    let new = "Blueprint/New.scribe.cs";
    let later = "Blueprint/Later.scribe.cs";
    delta(
        &snapshot(&[old, new, later]),
        &snapshot(&[old]),
        &[(new, 0)],
        true,
        |ctx| {
            let mut calls = Vec::new();
            let failure = findings(ctx.current, Some(ctx), |name| {
                calls.push(name.to_owned());
                if calls.len() == 3 {
                    return Err("matcher failed".into());
                }
                bootstrap::is_protected(name)
            });
            assert_eq!(failure.unwrap_err(), "matcher failed");
            assert_eq!(calls, [old, new, new]);
            check(ctx.blueprint_delta().unwrap(), &[old, later], PROJECTION);
        },
    );
}
