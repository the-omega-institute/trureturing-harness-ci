//! Read the entire deployment identity set before the first write. Reconcile
//! completed attempts against their own pinned source and observer generation.
use crate::api::{Api, pages};
use crate::policy::{self, Attempt, Generation, Historical, Recovery};
use crate::{Error, REPO, Release, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write;

struct Deployment {
    id: u64,
    node: Option<String>,
}

pub(super) struct History {
    pub source: String,
    pub generation: Generation,
    attempts: BTreeMap<u64, Deployment>,
}

impl History {
    pub fn deployment(&self, attempt: u64) -> Option<u64> {
        self.attempts.get(&attempt).map(|d| d.id)
    }
}

type Runs = BTreeMap<u64, History>;

fn number(value: &Value) -> u64 {
    value.as_u64().filter(|n| policy::valid_id(*n)).unwrap_or(0)
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

impl Release<'_> {
    pub(super) fn list(&self, api: &mut impl Api) -> Result<Runs> {
        let mut runs = Runs::new();
        let path = format!(
            "{REPO}/deployments?environment={}&task=deploy&per_page=100",
            self.environment()
        );
        pages(api, &path, |page| {
            for row in page.as_array().ok_or(Error::Protocol)? {
                let Some(generation) = policy::owned(
                    self.owner,
                    text(&row["creator"]["login"]),
                    text(&row["description"]),
                ) else {
                    continue;
                };
                let run = number(&row["payload"]["workflow_run_id"]);
                let attempt = number(&row["payload"]["run_attempt"]);
                if run == 0 || attempt == 0 {
                    continue;
                }
                let source = text(&row["sha"]);
                let history = runs.entry(run).or_insert_with(|| History {
                    source: source.into(),
                    generation,
                    attempts: BTreeMap::new(),
                });
                if !policy::consistent(
                    &history.source,
                    history.generation,
                    source,
                    generation,
                    history.attempts.contains_key(&attempt),
                ) {
                    return Err(Error::Conflict);
                }
                let id = number(&row["id"]);
                if id == 0 {
                    return Err(Error::Protocol);
                }
                history.attempts.insert(
                    attempt,
                    Deployment {
                        id,
                        node: row["node_id"].as_str().map(str::to_owned),
                    },
                );
            }
            Ok(false)
        })?;
        Ok(runs)
    }

    pub(super) fn recover(&self, api: &mut impl Api, runs: &Runs) -> Result<()> {
        let mut deferred = None;
        let entries: Vec<_> = runs.iter().collect();
        for batch in entries.chunks(50) {
            let mut query = String::from("{ ");
            for &(id, run) in batch {
                let url = format!(
                    "{}/{}/actions/runs/{id}",
                    self.publisher.server, self.publisher.repository
                );
                write!(
                    query,
                    "r{id}:resource(url:{}){{... on WorkflowRun{{databaseId runAttempt}}}} ",
                    json!(url)
                )
                .map_err(|_| Error::Protocol)?;
                for d in run.attempts.values() {
                    let node = d.node.as_deref().ok_or(Error::Protocol)?;
                    write!(
                        query,
                        "d{}:node(id:{}){{... on Deployment{{latestStatus{{state}}}}}} ",
                        d.id,
                        json!(node)
                    )
                    .map_err(|_| Error::Protocol)?;
                }
            }
            query.push('}');
            let snapshot = api.call("graphql", Some(&json!({ "query": query })))?.body;
            if snapshot.get("errors").is_some() || !snapshot["data"].is_object() {
                return Err(Error::Protocol);
            }
            let data = &snapshot["data"];
            for &(&run, history) in batch {
                let actual = &data[format!("r{run}")];
                let Some((first, last)) = policy::window(
                    run,
                    number(&actual["databaseId"]),
                    *history.attempts.keys().next().ok_or(Error::Protocol)?,
                    number(&actual["runAttempt"]),
                ) else {
                    continue;
                };
                for attempt in first..=last {
                    let key = Attempt {
                        run,
                        number: attempt,
                    };
                    let existing = history.deployment(attempt);
                    let latest = existing
                        .map(|id| {
                            text(&data[format!("d{id}")]["latestStatus"]["state"])
                                .to_ascii_lowercase()
                        })
                        .unwrap_or_default();
                    if policy::pending(self.publisher.current, key, &latest)
                        && let Err(error) = self.reconcile(api, key, history, existing, &latest)
                    {
                        // A shared failure stops the scan. An attempt-specific failure
                        // gets one warning per activation and no immediate retry.
                        if matches!(
                            error,
                            Error::Transport(_)
                                | Error::InvalidLimit
                                | Error::Api {
                                    fault: policy::Fault::Limited,
                                    ..
                                }
                        ) {
                            return Err(error);
                        }
                        deferred.get_or_insert(error);
                    }
                }
            }
        }
        deferred.map_or(Ok(()), Err)
    }

    fn reconcile(
        &self,
        api: &mut impl Api,
        key: Attempt,
        history: &History,
        existing: Option<u64>,
        latest: &str,
    ) -> Result<()> {
        let path = format!("{REPO}/actions/runs/{}/attempts/{}", key.run, key.number);
        let run = api.call(&path, None)?.body;
        let actual = Historical {
            key: Attempt {
                run: number(&run["id"]),
                number: number(&run["run_attempt"]),
            },
            name: text(&run["name"]),
            path: text(&run["path"]),
            branch: text(&run["head_branch"]),
            repository: text(&run["head_repository"]["full_name"]),
            event: text(&run["event"]),
            status: text(&run["status"]),
            conclusion: text(&run["conclusion"]),
        };
        let id = match policy::recovery(self.owner, key, &actual, existing) {
            Recovery::Ignore => return Ok(()),
            Recovery::Update(id) => id,
            Recovery::CheckJobs => {
                let admitted = pages(api, &format!("{path}/jobs?per_page=100"), |page| {
                    Ok(page["jobs"]
                        .as_array()
                        .ok_or(Error::Protocol)?
                        .iter()
                        .any(|job| {
                            let identity = Attempt {
                                run: job.get("run_id").map_or(key.run, number),
                                number: number(&job["run_attempt"]),
                            };
                            policy::work(
                                self.owner,
                                key,
                                identity,
                                number(&job["runner_id"]),
                                text(&job["name"]),
                            )
                        }))
                })?;
                if !admitted {
                    return Ok(());
                }
                self.create(api, key, &history.source, Some(history.generation))?
            }
        };
        self.status(api, key, id, latest, actual.conclusion)
    }
}
