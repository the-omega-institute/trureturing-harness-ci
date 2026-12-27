//! Exhaustive result mapping and retry boundaries that do not require wall-clock waits.
use super::*;
use api::Page;
use std::cell::RefCell;
use std::collections::VecDeque;

#[test]
fn five_job_outcomes() {
    let states = ["success", "failure", "cancelled", "skipped"];
    for (owner, older, names) in [
        (
            Workflow::Cache,
            false,
            ["pin", "plan", "prepare", "coordinate", "finish"],
        ),
        (
            Workflow::Truth,
            false,
            ["pin", "older-build", "older-publish", "build", "publish"],
        ),
        (
            Workflow::Truth,
            true,
            ["pin", "older-build", "older-publish", "build", "publish"],
        ),
    ] {
        for mut encoding in 0..1024 {
            let mut input = json!({});
            for name in names {
                input[name] = json!({"result": states[encoding % 4]});
                encoding /= 4;
            }
            if older {
                input["pin"]["outputs"]["older"] = json!("abc");
            }
            let mut expected = "success";
            for name in names {
                if name.starts_with("older-") && !older {
                    continue;
                }
                match input[name]["result"].as_str() {
                    Some("success") => (),
                    Some("skipped") if matches!(name, "plan" | "prepare" | "coordinate") => (),
                    Some("cancelled") => {
                        expected = "cancelled";
                        break;
                    }
                    _ => expected = "failure",
                }
            }
            assert_eq!(conclusion(owner, &input).unwrap(), expected, "{input}");
        }
    }
}

#[test]
fn only_rate_limited_forbidden_responses_back_off() {
    let wait = |headers: &str, round| {
        let response = format!("HTTP/2.0 403 Forbidden\r\n{headers}\r\n\r\n{{}}");
        api::parse(false, response.as_bytes(), b"", 1000)
            .err()
            .unwrap()
            .retry(round, Duration::ZERO)
    };
    assert_eq!(wait("X-RateLimit-Remaining: 1", 0), None);
    assert_eq!(wait("retry-after: invalid", 0), None);
    assert_eq!(wait("Retry-After: 0", 0), Some(1));
    let exhausted = "X-RateLimit-Remaining: 0\r\nx-ratelimit-reset: 1020";
    assert_eq!(wait(&format!("{exhausted}\r\nRetry-After: 4"), 0), Some(21));
    assert_eq!(
        wait(&format!("{exhausted}\r\nRetry-After: 30"), 0),
        Some(30)
    );
    for (round, seconds) in [Some(60), Some(120), Some(240), None]
        .into_iter()
        .enumerate()
    {
        assert_eq!(wait(exhausted, round as u8), seconds);
    }
}

#[test]
fn exact_retry_deadline_and_overflow() {
    for wait in [1, 60, 3899] {
        let elapsed = 3_900_000 - wait * 1000;
        assert_eq!(
            policy::retry(Fault::Limited, 0, elapsed - 1, Some(wait), 0),
            Some(wait)
        );
        assert_eq!(
            policy::retry(Fault::Limited, 0, elapsed, Some(wait), 0),
            None
        );
    }
    assert_eq!(policy::retry(Fault::Limited, 0, 0, None, u64::MAX), None);
    assert_eq!(policy::retry(Fault::Limited, 0, 0, Some(u64::MAX), 0), None);
    assert_eq!(policy::retry(Fault::Transient, 0, u64::MAX, None, 0), None);
}

struct Replies {
    responses: VecDeque<Result<Value>>,
    writes: Vec<String>,
}

impl Api for Replies {
    fn call(&mut self, path: &str, body: Option<&Value>) -> Result<Page> {
        if body.is_some() {
            self.writes.push(path.into());
        }
        let body = self.responses.pop_front().expect("unexpected request")?;
        Ok(Page { body, next: false })
    }
}

#[test]
fn lost_status_and_stale_listing_never_duplicate_a_deployment() {
    let publisher = Publisher {
        repository: "the-omega-institute/trureturing",
        server: "https://github.com",
        name: "Cache Release Publish",
        event: "push",
        workflow_ref: "the-omega-institute/trureturing/.github/workflows/cache-release-publish.yml@refs/heads/dev",
        git_ref: "refs/heads/dev",
        protected: "true",
        current: Attempt { run: 1, number: 2 },
        source: "0123456789abcdef0123456789abcdef01234567",
    };
    let row = json!({"id": 7, "sha": publisher.source, "description": "Cache Release Publish (writer v2)",
        "creator": {"login": "github-actions[bot]"}, "payload": {"workflow_run_id": 1, "run_attempt": 2}});
    let release = Release {
        owner: policy::admit(&publisher).unwrap(),
        publisher,
        conclusion: "success",
    };
    for existing in [false, true] {
        let lost = api::parse(false, b"", b"read: connection reset by peer", 0)
            .err()
            .unwrap();
        let mut responses = VecDeque::new();
        let mut expected = vec![];
        if existing {
            responses.push_back(Ok(json!([row])));
        } else {
            responses.extend([Ok(json!([])), Ok(row.clone())]);
            expected.push(format!("{REPO}/deployments"));
        }
        expected.push(format!("{REPO}/deployments/7/statuses"));
        responses.extend([
            Ok(json!([])),
            Err(lost),
            Ok(json!([])),
            Ok(json!([row])),
            Ok(json!([{"state": "success"}])),
        ]);
        let mut api = Replies {
            responses,
            writes: vec![],
        };
        let delays = RefCell::new(Vec::new());
        let result = release.track(&mut api, |duration| {
            delays.borrow_mut().push(duration.as_secs())
        });
        assert_eq!(api.writes, expected);
        result.unwrap();
        assert_eq!(delays.into_inner(), [1, 2]);
        assert!(api.responses.is_empty());
    }
}
