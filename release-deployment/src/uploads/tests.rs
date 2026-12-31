use super::{CleanupTarget, cleanup_target, reconcile};
use crate::{Error, Result};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const REPO: &str = "repos/example/library";
const RUNS: &str = "repos/example/library/actions/runs?status=in_progress&per_page=100";
const JOBS: &str = "repos/example/library/actions/runs/12/attempts/2/jobs?per_page=100";
const NOW: &str = "2026-12-11T12:00:00Z";
const OLD: &str = "2026-12-11T10:00:00Z";
const DAY_AGO: &str = "2026-12-10T12:00:00Z";
const PAGINATE: &[&str] = &["--paginate", "--slurp"];
const RELEASE_QUERY: &str = r#"query=
query($owner:String!, $repo:String!, $endCursor:String) {
  repository(owner:$owner, name:$repo) {
    releases(first:100, after:$endCursor, orderBy:{field:CREATED_AT,direction:ASC}) {
      nodes { databaseId updatedAt }
      pageInfo { hasNextPage endCursor }
    }
  }
}
"#;

fn target_with(overrides: &[(&str, &str)]) -> Result<CleanupTarget> {
    cleanup_target(|key| {
        if let Some((_, value)) = overrides.iter().find(|(name, _)| *name == key) {
            return (*value).to_owned();
        }
        match key {
            "RELEASE_UPLOAD_REPOSITORY" | "GITHUB_REPOSITORY" => "example/library",
            "RELEASE_UPLOAD_REF" | "GITHUB_REF" => "refs/heads/trunk",
            "RELEASE_UPLOAD_WORKFLOW" => "release.yml",
            "RELEASE_UPLOAD_JOB" | "GITHUB_JOB" => "cleanup",
            "GITHUB_SERVER_URL" => "https://github.com",
            "GITHUB_REF_PROTECTED" => "true",
            "GITHUB_EVENT_NAME" => "schedule",
            "GITHUB_WORKFLOW_REF" => {
                "example/library/.github/workflows/release.yml@refs/heads/trunk"
            }
            _ => panic!("unexpected environment variable {key}"),
        }
        .to_owned()
    })
}

#[test]
fn requires_every_trusted_configuration_value() {
    for key in [
        "RELEASE_UPLOAD_REPOSITORY",
        "RELEASE_UPLOAD_REF",
        "RELEASE_UPLOAD_WORKFLOW",
        "RELEASE_UPLOAD_JOB",
    ] {
        assert!(target_with(&[(key, "")]).is_err(), "accepted missing {key}");
    }
    assert!(target_with(&[("RELEASE_UPLOAD_JOB", ""), ("GITHUB_JOB", "")]).is_err());
}

#[test]
fn requires_the_exact_configured_github_identity() {
    for (key, value) in [
        ("GITHUB_REPOSITORY", "other/library"),
        ("GITHUB_REPOSITORY", "Example/library"),
        ("GITHUB_SERVER_URL", "https://github.com/"),
        ("GITHUB_REF", "refs/heads/other"),
        ("GITHUB_REF_PROTECTED", "TRUE"),
        ("GITHUB_EVENT_NAME", "workflow_dispatch"),
        ("GITHUB_JOB", "Cleanup"),
        (
            "GITHUB_WORKFLOW_REF",
            "other/library/.github/workflows/release.yml@refs/heads/trunk",
        ),
        (
            "GITHUB_WORKFLOW_REF",
            "example/library/.github/workflows/other.yml@refs/heads/trunk",
        ),
        (
            "GITHUB_WORKFLOW_REF",
            "example/library/.github/workflows/release.yml@refs/heads/other",
        ),
        (
            "GITHUB_WORKFLOW_REF",
            "example/library/.github/workflows/release.yml@refs/heads/trunk/extra",
        ),
    ] {
        assert!(
            target_with(&[(key, value)]).is_err(),
            "accepted {key}={value:?}"
        );
        assert!(target_with(&[(key, "")]).is_err(), "accepted missing {key}");
    }
}

#[test]
fn rejects_unsafe_target_components_even_when_the_context_matches() {
    for repository in [
        "example",
        "example/",
        "/library",
        "./library",
        "example/..",
        "example/library/extra",
        "example/lib%2Frary",
        "example/lib?rary",
        "example/lib#rary",
        "example/lib\\rary",
        "exämple/library",
    ] {
        let workflow_ref = format!("{repository}/.github/workflows/release.yml@refs/heads/trunk");
        assert!(
            target_with(&[
                ("RELEASE_UPLOAD_REPOSITORY", repository),
                ("GITHUB_REPOSITORY", repository),
                ("GITHUB_WORKFLOW_REF", &workflow_ref),
            ])
            .is_err(),
            "accepted repository {repository:?}",
        );
    }
    for workflow in ["", ".", "..", "nested/release.yml", "nested\\release.yml"] {
        let workflow_ref = format!("example/library/.github/workflows/{workflow}@refs/heads/trunk");
        assert!(
            target_with(&[
                ("RELEASE_UPLOAD_WORKFLOW", workflow),
                ("GITHUB_WORKFLOW_REF", &workflow_ref),
            ])
            .is_err(),
            "accepted workflow {workflow:?}",
        );
    }
    for git_ref in ["", "refs/heads/", "refs/tags/trunk"] {
        let workflow_ref = format!("example/library/.github/workflows/release.yml@{git_ref}");
        assert!(
            target_with(&[
                ("RELEASE_UPLOAD_REF", git_ref),
                ("GITHUB_REF", git_ref),
                ("GITHUB_WORKFLOW_REF", &workflow_ref),
            ])
            .is_err(),
            "accepted ref {git_ref:?}",
        );
    }
}

#[derive(Debug)]
enum Step {
    Request(Vec<String>, bool, Result<Option<Value>>),
    Sleep(u64),
}

fn api(path: &str, flags: &[&str], missing_ok: bool, response: Result<Option<Value>>) -> Step {
    let args = std::iter::once(path)
        .chain(flags.iter().copied())
        .map(String::from)
        .collect();
    Step::Request(args, missing_ok, response)
}

fn scan(now: &str, steps: impl IntoIterator<Item = Step>) -> (Result<()>, Vec<Value>) {
    let steps = RefCell::new(steps.into_iter().collect::<VecDeque<_>>());
    let mut output = Vec::new();
    let target = target_with(&[]).expect("valid fixture cleanup target");
    let result = reconcile(
        &target,
        OffsetDateTime::parse(now, &Rfc3339).expect("valid fixture timestamp"),
        |args, missing_ok| match steps.borrow_mut().pop_front() {
            Some(Step::Request(expected, allow_missing, reply)) => {
                let expected: Vec<_> = expected.iter().map(String::as_str).collect();
                assert_eq!(args, expected.as_slice());
                assert_eq!(missing_ok, allow_missing, "404 policy for {args:?}");
                reply
            }
            next => panic!("unexpected request {args:?}, next step was {next:?}"),
        },
        |duration| match steps.borrow_mut().pop_front() {
            Some(Step::Sleep(seconds)) => assert_eq!(duration, Duration::from_secs(seconds)),
            next => panic!("unexpected wait of {duration:?}, next step was {next:?}"),
        },
        &mut output,
    );
    assert!(steps.borrow().is_empty(), "unused steps: {steps:?}");
    assert!(
        output.is_empty() || output.ends_with(b"\n"),
        "unterminated JSON line"
    );
    let lines = std::str::from_utf8(&output)
        .expect("UTF-8 output")
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON value per line"))
        .collect();
    (result, lines)
}

fn release_pages(pages: &[&[(u64, &str)]]) -> Step {
    let pages = pages
        .iter()
        .enumerate()
        .map(|(index, rows)| {
            let nodes: Vec<_> = rows
                .iter()
                .map(|(id, updated)| json!({"databaseId": id, "updatedAt": updated}))
                .collect();
            let has_next = index + 1 < pages.len();
            json!({"data": {"repository": {"releases": {
                "nodes": nodes,
                "pageInfo": {"hasNextPage": has_next, "endCursor": format!("cursor-{index}")}
            }}}})
        })
        .collect::<Vec<_>>();
    api(
        "graphql",
        &[
            "-f",
            RELEASE_QUERY,
            "-f",
            "owner=example",
            "-f",
            "repo=library",
            "--paginate",
            "--slurp",
        ],
        false,
        Ok(Some(json!(pages))),
    )
}

fn one_release() -> Step {
    release_pages(&[&[(123, OLD)]])
}

fn assets(release_id: u64, pages: Option<Value>) -> Step {
    api(
        &format!("{REPO}/releases/{release_id}/assets?per_page=100"),
        PAGINATE,
        true,
        Ok(pages),
    )
}

fn listed(asset: &Value) -> Step {
    assets(123, Some(json!([[asset]])))
}

fn release() -> Value {
    json!({"id": 123, "tag_name": "arbitrary-tag", "immutable": false})
}

fn read_release(reply: Option<Value>) -> Step {
    api(&format!("{REPO}/releases/123"), &[], true, Ok(reply))
}

fn read_asset(id: u64, reply: Result<Option<Value>>) -> Step {
    api(&format!("{REPO}/releases/assets/{id}"), &[], true, reply)
}

fn delete_asset(id: u64, reply: Result<Option<Value>>) -> Step {
    api(
        &format!("{REPO}/releases/assets/{id}"),
        &["--method", "DELETE"],
        true,
        reply,
    )
}

fn runs(pages: Value) -> Step {
    api(RUNS, PAGINATE, false, Ok(Some(pages)))
}

fn no_runs() -> Step {
    runs(json!([{"total_count": 0, "workflow_runs": []}]))
}

fn run(id: u64, started: &str) -> Value {
    json!({"id": id, "run_attempt": 2, "run_started_at": started})
}

fn jobs(pages: Value) -> Step {
    api(JOBS, PAGINATE, false, Ok(Some(pages)))
}

fn job(id: u64, status: &str, started: &str) -> Value {
    json!({"id": id, "status": status, "started_at": started})
}

fn reservation(id: u64, name: &str) -> Value {
    json!({
        "id": id, "name": name, "size": 243488604, "state": "starter", "digest": null,
        "created_at": OLD, "updated_at": OLD,
        "uploader": {"login": "github-actions[bot]", "id": 41898282},
    })
}

fn cleared(asset: &Value) -> Value {
    json!({
        "result": "cleared", "release": 123, "tag": "arbitrary-tag",
        "asset": asset["id"], "name": asset["name"], "size": asset["size"],
        "updated": asset["updated_at"],
    })
}

fn summary(releases: usize, reservations: usize) -> Value {
    json!({"releases": releases, "reservations": reservations, "apply": true})
}

fn expect_output(now: &str, steps: impl IntoIterator<Item = Step>, expected: &[Value]) {
    let (result, output) = scan(now, steps);
    result.expect("reconciliation should succeed");
    assert_eq!(output.as_slice(), expected);
}

fn expect_failure(steps: impl IntoIterator<Item = Step>, expected: &[Value]) {
    let (result, output) = scan(NOW, steps);
    result.expect_err("reconciliation should fail");
    assert_eq!(output.as_slice(), expected);
}

#[test]
fn clears_a_hidden_nonempty_reservation_by_id_once() {
    let asset = reservation(41, "compiler-shard-fixture.tar.gz");
    let first_page: Vec<_> = (0..100)
        .map(|id| json!({"name": format!("uploaded-{id}"), "state": "uploaded"}))
        .collect();

    expect_output(
        NOW,
        [
            one_release(),
            assets(123, Some(json!([first_page, [asset]]))),
            no_runs(),
            Step::Sleep(120),
            read_release(Some(release())),
            read_asset(41, Ok(Some(asset.clone()))),
            delete_asset(41, Ok(Some(Value::Null))),
            read_asset(41, Ok(None)),
        ],
        &[cleared(&asset), summary(1, 1)],
    );
    expect_output(
        NOW,
        [one_release(), assets(123, Some(json!([first_page])))],
        &[summary(1, 0)],
    );
}

#[test]
fn clears_an_arbitrary_name_on_a_draft_even_if_delete_returns_404() {
    let mut asset = reservation(41, "truth-release-publication.v1.json");
    asset["size"] = json!(0);
    asset["digest"] = json!("");
    let mut draft = release();
    draft["draft"] = json!(true);

    expect_output(
        NOW,
        [
            one_release(),
            listed(&asset),
            no_runs(),
            Step::Sleep(120),
            read_release(Some(draft)),
            read_asset(41, Ok(Some(asset.clone()))),
            delete_asset(41, Ok(None)),
            read_asset(41, Ok(None)),
        ],
        &[cleared(&asset), summary(1, 1)],
    );
}

#[test]
fn preserves_ineligible_assets_and_names_shared_with_other_pages() {
    for (field, value) in [
        ("state", json!("uploaded")),
        ("digest", json!("sha256:fixture")),
        ("updated_at", json!(NOW)),
        ("uploader", json!({"login": "alice", "id": 42})),
        ("size", json!(-1)),
        ("id", json!(0)),
        ("name", json!("")),
    ] {
        let mut asset = reservation(41, "fixture.tar.gz");
        asset[field] = value;
        expect_output(NOW, [one_release(), listed(&asset)], &[summary(1, 0)]);
    }

    let asset = reservation(41, "fixture.tar.gz");
    let mut other = reservation(42, "fixture.tar.gz");
    other["state"] = json!("uploaded");
    expect_output(
        NOW,
        [one_release(), assets(123, Some(json!([[asset], [other]])))],
        &[summary(1, 0)],
    );
}

#[test]
fn preserves_assets_that_change_between_listing_and_confirmation() {
    let asset = reservation(41, "fixture.tar.gz");
    for (field, value) in [
        ("id", json!(44)),
        ("digest", json!("sha256:completed")),
        ("name", json!("replacement.tar.gz")),
        ("size", json!(10)),
        ("created_at", json!("2026-12-11T10:00:00+00:00")),
        ("updated_at", json!("2026-12-11T10:30:00Z")),
        (
            "uploader",
            json!({"login": "github-actions[bot]", "id": 123}),
        ),
    ] {
        let mut current = asset.clone();
        current[field] = value;
        expect_output(
            NOW,
            [
                one_release(),
                listed(&asset),
                no_runs(),
                Step::Sleep(120),
                read_release(Some(release())),
                read_asset(41, Ok(Some(current))),
            ],
            &[summary(1, 0)],
        );
    }
}

#[test]
fn allows_an_in_flight_upload_to_finish_during_the_wait() {
    let asset = reservation(41, "fixture.tar.gz");
    let mut completed = asset.clone();
    completed["state"] = json!("uploaded");
    completed["digest"] = json!("sha256:fixture");

    expect_output(
        NOW,
        [
            one_release(),
            listed(&asset),
            no_runs(),
            Step::Sleep(120),
            read_release(Some(release())),
            read_asset(41, Ok(Some(completed))),
        ],
        &[summary(1, 0)],
    );
}

#[test]
fn requires_a_matching_release_explicitly_marked_mutable() {
    let asset = reservation(41, "fixture.tar.gz");
    for reply in [
        None,
        Some(json!({"id": 123, "tag_name": "tag", "immutable": true})),
        Some(json!({"id": 123, "tag_name": "tag"})),
        Some(json!({"id": 124, "tag_name": "tag", "immutable": false})),
    ] {
        expect_output(
            NOW,
            [
                one_release(),
                listed(&asset),
                no_runs(),
                Step::Sleep(120),
                read_release(reply),
            ],
            &[summary(1, 0)],
        );
    }
    expect_output(
        NOW,
        [
            one_release(),
            listed(&asset),
            no_runs(),
            Step::Sleep(120),
            read_release(Some(release())),
            read_asset(41, Ok(None)),
        ],
        &[summary(1, 0)],
    );
}

#[test]
fn a_worker_on_a_later_page_protects_all_its_possible_uploads() {
    let mut first = reservation(41, "first.tar.gz");
    first["updated_at"] = json!("2026-12-11T10:45:00Z");
    let second = reservation(42, "second.tar.gz");

    expect_output(
        NOW,
        [
            one_release(),
            assets(123, Some(json!([[first], [second]]))),
            runs(json!([
                {"total_count": 2, "workflow_runs": [run(13, "2026-12-11T10:30:00Z")]},
                {"total_count": 2, "workflow_runs": [run(12, OLD)]},
            ])),
            jobs(json!([
                {"total_count": 3, "jobs": [job(1, "in_progress", NOW), job(2, "completed", OLD)]},
                {"total_count": 3, "jobs": [job(3, "in_progress", OLD), job(1, "in_progress", NOW)]},
            ])),
        ],
        &[summary(1, 0)],
    );
}

#[test]
fn retries_incomplete_run_pages_then_recovers() {
    let asset = reservation(41, "fixture.tar.gz");
    expect_output(
        NOW,
        [
            one_release(),
            listed(&asset),
            runs(json!([
                {"total_count": 1, "workflow_runs": [run(12, OLD)]},
                {"total_count": 2, "workflow_runs": [run(12, OLD)]},
            ])),
            Step::Sleep(1),
            runs(json!([])),
            Step::Sleep(2),
            runs(json!([
                {"total_count": 1, "workflow_runs": [{"id": 12, "run_attempt": 1, "run_started_at": OLD}]},
                {"total_count": 1, "workflow_runs": [run(12, OLD)]},
            ])),
            jobs(json!([
                {"total_count": 2, "jobs": [job(1, "in_progress", NOW), job(2, "in_progress", OLD)]},
                {"total_count": 2, "jobs": [job(2, "completed", OLD)]},
            ])),
            Step::Sleep(120),
            read_release(Some(release())),
            read_asset(41, Ok(Some(asset.clone()))),
            delete_asset(41, Ok(Some(Value::Null))),
            read_asset(41, Ok(None)),
        ],
        &[cleared(&asset), summary(1, 1)],
    );
}

#[test]
fn persistent_run_inventory_gaps_prevent_deletion() {
    let asset = reservation(41, "fixture.tar.gz");
    let incomplete = json!([{"total_count": 1, "workflow_runs": []}]);
    expect_failure(
        [
            one_release(),
            listed(&asset),
            runs(incomplete.clone()),
            Step::Sleep(1),
            runs(incomplete.clone()),
            Step::Sleep(2),
            runs(incomplete),
        ],
        &[],
    );
}

#[test]
fn incomplete_job_inventory_blocks_even_an_already_eligible_asset() {
    let first = reservation(41, "first.tar.gz");
    let mut second = reservation(42, "second.tar.gz");
    second["created_at"] = json!("2026-12-11T10:45:00Z");
    second["updated_at"] = json!("2026-12-11T10:45:00Z");
    let worker = job(1, "in_progress", NOW);

    expect_failure(
        [
            one_release(),
            assets(123, Some(json!([[first, second]]))),
            runs(json!([{"total_count": 1, "workflow_runs": [run(12, "2026-12-11T10:30:00Z")]}])),
            jobs(json!([
                {"total_count": 2, "jobs": [worker]},
                {"total_count": 2, "jobs": [worker]},
            ])),
        ],
        &[],
    );
}

#[test]
fn selects_recent_and_hourly_releases_across_pages_once_in_first_seen_order() {
    let pages: &[&[(u64, &str)]] = &[
        &[(36, "2026-12-08T12:00:00Z"), (3, DAY_AGO)],
        &[
            (6, "2026-12-10T11:59:59.999999Z"),
            (3, DAY_AGO),
            (37, "2026-12-08T12:00:00Z"),
        ],
    ];
    expect_output(
        NOW,
        [
            release_pages(pages),
            assets(36, None),
            assets(3, Some(json!([[]]))),
        ],
        &[summary(2, 0)],
    );
    expect_output(
        "2026-12-11T13:00:00Z",
        [release_pages(pages), assets(37, Some(json!([[]])))],
        &[summary(1, 0)],
    );
}

#[test]
fn includes_the_grace_cutoff_and_preserves_newer_or_reversed_timestamps() {
    let mut exact = reservation(41, "exact.tar.gz");
    exact["created_at"] = json!("2026-12-11T11:00:00Z");
    exact["updated_at"] = json!("2026-12-11T12:00:00+01:00");
    let mut newer = reservation(42, "newer.tar.gz");
    newer["updated_at"] = json!("2026-12-11T11:00:00.000001Z");
    let mut reversed = reservation(43, "reversed.tar.gz");
    reversed["created_at"] = json!("2026-12-11T10:00:00.000001Z");

    expect_output(
        NOW,
        [
            one_release(),
            assets(123, Some(json!([[newer, reversed, exact]]))),
            no_runs(),
            Step::Sleep(120),
            read_release(Some(release())),
            read_asset(41, Ok(Some(exact.clone()))),
            delete_asset(41, Ok(Some(Value::Null))),
            read_asset(41, Ok(None)),
        ],
        &[cleared(&exact), summary(1, 1)],
    );
}

#[test]
fn reports_failure_when_a_deleted_asset_remains_visible() {
    let first = reservation(41, "first.tar.gz");
    let second = reservation(42, "second.tar.gz");

    expect_failure(
        [
            one_release(),
            assets(123, Some(json!([[first, second]]))),
            no_runs(),
            Step::Sleep(120),
            read_release(Some(release())),
            read_asset(41, Ok(Some(first.clone()))),
            delete_asset(41, Ok(Some(Value::Null))),
            read_asset(41, Ok(None)),
            read_release(Some(release())),
            read_asset(42, Ok(Some(second.clone()))),
            delete_asset(42, Ok(Some(Value::Null))),
            read_asset(42, Ok(Some(second))),
        ],
        &[cleared(&first)],
    );
}

#[test]
fn api_errors_during_delete_or_confirmation_never_report_a_clear() {
    let asset = reservation(41, "fixture.tar.gz");
    for tail in [
        vec![delete_asset(41, Err(Error::Upload("delete failed")))],
        vec![
            delete_asset(41, Ok(Some(Value::Null))),
            read_asset(41, Err(Error::Upload("confirmation failed"))),
        ],
    ] {
        expect_failure(
            [
                one_release(),
                listed(&asset),
                no_runs(),
                Step::Sleep(120),
                read_release(Some(release())),
                read_asset(41, Ok(Some(asset.clone()))),
            ]
            .into_iter()
            .chain(tail),
            &[],
        );
    }
}

#[test]
fn wire_strings_keep_ascii_json_escapes() {
    assert_eq!(
        super::quoted("版本🧪\n\""),
        r#""\u7248\u672c\ud83e\uddea\n\"""#
    );
}

#[test]
fn unusable_timestamps_block_the_scan() {
    for (field, value) in [
        ("created_at", json!("bad-date")),
        ("updated_at", Value::Null),
    ] {
        let mut broken = reservation(42, "broken");
        broken[field] = value;
        expect_failure(
            [
                one_release(),
                assets(123, Some(json!([[reservation(41, "first"), broken]]))),
                no_runs(),
            ],
            &[],
        );
    }
}

#[test]
fn uploader_identity_is_required_only_for_an_unchanged_reservation() {
    let valid = reservation(41, "first");
    let mut second = reservation(42, "second");
    second["uploader"] = json!({"login":"github-actions[bot]"});
    let mut fresh = second.clone();
    fresh["updated_at"] = json!(NOW);
    expect_output(NOW, [one_release(), listed(&fresh)], &[summary(1, 0)]);
    for change in [
        None,
        Some(("digest", json!("sha256:complete"))),
        Some(("id", json!(43))),
        Some(("size", json!(10))),
        Some(("name", json!("replacement"))),
        Some(("created_at", json!("2026-12-11T10:00:00+00:00"))),
        Some(("updated_at", json!("2026-12-11T10:30:00Z"))),
    ] {
        let mut reread = second.clone();
        let unchanged = change.is_none();
        if let Some((field, value)) = change {
            reread[field] = value;
        }
        let (result, output) = scan(
            NOW,
            [
                one_release(),
                assets(123, Some(json!([[valid, second]]))),
                no_runs(),
                Step::Sleep(120),
                read_release(Some(release())),
                read_asset(41, Ok(Some(valid.clone()))),
                delete_asset(41, Ok(Some(Value::Null))),
                read_asset(41, Ok(None)),
                read_release(Some(release())),
                read_asset(42, Ok(Some(reread))),
            ],
        );
        if unchanged {
            result.unwrap_err();
            assert_eq!(output, [cleared(&valid)]);
        } else {
            result.unwrap();
            assert_eq!(output, [cleared(&valid), summary(1, 1)]);
        }
    }
}

#[test]
fn non_integer_size_only_disqualifies_that_row() {
    let valid = reservation(41, "first");
    let mut other = reservation(42, "other");
    other["size"] = Value::Null;
    expect_output(
        NOW,
        [
            one_release(),
            assets(123, Some(json!([[valid, other]]))),
            no_runs(),
            Step::Sleep(120),
            read_release(Some(release())),
            read_asset(41, Ok(Some(valid.clone()))),
            delete_asset(41, Ok(Some(Value::Null))),
            read_asset(41, Ok(None)),
        ],
        &[cleared(&valid), summary(1, 1)],
    );
}
